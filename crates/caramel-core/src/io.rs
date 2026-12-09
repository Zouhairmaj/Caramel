//! File reading helpers shared by the container parsers.

use std::io::{BufReader, Read, Seek, SeekFrom};

/// Buffer size of a [`TrackedReader`]: container headers are read in a handful of reads.
pub const TRACKED_READER_BUF_BYTES: usize = 64 * 1024;

/// A buffered reader that knows where it is.
///
/// The container parsers ask "where am I?" before every element and jump to "the end of
/// this element" after it. On a plain [`BufReader`] each question is a system call
/// (`lseek`) and each absolute jump throws the buffer away, so the next read goes back to
/// the disk: probing one Matroska file made about a hundred thousand system calls.
/// Here the position is counted in memory, and a jump that lands inside the buffer only
/// moves a cursor.
#[derive(Debug)]
pub struct TrackedReader<R> {
    inner: BufReader<R>,
    pos: u64,
}

impl<R: Read + Seek> TrackedReader<R> {
    /// Wrap `inner`, which must be positioned at its start.
    pub fn new(inner: R) -> Self {
        Self::with_capacity(TRACKED_READER_BUF_BYTES, inner)
    }

    /// Wrap `inner`, which must be positioned at its start, with a buffer of `capacity` bytes.
    pub fn with_capacity(capacity: usize, inner: R) -> Self {
        Self {
            inner: BufReader::with_capacity(capacity, inner),
            pos: 0,
        }
    }

    /// The wrapped reader. Reading or seeking it directly desynchronizes this one.
    pub fn get_ref(&self) -> &R {
        self.inner.get_ref()
    }

    fn move_by(&mut self, delta: i64) -> std::io::Result<u64> {
        let target = self.pos.checked_add_signed(delta).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "seek before the start of the file or past the largest offset",
            )
        })?;
        // Inside the buffer this moves a cursor; outside it is one `lseek`.
        self.inner.seek_relative(delta)?;
        self.pos = target;
        Ok(target)
    }
}

impl<R: Read> Read for TrackedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for TrackedReader<R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        match to {
            SeekFrom::Start(target) => {
                let delta = if target >= self.pos {
                    i64::try_from(target - self.pos).ok()
                } else {
                    i64::try_from(self.pos - target).ok().map(|back| -back)
                };
                match delta {
                    Some(delta) => self.move_by(delta),
                    // Further than an `i64` can say (never on a real file).
                    None => {
                        self.pos = self.inner.seek(SeekFrom::Start(target))?;
                        Ok(self.pos)
                    }
                }
            }
            SeekFrom::Current(delta) => self.move_by(delta),
            SeekFrom::End(_) => {
                self.pos = self.inner.seek(to)?;
                Ok(self.pos)
            }
        }
    }

    fn stream_position(&mut self) -> std::io::Result<u64> {
        Ok(self.pos)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// Counts what reaches the wrapped reader: each one is a system call on a file.
    struct Counting {
        inner: Cursor<Vec<u8>>,
        reads: usize,
        seeks: usize,
    }

    impl Read for Counting {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.reads += 1;
            self.inner.read(buf)
        }
    }

    impl Seek for Counting {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.seeks += 1;
            self.inner.seek(to)
        }
    }

    fn reader(len: usize, capacity: usize) -> TrackedReader<Counting> {
        let data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
        TrackedReader::with_capacity(
            capacity,
            Counting {
                inner: Cursor::new(data),
                reads: 0,
                seeks: 0,
            },
        )
    }

    fn byte_at(reader: &mut TrackedReader<Counting>) -> u8 {
        let mut one = [0u8; 1];
        reader.read_exact(&mut one).unwrap();
        one[0]
    }

    #[test]
    fn position_and_short_jumps_cost_no_call_to_the_file() {
        let mut r = reader(10_000, 4096);
        assert_eq!(byte_at(&mut r), 0);
        // Walk elements the way the parsers do: ask the position, jump to the end.
        for step in 1..=100u64 {
            let pos = r.stream_position().unwrap();
            assert_eq!(pos, (step - 1) * 20 + 1);
            r.seek(SeekFrom::Start(step * 20)).unwrap();
            assert_eq!(byte_at(&mut r), ((step * 20) % 251) as u8);
        }
        // A jump back inside the buffer, and a relative one.
        r.seek(SeekFrom::Start(5)).unwrap();
        assert_eq!(byte_at(&mut r), 5);
        r.seek(SeekFrom::Current(-2)).unwrap();
        assert_eq!(byte_at(&mut r), 4);
        let counted = r.get_ref();
        assert_eq!(counted.reads, 1, "one buffer fill serves everything");
        assert_eq!(counted.seeks, 0);
    }

    #[test]
    fn far_jumps_and_the_end_stay_exact() {
        let mut r = reader(100_000, 1024);
        r.seek(SeekFrom::Start(50_000)).unwrap();
        assert_eq!(r.stream_position().unwrap(), 50_000);
        assert_eq!(byte_at(&mut r), (50_000 % 251) as u8);
        r.seek(SeekFrom::Start(10)).unwrap();
        assert_eq!(byte_at(&mut r), 10);
        assert_eq!(r.seek(SeekFrom::End(0)).unwrap(), 100_000);
        assert_eq!(r.stream_position().unwrap(), 100_000);
        assert_eq!(r.seek(SeekFrom::End(-1)).unwrap(), 99_999);
        assert_eq!(byte_at(&mut r), (99_999 % 251) as u8);
        assert_eq!(r.stream_position().unwrap(), 100_000);
        // Past the end is allowed, like on a file; reading there gives nothing.
        r.seek(SeekFrom::Start(200_000)).unwrap();
        let mut buf = [0u8; 4];
        assert_eq!(r.read(&mut buf).unwrap(), 0);
        assert_eq!(r.stream_position().unwrap(), 200_000);
        assert!(r.seek(SeekFrom::Current(-300_000)).is_err());
        assert_eq!(
            r.stream_position().unwrap(),
            200_000,
            "a refused jump moves nothing"
        );
    }

    #[test]
    fn large_reads_keep_the_count() {
        let mut r = reader(50_000, 1024);
        let mut big = vec![0u8; 30_000];
        r.read_exact(&mut big).unwrap();
        assert_eq!(r.stream_position().unwrap(), 30_000);
        assert_eq!(big[29_999], (29_999 % 251) as u8);
        assert_eq!(byte_at(&mut r), (30_000 % 251) as u8);
    }
}
