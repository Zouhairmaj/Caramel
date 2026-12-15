//! One preparation per HLS segment, shared by every request that asks for it.
//!
//! On a slow NAS a segment can take longer to prepare than a player is willing to wait
//! (Wholphin gives up after about 8 s). The player then asks for the same segment again,
//! and before this module each request started its own copy of the work: two to five
//! copies of the same segment slowed each other down, so every retry was slower still.
//!
//! [`SegmentJobs`] makes a repeated request join the work already running, keeps a
//! segment nobody has taken yet for a short while so a late retry is answered at once, and
//! stops the work once nobody has waited for it for [`ABANDON_GRACE`].
//!
//! Memory (CAR-356): a 4K segment is about 40 MB, so a segment is kept only until a request
//! takes it. One handed to a request is not kept: the request already holds it, and a
//! second copy kept 30 s per player was most of the memory of a busy server.
//!
//! Limit: the work checks its stop flag between steps (before the audio conversion, before
//! the segment is built) and at each picture of a video conversion, not inside the audio
//! conversion. A request arriving just after a stop starts a new copy while the stopped one
//! finishes its current step.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::ops::Range;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::body::Bytes;
use caramel_core::{CaramelError, CaramelResult};
use tokio::sync::{Notify, watch};
use tokio::time::Instant;

/// How long work with no request left waiting goes on, so a player that gave up and
/// asks again right away joins it instead of starting from zero.
pub const ABANDON_GRACE: Duration = Duration::from_secs(3);

/// How long a finished segment nobody took yet stays ready for a request.
pub const READY_TTL: Duration = Duration::from_secs(30);

/// Finished segments kept per session until a request takes them: the one prepared ahead,
/// and one finished after its player gave up (taken by the retry). A 4K segment is about
/// 40 MB, so this stays small.
pub const READY_MAX: usize = 1 + PREFETCH_AHEAD as usize;

/// Segments prepared ahead of the player, so one slow segment (a cold disk, a heavy audio
/// conversion) does not stop the film. One is enough: it is prepared while the player
/// downloads the current one, and a second one ahead held another segment in memory per
/// player for no gain measured (CAR-356).
pub const PREFETCH_AHEAD: u32 = 1;

type SharedResult = Result<Bytes, SharedError>;

/// A copy of a [`CaramelError`] that every waiter of the same job can turn back into one.
#[derive(Clone, Debug)]
enum SharedError {
    NotFound(String),
    Validation(String),
    Conflict(String),
    Auth(String),
    Other(String),
}

impl SharedError {
    fn from_error(err: &CaramelError) -> Self {
        match err {
            CaramelError::NotFound(msg) => Self::NotFound(msg.clone()),
            CaramelError::Validation(msg) => Self::Validation(msg.clone()),
            CaramelError::Conflict(msg) => Self::Conflict(msg.clone()),
            CaramelError::Auth(msg) => Self::Auth(msg.clone()),
            CaramelError::Internal(msg) => Self::Other(msg.clone()),
            other => Self::Other(other.to_string()),
        }
    }

    fn into_error(self) -> CaramelError {
        match self {
            Self::NotFound(msg) => CaramelError::NotFound(msg),
            Self::Validation(msg) => CaramelError::Validation(msg),
            Self::Conflict(msg) => CaramelError::Conflict(msg),
            Self::Auth(msg) => CaramelError::Auth(msg),
            Self::Other(msg) => CaramelError::Internal(msg),
        }
    }
}

/// One segment being prepared.
struct Job {
    id: u64,
    /// Requests waiting for this job right now. Changed only under the [`State`] lock.
    waiters: usize,
    /// Counts the times `waiters` fell to 0, so that only the check started by the last
    /// request to leave can stop the job.
    left: u64,
    /// Started ahead of any request (see [`SegmentJobs::prefetch`]) and still not asked for.
    prefetch: bool,
    /// Read by the blocking work, which stops at its next check once it is set.
    cancel: Arc<AtomicBool>,
    /// Wakes a job still waiting for its turn when it is cancelled.
    cancelled: Arc<Notify>,
    result: watch::Receiver<Option<SharedResult>>,
}

struct Ready {
    index: u32,
    bytes: Bytes,
    at: Instant,
}

#[derive(Default)]
struct State {
    running: HashMap<u32, Job>,
    ready: VecDeque<Ready>,
    next_id: u64,
    /// The segments to prepare ahead of the player, and how.
    ahead: Option<Ahead>,
}

type BoxedSegmentWork = Pin<Box<dyn Future<Output = CaramelResult<Vec<u8>>> + Send>>;

/// The work of any segment, kept by [`SegmentJobs::prefetch`] for the segments after.
type SegmentWork = Arc<dyn Fn(u32, JobControl) -> BoxedSegmentWork + Send + Sync>;

/// Whether a segment may be prepared ahead right now (memory, CAR-362), asked before each
/// start.
type Admit = Arc<dyn Fn(u32) -> bool + Send + Sync>;

struct Ahead {
    wanted: Range<u32>,
    work: SegmentWork,
    admit: Admit,
}

impl State {
    fn drop_stale(&mut self, now: Instant) {
        self.ready
            .retain(|r| now.checked_duration_since(r.at).unwrap_or_default() < READY_TTL);
    }

    fn is_ready(&self, index: u32) -> bool {
        self.ready.iter().any(|r| r.index == index)
    }

    /// Hands segment `index` over and forgets it: the request holds it from now on.
    fn take_ready(&mut self, index: u32) -> Option<Bytes> {
        let at = self.ready.iter().position(|r| r.index == index)?;
        let bytes = self.ready.remove(at).map(|r| r.bytes);
        self.handed_over(index);
        bytes
    }

    /// Segment `index` reached a request: the prefetch window no longer needs it, so it is
    /// not prepared a second time before the player asks for the next one.
    fn handed_over(&mut self, index: u32) {
        if let Some(ahead) = &mut self.ahead
            && ahead.wanted.contains(&index)
        {
            ahead.wanted.start = index.saturating_add(1);
        }
    }
}

/// The segment work of one HLS session: see the module documentation.
#[derive(Clone, Default)]
pub struct SegmentJobs {
    state: Arc<Mutex<State>>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    // The lock only guards short bookkeeping: a panic there leaves nothing half-written
    // that matters more than serving the next segment.
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What the work of a segment receives: its stop flag, and a signal raised at the same time
/// for work that is still waiting (for the transcode turn) rather than running.
pub struct JobControl {
    pub cancel: Arc<AtomicBool>,
    pub cancelled: Arc<Notify>,
}

impl SegmentJobs {
    /// Returns segment `index`: from the finished segments nobody took yet, by joining the
    /// work already running for it, or by starting `work` on the runtime.
    ///
    /// `work` runs as its own task, so a request that goes away does not stop it at once:
    /// it stops when no request has waited for it for [`ABANDON_GRACE`].
    pub async fn get<W, F>(&self, index: u32, work: W) -> CaramelResult<Bytes>
    where
        W: FnOnce(JobControl) -> F,
        F: Future<Output = CaramelResult<Vec<u8>>> + Send + 'static,
    {
        let (mut result, _waiter) = {
            let mut state = lock(&self.state);
            state.drop_stale(Instant::now());
            if let Some(bytes) = state.take_ready(index) {
                return Ok(bytes);
            }
            let id = if let Some(job) = state.running.get_mut(&index) {
                job.waiters += 1;
                // Asked for now: a prefetch for another segment no longer stops it.
                job.prefetch = false;
                job.id
            } else {
                self.start(&mut state, index, work, false)
            };
            let receiver = state
                .running
                .get(&index)
                .map(|job| job.result.clone())
                .ok_or_else(|| CaramelError::Internal("HLS segment job vanished".into()))?;
            (
                receiver,
                Waiter {
                    jobs: self.clone(),
                    index,
                    id,
                },
            )
        };
        let outcome = result
            .wait_for(Option::is_some)
            .await
            .map_err(|_| CaramelError::Internal("HLS segment task stopped".into()))?
            .clone();
        match outcome {
            Some(Ok(bytes)) => Ok(bytes),
            Some(Err(err)) => Err(err.into_error()),
            None => Err(CaramelError::Internal("HLS segment task stopped".into())),
        }
    }

    /// Prepares the segments `first..first + PREFETCH_AHEAD` before anyone asks for them,
    /// so the player finds them ready: they are prepared while the player downloads the
    /// current one. `work(index, control)` gives the work of one segment.
    ///
    /// One at a time, in order: on a small NAS, two in parallel would share the CPU and
    /// make the next segment late. Segments ready or being prepared are left alone. Any
    /// prefetch outside the window that nobody waits for stops (the player seeked
    /// elsewhere). A prefetch is not stopped by [`ABANDON_GRACE`]: nobody waits for it yet.
    pub fn prefetch<W, F>(&self, first: u32, segment_count: u32, work: W)
    where
        W: Fn(u32, JobControl) -> F + Send + Sync + 'static,
        F: Future<Output = CaramelResult<Vec<u8>>> + Send + 'static,
    {
        self.prefetch_if(first, segment_count, |_| true, work);
    }

    /// [`Self::prefetch`], asking `admit(index)` before each segment it starts: when it
    /// says no, the window is dropped and nothing is prepared ahead until the next call
    /// (CAR-362: no segment ahead while memory is short).
    pub fn prefetch_if<A, W, F>(&self, first: u32, segment_count: u32, admit: A, work: W)
    where
        A: Fn(u32) -> bool + Send + Sync + 'static,
        W: Fn(u32, JobControl) -> F + Send + Sync + 'static,
        F: Future<Output = CaramelResult<Vec<u8>>> + Send + 'static,
    {
        let wanted = first..first.saturating_add(PREFETCH_AHEAD).min(segment_count);
        let mut state = lock(&self.state);
        state.drop_stale(Instant::now());
        let stale: Vec<u32> = state
            .running
            .iter()
            .filter(|(i, job)| job.prefetch && job.waiters == 0 && !wanted.contains(i))
            .map(|(i, _)| *i)
            .collect();
        for i in stale {
            if let Some(job) = state.running.remove(&i) {
                job.cancel.store(true, Ordering::Relaxed);
                job.cancelled.notify_one();
            }
        }
        let work: SegmentWork =
            Arc::new(move |index, control| -> BoxedSegmentWork { Box::pin(work(index, control)) });
        state.ahead = Some(Ahead {
            wanted,
            work,
            admit: Arc::new(admit),
        });
        self.advance(&mut state);
    }

    /// Starts the next segment of the prefetch window, unless one of them is already
    /// being prepared.
    fn advance(&self, state: &mut State) {
        let Some(ahead) = &state.ahead else {
            return;
        };
        let wanted = ahead.wanted.clone();
        if state.running.keys().any(|i| wanted.contains(i)) {
            return;
        }
        // Segments already ready leave the window: once they expire, the end of another
        // segment must not prepare them again (CAR-362).
        let next = wanted.clone().find(|i| !state.is_ready(*i));
        if let Some(ahead) = &mut state.ahead {
            ahead.wanted.start = next.unwrap_or(wanted.end);
        }
        let (Some(index), Some(ahead)) = (next, &state.ahead) else {
            return;
        };
        let (admit, work) = (Arc::clone(&ahead.admit), Arc::clone(&ahead.work));
        // Every start is checked, whatever led here (a request, another segment ending).
        if !admit(index) {
            state.ahead = None;
            return;
        }
        self.start(state, index, move |control| work(index, control), true);
    }

    /// Registers and spawns the work of segment `index`; returns the job id.
    fn start<W, F>(&self, state: &mut State, index: u32, work: W, prefetch: bool) -> u64
    where
        W: FnOnce(JobControl) -> F,
        F: Future<Output = CaramelResult<Vec<u8>>> + Send + 'static,
    {
        let id = state.next_id;
        state.next_id += 1;
        let (sender, receiver) = watch::channel(None);
        let cancel = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::new(Notify::new());
        let future = work(JobControl {
            cancel: Arc::clone(&cancel),
            cancelled: Arc::clone(&cancelled),
        });
        state.running.insert(
            index,
            Job {
                id,
                waiters: usize::from(!prefetch),
                left: 0,
                prefetch,
                cancel,
                cancelled,
                result: receiver,
            },
        );
        let jobs = self.clone();
        tokio::spawn(async move {
            let outcome = future.await;
            jobs.finish(index, id, outcome, &sender);
        });
        id
    }

    fn finish(
        &self,
        index: u32,
        id: u64,
        outcome: CaramelResult<Vec<u8>>,
        sender: &watch::Sender<Option<SharedResult>>,
    ) {
        let shared = outcome
            .map(Bytes::from)
            .map_err(|err| SharedError::from_error(&err));
        {
            let mut state = lock(&self.state);
            // Requests waiting right now get the segment through `sender` below.
            let taken = state
                .running
                .get(&index)
                .filter(|job| job.id == id)
                .is_some_and(|job| job.waiters > 0);
            if state.running.get(&index).is_some_and(|job| job.id == id) {
                state.running.remove(&index);
            }
            // Done: the window no longer needs it, whether a request took it, it waits in
            // `ready` or it failed. Once it expires or fails, only a new request or a new
            // prefetch starts it again, never the end of another segment (CAR-362).
            state.handed_over(index);
            if let Ok(bytes) = &shared {
                let now = Instant::now();
                state.drop_stale(now);
                state.ready.retain(|r| r.index != index);
                // Kept only for a request still to come: a prefetch, or a player that gave
                // up waiting and will ask again (CAR-292).
                if !taken {
                    state.ready.push_back(Ready {
                        index,
                        bytes: bytes.clone(),
                        at: now,
                    });
                    while state.ready.len() > READY_MAX {
                        state.ready.pop_front();
                    }
                    // Hand the memory back once nobody can use it, even if no request
                    // comes. Weak: a session dropped from the cache frees its segments at
                    // once instead of 30 s later (CAR-341).
                    let state_ref = Arc::downgrade(&self.state);
                    tokio::spawn(async move {
                        tokio::time::sleep(READY_TTL).await;
                        if let Some(state) = state_ref.upgrade() {
                            lock(&state).drop_stale(Instant::now());
                        }
                    });
                }
                // The next segment ahead of the player, if any.
                self.advance(&mut state);
            }
        }
        // Nobody may be waiting any more: that is fine, the result was kept above.
        let _ = sender.send(Some(shared));
    }

    /// A request stopped waiting for job `id` of segment `index`.
    fn leave(&self, index: u32, id: u64) {
        let mut state = lock(&self.state);
        let Some(job) = state.running.get_mut(&index).filter(|job| job.id == id) else {
            return;
        };
        job.waiters = job.waiters.saturating_sub(1);
        if job.waiters > 0 {
            return;
        }
        job.left += 1;
        let left = job.left;
        drop(state);
        let jobs = self.clone();
        let check = async move {
            tokio::time::sleep(ABANDON_GRACE).await;
            jobs.cancel_if_abandoned(index, id, left);
        };
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(check);
            }
            Err(_) => self.cancel_if_abandoned(index, id, left),
        }
    }

    /// Stops job `id` if nobody joined it since its `left`-th time without waiters.
    fn cancel_if_abandoned(&self, index: u32, id: u64, left: u64) {
        let mut state = lock(&self.state);
        if state
            .running
            .get(&index)
            .is_some_and(|job| job.id == id && job.waiters == 0 && job.left == left)
            && let Some(job) = state.running.remove(&index)
        {
            job.cancel.store(true, Ordering::Relaxed);
            job.cancelled.notify_one();
        }
    }

    /// Segments being prepared right now.
    #[cfg(test)]
    fn running(&self) -> usize {
        lock(&self.state).running.len()
    }
}

/// Counts one request waiting for a job, and stops counting it when the request goes away.
struct Waiter {
    jobs: SegmentJobs,
    index: u32,
    id: u64,
}

impl Drop for Waiter {
    fn drop(&mut self) {
        self.jobs.leave(self.index, self.id);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    type BoxedWork = std::pin::Pin<Box<dyn Future<Output = CaramelResult<Vec<u8>>> + Send>>;

    /// Work that counts its runs and finishes when `release` is notified.
    fn slow_work(
        runs: &Arc<AtomicUsize>,
        release: &Arc<Notify>,
        stopped: &Arc<AtomicBool>,
    ) -> impl FnOnce(JobControl) -> BoxedWork + use<> {
        let runs = Arc::clone(runs);
        let release = Arc::clone(release);
        let stopped = Arc::clone(stopped);
        move |control: JobControl| {
            runs.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                tokio::select! {
                    () = release.notified() => Ok(vec![7; 4]),
                    () = control.cancelled.notified() => {
                        stopped.store(control.cancel.load(Ordering::SeqCst), Ordering::SeqCst);
                        Err(CaramelError::Internal("cancelled".into()))
                    }
                }
            })
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_repeated_request_joins_the_running_work() {
        let jobs = SegmentJobs::default();
        let runs = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Notify::new());
        let stopped = Arc::new(AtomicBool::new(false));

        let first = tokio::spawn({
            let jobs = jobs.clone();
            let work = slow_work(&runs, &release, &stopped);
            async move { jobs.get(10, work).await }
        });
        tokio::task::yield_now().await;
        let second = tokio::spawn({
            let jobs = jobs.clone();
            let work = slow_work(&runs, &release, &stopped);
            async move { jobs.get(10, work).await }
        });
        tokio::task::yield_now().await;
        release.notify_one();

        assert_eq!(first.await.unwrap().unwrap().as_ref(), &[7; 4]);
        assert_eq!(second.await.unwrap().unwrap().as_ref(), &[7; 4]);
        assert_eq!(runs.load(Ordering::SeqCst), 1, "segment 10 prepared once");
    }

    /// What Wholphin does: give up after 8 s, then ask again at once. The retry joins the
    /// work instead of starting a second copy.
    #[tokio::test(start_paused = true)]
    async fn a_retry_after_giving_up_joins_the_running_work() {
        let jobs = SegmentJobs::default();
        let runs = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Notify::new());
        let stopped = Arc::new(AtomicBool::new(false));

        let gave_up = tokio::spawn({
            let jobs = jobs.clone();
            let work = slow_work(&runs, &release, &stopped);
            async move { jobs.get(10, work).await }
        });
        tokio::time::sleep(Duration::from_secs(8)).await;
        gave_up.abort();
        let _ = gave_up.await;
        tokio::time::sleep(Duration::from_millis(200)).await;

        let retry = tokio::spawn({
            let jobs = jobs.clone();
            let work = slow_work(&runs, &release, &stopped);
            async move { jobs.get(10, work).await }
        });
        tokio::time::sleep(ABANDON_GRACE).await;
        release.notify_one();
        assert_eq!(retry.await.unwrap().unwrap().as_ref(), &[7; 4]);
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert!(!stopped.load(Ordering::SeqCst));
    }

    /// CAR-292 with CAR-356: the player gave up, the segment finished with nobody waiting,
    /// and the retry gets it at once. Taken, it is not kept any more.
    #[tokio::test(start_paused = true)]
    async fn a_segment_finished_after_the_player_gave_up_waits_for_the_retry() {
        let jobs = SegmentJobs::default();
        let runs = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Notify::new());
        let stopped = Arc::new(AtomicBool::new(false));

        let gave_up = tokio::spawn({
            let jobs = jobs.clone();
            let work = slow_work(&runs, &release, &stopped);
            async move { jobs.get(3, work).await }
        });
        tokio::time::sleep(Duration::from_secs(1)).await;
        gave_up.abort();
        let _ = gave_up.await;
        release.notify_one();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(jobs.running(), 0, "finished within the grace");

        jobs.get(3, slow_work(&runs, &release, &stopped))
            .await
            .unwrap();
        assert_eq!(
            runs.load(Ordering::SeqCst),
            1,
            "the retry did not start new work"
        );
        assert!(lock(&jobs.state).ready.is_empty(), "taken, so not kept");
    }

    /// CAR-356: a segment handed to the request that waited for it is not kept as well.
    #[tokio::test(start_paused = true)]
    async fn a_segment_handed_over_is_not_kept() {
        let jobs = SegmentJobs::default();
        for index in 0..5 {
            jobs.get(index, |_| async move { Ok(vec![1; 8]) })
                .await
                .unwrap();
        }
        assert!(lock(&jobs.state).ready.is_empty());
    }

    /// A segment nobody takes goes after READY_TTL, so the memory goes back.
    #[tokio::test(start_paused = true)]
    async fn a_segment_nobody_takes_is_dropped_after_the_ttl() {
        let jobs = SegmentJobs::default();
        jobs.prefetch(7, 100, |_, _| async move { Ok(vec![1; 8]) });
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert!(lock(&jobs.state).is_ready(7));
        tokio::time::sleep(READY_TTL + Duration::from_secs(1)).await;
        assert!(lock(&jobs.state).ready.is_empty());
    }

    /// A segment prepared ahead that nobody took is not prepared again after it expired:
    /// the next segment finished elsewhere (a seek) must not restart the old window.
    #[tokio::test(start_paused = true)]
    async fn an_expired_prefetch_is_not_prepared_again() {
        let jobs = SegmentJobs::default();
        let runs = Arc::new(AtomicUsize::new(0));
        jobs.prefetch(7, 100, {
            let runs = Arc::clone(&runs);
            move |_, _| {
                runs.fetch_add(1, Ordering::SeqCst);
                async move { Ok(vec![1; 8]) }
            }
        });
        tokio::time::sleep(READY_TTL + Duration::from_secs(1)).await;
        assert!(lock(&jobs.state).ready.is_empty());
        jobs.get(40, |_| async move { Ok(vec![2; 8]) })
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(runs.load(Ordering::SeqCst), 1, "segment 7 prepared once");
        assert!(!lock(&jobs.state).is_ready(7));
    }

    /// A segment prepared ahead that failed is not tried again by the next segment finished
    /// elsewhere (a seek): only a new request or a new prefetch starts it.
    #[tokio::test(start_paused = true)]
    async fn a_failed_prefetch_is_not_started_again() {
        let jobs = SegmentJobs::default();
        let runs = Arc::new(AtomicUsize::new(0));
        jobs.prefetch(7, 100, {
            let runs = Arc::clone(&runs);
            move |_, _| {
                runs.fetch_add(1, Ordering::SeqCst);
                async move { Err(CaramelError::Internal("read error".into())) }
            }
        });
        tokio::time::sleep(Duration::from_millis(10)).await;
        jobs.get(40, |_| async move { Ok(vec![2; 8]) })
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(runs.load(Ordering::SeqCst), 1, "segment 7 tried once");
    }

    /// A new window over a segment already ready leaves it alone, and once it expires the
    /// next segment finished elsewhere (a seek) does not prepare it again.
    #[tokio::test(start_paused = true)]
    async fn a_ready_segment_asked_ahead_again_is_not_restarted_after_it_expires() {
        let jobs = SegmentJobs::default();
        let runs = Arc::new(AtomicUsize::new(0));
        let work = {
            let runs = Arc::clone(&runs);
            move |_, _| {
                runs.fetch_add(1, Ordering::SeqCst);
                async move { Ok(vec![1; 8]) }
            }
        };
        jobs.prefetch(7, 100, work.clone());
        tokio::time::sleep(Duration::from_millis(10)).await;
        jobs.prefetch(7, 100, work);
        tokio::time::sleep(READY_TTL + Duration::from_secs(1)).await;
        jobs.get(40, |_| async move { Ok(vec![2; 8]) })
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(runs.load(Ordering::SeqCst), 1, "segment 7 prepared once");
    }

    /// Each segment ahead is admitted when it starts, not only when the window is set: a
    /// refusal drops the window, and no later segment ending starts it.
    #[tokio::test(start_paused = true)]
    async fn every_segment_ahead_is_admitted_when_it_starts() {
        let jobs = SegmentJobs::default();
        let runs = Arc::new(AtomicUsize::new(0));
        let asked = Arc::new(AtomicUsize::new(0));
        jobs.prefetch_if(
            7,
            100,
            {
                let asked = Arc::clone(&asked);
                move |_| {
                    asked.fetch_add(1, Ordering::SeqCst);
                    false
                }
            },
            {
                let runs = Arc::clone(&runs);
                move |_, _| {
                    runs.fetch_add(1, Ordering::SeqCst);
                    async move { Ok(vec![1; 8]) }
                }
            },
        );
        jobs.get(40, |_| async move { Ok(vec![2; 8]) })
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert_eq!(runs.load(Ordering::SeqCst), 0, "nothing prepared ahead");
        assert!(lock(&jobs.state).ahead.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn abandoned_work_stops_after_the_grace() {
        let jobs = SegmentJobs::default();
        let runs = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Notify::new());
        let stopped = Arc::new(AtomicBool::new(false));

        let request = tokio::spawn({
            let jobs = jobs.clone();
            let work = slow_work(&runs, &release, &stopped);
            async move { jobs.get(4, work).await }
        });
        tokio::task::yield_now().await;
        request.abort();
        let _ = request.await;
        assert_eq!(jobs.running(), 1, "still running during the grace");

        tokio::time::sleep(ABANDON_GRACE + Duration::from_millis(10)).await;
        tokio::task::yield_now().await;
        assert_eq!(jobs.running(), 0);
        assert!(stopped.load(Ordering::SeqCst), "the work saw its stop flag");
    }

    /// [`slow_work`] for any segment, as `prefetch` takes it.
    fn factory(
        runs: &Arc<AtomicUsize>,
        release: &Arc<Notify>,
        stopped: &Arc<AtomicBool>,
    ) -> impl Fn(u32, JobControl) -> BoxedWork + Send + Sync + 'static {
        let (runs, release, stopped) = (Arc::clone(runs), Arc::clone(release), Arc::clone(stopped));
        move |_, control| slow_work(&runs, &release, &stopped)(control)
    }

    #[tokio::test(start_paused = true)]
    async fn a_prefetched_segment_is_served_without_new_work() {
        let jobs = SegmentJobs::default();
        let runs = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Notify::new());
        let stopped = Arc::new(AtomicBool::new(false));

        // The last segment of the film: nothing to prepare past it.
        jobs.prefetch(5, 6, factory(&runs, &release, &stopped));
        // Nobody waits for it, yet it is not stopped after the grace.
        tokio::time::sleep(ABANDON_GRACE * 2).await;
        assert_eq!(jobs.running(), 1);
        // The player asks while it runs: it joins.
        let request = tokio::spawn({
            let jobs = jobs.clone();
            let work = slow_work(&runs, &release, &stopped);
            async move { jobs.get(5, work).await }
        });
        tokio::task::yield_now().await;
        release.notify_one();
        assert_eq!(request.await.unwrap().unwrap().as_ref(), &[7; 4]);
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert!(!stopped.load(Ordering::SeqCst));
    }

    /// Finished before the player asks: served from memory, then forgotten.
    #[tokio::test(start_paused = true)]
    async fn a_segment_prepared_ahead_is_handed_over_once() {
        let jobs = SegmentJobs::default();
        let runs = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Notify::new());
        let stopped = Arc::new(AtomicBool::new(false));
        jobs.prefetch(5, 100, factory(&runs, &release, &stopped));
        tokio::task::yield_now().await;
        release.notify_one();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(jobs.running(), 0, "window of one: nothing past 5");

        let bytes = jobs
            .get(5, slow_work(&runs, &release, &stopped))
            .await
            .unwrap();
        assert_eq!(bytes.as_ref(), &[7; 4]);
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert!(lock(&jobs.state).ready.is_empty());
    }

    /// After a seek the old prefetch is useless: a new one stops it.
    #[tokio::test(start_paused = true)]
    async fn a_new_prefetch_stops_the_old_one() {
        let jobs = SegmentJobs::default();
        let runs = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Notify::new());
        let old_stopped = Arc::new(AtomicBool::new(false));
        let new_stopped = Arc::new(AtomicBool::new(false));

        jobs.prefetch(5, 100, factory(&runs, &release, &old_stopped));
        tokio::task::yield_now().await;
        assert_eq!(jobs.running(), 1, "segment 5 first, 6 after it");
        jobs.prefetch(40, 100, factory(&runs, &release, &new_stopped));
        tokio::task::yield_now().await;
        assert!(old_stopped.load(Ordering::SeqCst));
        assert!(!new_stopped.load(Ordering::SeqCst));
        assert_eq!(jobs.running(), 1, "segment 40");
    }

    /// One segment ahead of the player, and nothing past it until the player moves on.
    #[tokio::test(start_paused = true)]
    async fn one_segment_is_prepared_ahead() {
        let jobs = SegmentJobs::default();
        let started = Arc::new(Mutex::new(Vec::new()));
        let release = Arc::new(Notify::new());
        let work = {
            let started = Arc::clone(&started);
            let release = Arc::clone(&release);
            move |index: u32, _control: JobControl| {
                started.lock().unwrap().push(index);
                let release = Arc::clone(&release);
                async move {
                    release.notified().await;
                    Ok(vec![1; 4])
                }
            }
        };
        jobs.prefetch(8, 100, work.clone());
        tokio::task::yield_now().await;
        assert_eq!(*started.lock().unwrap(), vec![8]);
        release.notify_one();
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
        // Window full: nothing past 8 until the player moves on.
        assert_eq!(*started.lock().unwrap(), vec![8]);
        assert_eq!(jobs.running(), 0);
        jobs.prefetch(9, 100, work);
        tokio::task::yield_now().await;
        assert_eq!(*started.lock().unwrap(), vec![8, 9]);
    }

    /// Playing on: the window moves by one, only the new segment starts.
    #[tokio::test(start_paused = true)]
    async fn moving_the_window_keeps_the_work_already_running() {
        let jobs = SegmentJobs::default();
        let runs = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Notify::new());
        let stopped = Arc::new(AtomicBool::new(false));
        jobs.prefetch(1, 100, factory(&runs, &release, &stopped));
        tokio::task::yield_now().await;
        jobs.prefetch(2, 100, factory(&runs, &release, &stopped));
        tokio::task::yield_now().await;
        // 1 was not asked for and is out of the window now: it stops, and 2 starts.
        assert!(stopped.load(Ordering::SeqCst));
        assert_eq!(runs.load(Ordering::SeqCst), 2, "1, then 2");
        assert_eq!(jobs.running(), 1);
    }

    /// The grace counts from the last request that left, not the first.
    #[tokio::test(start_paused = true)]
    async fn the_grace_restarts_when_a_retry_leaves_too() {
        let jobs = SegmentJobs::default();
        let runs = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Notify::new());
        let stopped = Arc::new(AtomicBool::new(false));
        let ask = || {
            let jobs = jobs.clone();
            let work = slow_work(&runs, &release, &stopped);
            tokio::spawn(async move { jobs.get(4, work).await })
        };

        let first = ask();
        tokio::task::yield_now().await;
        first.abort();
        let _ = first.await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        let retry = ask();
        tokio::time::sleep(Duration::from_secs(1)).await;
        retry.abort();
        let _ = retry.await;

        // 3.5 s after the first left, 1.5 s after the retry left: still running.
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        tokio::task::yield_now().await;
        assert_eq!(jobs.running(), 1);
        tokio::time::sleep(Duration::from_secs(2)).await;
        tokio::task::yield_now().await;
        assert_eq!(jobs.running(), 0);
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn an_error_reaches_every_waiter_and_is_not_kept() {
        let jobs = SegmentJobs::default();
        let err = jobs
            .get(99, |_| async move {
                Err(CaramelError::NotFound(
                    "HLS segment index 99 out of range".into(),
                ))
            })
            .await
            .unwrap_err();
        assert!(matches!(err, CaramelError::NotFound(_)), "{err}");
        assert!(lock(&jobs.state).ready.is_empty());
        assert_eq!(jobs.running(), 0);
    }

    /// CAR-341: a session thrown out of the cache must hand its finished segments back at
    /// once. The 30 s clean-up timer must not keep them alive on its own: with more players
    /// than cached sessions, every request opened a new session and each one kept its last
    /// segment for 30 s (7.6 GB for 8 players of a 12 Mbit/s film).
    #[tokio::test(start_paused = true)]
    async fn a_dropped_session_frees_its_finished_segments_at_once() {
        let jobs = SegmentJobs::default();
        let bytes = jobs
            .get(3, |_control| async { Ok(vec![1; 1024]) })
            .await
            .unwrap();
        assert_eq!(bytes.len(), 1024);
        drop(bytes);
        let state = Arc::downgrade(&jobs.state);
        drop(jobs);
        tokio::task::yield_now().await;
        assert!(
            state.upgrade().is_none(),
            "nothing but the dropped session may hold its finished segments"
        );
    }
}
