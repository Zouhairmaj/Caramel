//! An encoder session on its own thread, with a time limit on every call (`CAR-323`).
//!
//! A system encoder can stop answering without failing: on GitHub's macOS virtual machine,
//! VideoToolbox opened a session on a paravirtual chip and then never finished a picture, so
//! `flush` waited forever and the transcode (and the tests) with it. Here the session lives on
//! a thread of its own and every call waits at most a set time for its answer. Past it the
//! call fails with [`HwError::NoAnswer`], the session is taken for lost (every later call fails
//! at once) and its thread is left behind: it ends by itself if the chip ever answers.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use crate::{HwError, Packet, Yuv420};

/// The calls a backend's encoder session answers. The session is made, used and dropped on
/// the watchdog's thread, so it does not need to be `Send`.
pub(crate) trait Session {
    fn encode(&mut self, picture: Yuv420<'_>, index: i64) -> Result<Vec<Packet>, HwError>;
    fn flush(&mut self) -> Result<Vec<Packet>, HwError>;
    fn avcc(&self) -> Option<Vec<u8>>;
}

/// A copy of one picture's planes, sent to the session's thread and sent back to be reused.
#[derive(Default)]
struct Planes {
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

impl Planes {
    fn copy_from(&mut self, picture: &Yuv420<'_>) {
        for (to, from) in [
            (&mut self.y, picture.y),
            (&mut self.u, picture.u),
            (&mut self.v, picture.v),
        ] {
            to.clear();
            to.extend_from_slice(from);
        }
    }

    fn picture(&self) -> Yuv420<'_> {
        Yuv420 {
            y: &self.y,
            u: &self.u,
            v: &self.v,
        }
    }
}

enum Command {
    Encode(Planes, i64),
    Flush,
}

struct Answer {
    result: Result<Vec<Packet>, HwError>,
    /// The session's `avcC` after the call.
    avcc: Option<Vec<u8>>,
    /// The planes of an `Encode`, to use again.
    planes: Planes,
}

/// An encoder session running on its own thread; see the module documentation.
pub(crate) struct Watched {
    commands: Sender<Command>,
    answers: Receiver<Answer>,
    /// How long one call waits for the session.
    limit: Duration,
    planes: Planes,
    avcc: Option<Vec<u8>>,
    /// Why the session was given up (a call went unanswered, or its thread stopped): every
    /// later call fails with it at once.
    lost: Option<HwError>,
}

impl Watched {
    /// Starts a thread called `name`, opens the session there with `open` and waits at most
    /// `limit` for it.
    pub(crate) fn open<S, F>(name: &str, limit: Duration, open: F) -> Result<Self, HwError>
    where
        S: Session,
        F: FnOnce() -> Result<S, HwError> + Send + 'static,
    {
        let (commands, received) = channel();
        let (answer, answers) = channel();
        let (opened, open_result) = channel();
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || serve(open, &opened, &received, &answer))
            .map_err(|e| HwError::Encoder(format!("encoder thread: {e}")))?;
        match open_result.recv_timeout(limit) {
            Ok(result) => result?,
            Err(RecvTimeoutError::Timeout) => return Err(HwError::NoAnswer(limit)),
            Err(RecvTimeoutError::Disconnected) => return Err(thread_stopped()),
        }
        Ok(Self {
            commands,
            answers,
            limit,
            planes: Planes::default(),
            avcc: None,
            lost: None,
        })
    }

    /// Sends one command and waits for its answer, at most `limit`.
    fn ask(&mut self, command: Command) -> Result<Vec<Packet>, HwError> {
        if let Some(why) = &self.lost {
            return Err(why.clone());
        }
        let answer = self
            .commands
            .send(command)
            .map_err(|_| RecvTimeoutError::Disconnected)
            .and_then(|()| self.answers.recv_timeout(self.limit));
        let answer = match answer {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => {
                let why = HwError::NoAnswer(self.limit);
                self.lost = Some(why.clone());
                return Err(why);
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.lost = Some(thread_stopped());
                return Err(thread_stopped());
            }
        };
        self.planes = answer.planes;
        if answer.avcc.is_some() {
            self.avcc = answer.avcc;
        }
        answer.result
    }

    pub(crate) fn encode(
        &mut self,
        picture: Yuv420<'_>,
        index: i64,
    ) -> Result<Vec<Packet>, HwError> {
        let mut planes = std::mem::take(&mut self.planes);
        planes.copy_from(&picture);
        self.ask(Command::Encode(planes, index))
    }

    pub(crate) fn flush(&mut self) -> Result<Vec<Packet>, HwError> {
        self.ask(Command::Flush)
    }

    pub(crate) fn avcc(&self) -> Option<Vec<u8>> {
        self.avcc.clone()
    }
}

fn thread_stopped() -> HwError {
    HwError::Encoder("the encoder thread stopped".into())
}

/// The body of the session's thread: opens the session, says how that went, then serves
/// commands until the [`Watched`] is dropped (or stops listening after a call without answer).
fn serve<S, F>(
    open: F,
    opened: &Sender<Result<(), HwError>>,
    commands: &Receiver<Command>,
    answers: &Sender<Answer>,
) where
    S: Session,
    F: FnOnce() -> Result<S, HwError>,
{
    let mut session = match open() {
        Ok(session) => session,
        Err(error) => {
            let _ = opened.send(Err(error));
            return;
        }
    };
    if opened.send(Ok(())).is_err() {
        return;
    }
    for command in commands {
        let (result, planes) = match command {
            Command::Encode(planes, index) => (session.encode(planes.picture(), index), planes),
            Command::Flush => (session.flush(), Planes::default()),
        };
        let answer = Answer {
            result,
            avcc: session.avcc(),
            planes,
        };
        if answers.send(answer).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Instant;

    use super::*;

    const LIMIT: Duration = Duration::from_millis(200);

    /// A session that answers at once: one packet per picture, the luma's first byte as data.
    struct Answering {
        pending: Vec<Packet>,
    }

    impl Session for Answering {
        fn encode(&mut self, picture: Yuv420<'_>, index: i64) -> Result<Vec<Packet>, HwError> {
            self.pending.push(Packet {
                index,
                keyframe: index == 0,
                data: vec![picture.y[0], picture.u[0], picture.v[0]],
            });
            Ok(Vec::new())
        }

        fn flush(&mut self) -> Result<Vec<Packet>, HwError> {
            Ok(std::mem::take(&mut self.pending))
        }

        fn avcc(&self) -> Option<Vec<u8>> {
            Some(vec![1, 100])
        }
    }

    /// A session whose chip never answers once a picture is given to it (the GitHub macOS
    /// virtual machine, 13/12).
    struct Stuck;

    impl Session for Stuck {
        fn encode(&mut self, _: Yuv420<'_>, _: i64) -> Result<Vec<Packet>, HwError> {
            std::thread::sleep(Duration::from_secs(3600));
            Ok(Vec::new())
        }

        fn flush(&mut self) -> Result<Vec<Packet>, HwError> {
            std::thread::sleep(Duration::from_secs(3600));
            Ok(Vec::new())
        }

        fn avcc(&self) -> Option<Vec<u8>> {
            None
        }
    }

    fn grey() -> (Vec<u8>, Vec<u8>) {
        (vec![7; 16 * 16], vec![9; 8 * 8])
    }

    /// Runs `body` on another thread and fails the test, instead of hanging it, when `body`
    /// has not returned in 5 s.
    fn within_5_s<T: Send + 'static>(body: impl FnOnce() -> T + Send + 'static) -> T {
        let (done, result) = channel();
        std::thread::spawn(move || {
            let _ = done.send(body());
        });
        result
            .recv_timeout(Duration::from_secs(5))
            .expect("the call did not return in 5 s: it would hang the transcode")
    }

    #[test]
    fn a_session_that_answers_gives_its_packets_and_avcc() {
        let mut encoder = Watched::open("test-encoder", LIMIT, || {
            Ok(Answering {
                pending: Vec::new(),
            })
        })
        .unwrap();
        let (y, c) = grey();
        for index in 0..3 {
            let picture = Yuv420 {
                y: &y,
                u: &c,
                v: &c,
            };
            assert!(encoder.encode(picture, index).unwrap().is_empty());
        }
        let packets = encoder.flush().unwrap();
        let indexes: Vec<i64> = packets.iter().map(|p| p.index).collect();
        assert_eq!(indexes, [0, 1, 2]);
        assert_eq!(packets[0].data, [7, 9, 9]);
        assert_eq!(encoder.avcc(), Some(vec![1, 100]));
    }

    #[test]
    fn a_chip_that_stops_answering_fails_the_call_instead_of_hanging() {
        let (error, waited) = within_5_s(|| {
            let mut encoder = Watched::open("test-encoder", LIMIT, || Ok(Stuck)).unwrap();
            let (y, c) = grey();
            let picture = Yuv420 {
                y: &y,
                u: &c,
                v: &c,
            };
            let start = Instant::now();
            let error = encoder.encode(picture, 0).unwrap_err();
            (error, start.elapsed())
        });
        assert_eq!(error, HwError::NoAnswer(LIMIT));
        assert!(waited >= LIMIT, "gave up after {waited:?}");
    }

    #[test]
    fn after_a_call_without_answer_the_next_ones_fail_at_once() {
        let errors = within_5_s(|| {
            let mut encoder = Watched::open("test-encoder", LIMIT, || Ok(Stuck)).unwrap();
            let first = encoder.flush().unwrap_err();
            let start = Instant::now();
            let (y, c) = grey();
            let picture = Yuv420 {
                y: &y,
                u: &c,
                v: &c,
            };
            let second = encoder.encode(picture, 1).unwrap_err();
            let third = encoder.flush().unwrap_err();
            (first, second, third, start.elapsed())
        });
        assert_eq!(errors.0, HwError::NoAnswer(LIMIT));
        assert_eq!(errors.1, HwError::NoAnswer(LIMIT));
        assert_eq!(errors.2, HwError::NoAnswer(LIMIT));
        assert!(errors.3 < LIMIT, "waited again: {:?}", errors.3);
    }

    #[test]
    fn a_session_that_never_opens_fails_the_open() {
        let error = within_5_s(|| {
            Watched::open("test-encoder", LIMIT, || {
                std::thread::sleep(Duration::from_secs(3600));
                Ok(Stuck)
            })
            .err()
        });
        assert_eq!(error, Some(HwError::NoAnswer(LIMIT)));
    }

    #[test]
    fn an_open_error_comes_back_as_is() {
        let error = Watched::open("test-encoder", LIMIT, || {
            Err::<Stuck, _>(HwError::Unsupported)
        })
        .err();
        assert_eq!(error, Some(HwError::Unsupported));
    }
}
