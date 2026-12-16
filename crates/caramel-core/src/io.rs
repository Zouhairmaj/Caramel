//! File reading helpers shared by the container parsers.

use std::io::{Read, Seek, SeekFrom};

/// Buffer size of a [`TrackedReader`]: container headers are read in a handful of reads.
pub const TRACKED_READER_BUF_BYTES: usize = 64 * 1024;

/// First fill after a jump: one memory page.
const FIRST_FILL_BYTES: usize = 4 * 1024;

/// A buffered reader that knows where it is.
///
/// The container parsers ask "where am I?" before every element and jump to "the end of
/// this element" after it. On a plain [`std::io::BufReader`] each question is a system
/// call (`lseek`) and each absolute jump throws the buffer away, so the next read goes
/// back to the disk: probing one Matroska file made about a hundred thousand system calls.
/// Here the position is counted in memory, a jump that lands inside the buffer only moves
/// a cursor, and a jump elsewhere costs nothing until the next read.
///
/// The buffer fills the way the kernel reads ahead: the first fill after a jump is one
/// page, and when the caller reads well into a fill and carries on past it (skipping less
/// than it just read), the next fill doubles, up to the capacity. Hopping from element header to element header, as the cluster scan
/// of a Matroska file without `Cues` does, then reads a page per element instead of a
/// whole buffer: 472 MB of a 641 MB film before, 59 MB now (`CAR-350`).
#[derive(Debug)]
pub struct TrackedReader<R> {
    inner: R,
    buf: Box<[u8]>,
    /// File offset of `buf[0]`.
    buf_start: u64,
    /// Valid bytes in `buf`.
    filled: usize,
    /// Logical position.
    pos: u64,
    /// Where `inner` stands, when known: reading there needs no `lseek`.
    inner_pos: Option<u64>,
    /// Size of the last fill or direct read.
    last_size: usize,
    /// File offset where the last fill or direct read ended.
    last_end: u64,
    /// The caller read into the second half of the last fill (or made a direct read): it
    /// walks through the file rather than hopping over it.
    drained: bool,
}

impl<R: Read + Seek> TrackedReader<R> {
    /// Wrap `inner`, which must be positioned at its start.
    pub fn new(inner: R) -> Self {
        Self::with_capacity(TRACKED_READER_BUF_BYTES, inner)
    }

    /// Wrap `inner`, which must be positioned at its start, with a buffer of `capacity` bytes.
    pub fn with_capacity(capacity: usize, inner: R) -> Self {
        let capacity = capacity.max(1);
        Self {
            inner,
            buf: vec![0; capacity].into_boxed_slice(),
            buf_start: 0,
            filled: 0,
            pos: 0,
            inner_pos: Some(0),
            last_size: 0,
            last_end: 0,
            drained: false,
        }
    }

    /// The wrapped reader. Reading or seeking it directly desynchronizes this one.
    pub fn get_ref(&self) -> &R {
        &self.inner
    }

    fn move_to(&mut self, target: u64) -> u64 {
        self.pos = target;
        target
    }

    /// Puts `inner` at the logical position.
    fn sync_inner(&mut self) -> std::io::Result<()> {
        if self.inner_pos != Some(self.pos) {
            self.inner_pos = None;
            self.inner.seek(SeekFrom::Start(self.pos))?;
            self.inner_pos = Some(self.pos);
        }
        Ok(())
    }

    /// Refills the buffer at the logical position. Returns the bytes now available.
    fn fill(&mut self) -> std::io::Result<usize> {
        let capacity = self.buf.len();
        // The caller read well into the last fill and carries on past it, skipping less
        // than it just read: grow. Anywhere else (a jump, or a fill barely touched before
        // jumping on, as when hopping from element header to element header): one page.
        let carries_on = self.drained
            && self.pos >= self.last_end
            && self.pos - self.last_end <= self.last_size as u64;
        let want = if carries_on {
            self.last_size.saturating_mul(2).max(FIRST_FILL_BYTES)
        } else {
            FIRST_FILL_BYTES
        }
        .min(capacity);
        self.sync_inner()?;
        self.buf_start = self.pos;
        self.filled = 0;
        self.drained = false;
        let n = loop {
            match self.inner.read(&mut self.buf[..want]) {
                Ok(n) => break n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    self.inner_pos = None;
                    return Err(e);
                }
            }
        };
        self.filled = n;
        self.last_size = n;
        self.last_end = self.pos + n as u64;
        self.inner_pos = Some(self.last_end);
        Ok(n)
    }
}

impl<R: Read + Seek> TrackedReader<R> {
    /// The buffered bytes from the logical position on (empty when it is outside the buffer).
    #[inline]
    fn buffered(&self) -> &[u8] {
        match self.pos.checked_sub(self.buf_start) {
            Some(offset) if offset < self.filled as u64 => usize::try_from(offset)
                .ok()
                .and_then(|offset| self.buf.get(offset..self.filled))
                .unwrap_or_default(),
            _ => &[],
        }
    }

    /// Moves the logical position `n` bytes on inside the buffer.
    #[inline]
    fn consume(&mut self, n: usize) {
        self.pos += n as u64;
        if !self.drained && self.pos - self.buf_start >= (self.filled as u64).div_ceil(2) {
            self.drained = true;
        }
    }
}

impl<R: Read + Seek> Read for TrackedReader<R> {
    #[inline]
    fn read_exact(&mut self, out: &mut [u8]) -> std::io::Result<()> {
        // Most reads are a few header bytes already in the buffer.
        let available = self.buffered();
        if out.len() <= available.len() {
            out.copy_from_slice(&available[..out.len()]);
            self.consume(out.len());
            return Ok(());
        }
        let mut rest = out;
        while !rest.is_empty() {
            match self.read(rest) {
                Ok(0) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "failed to fill whole buffer",
                    ));
                }
                Ok(n) => rest = &mut rest[n..],
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.buffered().is_empty() {
            // A read as large as the buffer goes straight to the file.
            if out.len() >= self.buf.len() {
                self.sync_inner()?;
                let n = match self.inner.read(out) {
                    Ok(n) => n,
                    Err(e) => {
                        self.inner_pos = None;
                        return Err(e);
                    }
                };
                self.pos += n as u64;
                self.inner_pos = Some(self.pos);
                self.last_size = n;
                self.last_end = self.pos;
                self.drained = true;
                return Ok(n);
            }
            if self.fill()? == 0 {
                return Ok(0);
            }
        }
        let available = self.buffered();
        let n = available.len().min(out.len());
        out[..n].copy_from_slice(&available[..n]);
        self.consume(n);
        Ok(n)
    }
}

impl<R: Read + Seek> Seek for TrackedReader<R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        match to {
            SeekFrom::Start(target) => Ok(self.move_to(target)),
            SeekFrom::Current(delta) => {
                let target = self.pos.checked_add_signed(delta).ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "seek before the start of the file or past the largest offset",
                    )
                })?;
                Ok(self.move_to(target))
            }
            SeekFrom::End(_) => {
                self.inner_pos = None;
                let target = self.inner.seek(to)?;
                self.inner_pos = Some(target);
                Ok(self.move_to(target))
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
        bytes: usize,
    }

    impl Read for Counting {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.reads += 1;
            let n = self.inner.read(buf)?;
            self.bytes += n;
            Ok(n)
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
                bytes: 0,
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

    #[test]
    fn hopping_over_large_elements_reads_only_their_headers() {
        // The cluster scan of a Matroska file without `Cues`: read a few header bytes,
        // then jump to the next element, 64 KiB further. Filling a whole 64 KiB buffer at
        // each stop would read the whole file to learn a few bytes per element.
        const STRIDE: u64 = 64 * 1024;
        const ELEMENTS: u64 = 64;
        let mut r = reader(usize::try_from(STRIDE * ELEMENTS).unwrap(), 64 * 1024);
        let mut head = [0u8; 32];
        for element in 0..ELEMENTS {
            r.seek(SeekFrom::Start(element * STRIDE)).unwrap();
            r.read_exact(&mut head).unwrap();
            assert_eq!(head[0], ((element * STRIDE) % 251) as u8);
        }
        let read = r.get_ref().bytes;
        assert!(
            read <= usize::try_from(ELEMENTS).unwrap() * 4096,
            "read {read} bytes to learn {} header bytes",
            ELEMENTS * 32
        );
    }

    #[test]
    fn sequential_reads_grow_back_to_the_full_buffer() {
        // After a jump the first fill is small, then a straight read gets back to whole
        // buffers: reading 1 MiB one byte at a time stays a few dozen calls.
        let mut r = reader(2 * 1024 * 1024, 64 * 1024);
        r.seek(SeekFrom::Start(100_000)).unwrap();
        for i in 0..1024 * 1024u64 {
            assert_eq!(byte_at(&mut r), ((100_000 + i) % 251) as u8);
        }
        let reads = r.get_ref().reads;
        assert!(reads <= 24, "{reads} calls to the file");
    }

    #[test]
    fn short_skips_forward_keep_the_large_buffer() {
        // Skipping the blocks of an unwanted track inside a cluster: small gaps between
        // reads must not shrink the buffer back to one page each time.
        let mut r = reader(4 * 1024 * 1024, 64 * 1024);
        let mut block = [0u8; 2000];
        let mut pos = 0u64;
        while pos + 4000 < 4 * 1024 * 1024 {
            r.seek(SeekFrom::Start(pos)).unwrap();
            r.read_exact(&mut block).unwrap();
            assert_eq!(block[1999], ((pos + 1999) % 251) as u8);
            pos += 4000;
        }
        let reads = r.get_ref().reads;
        assert!(reads <= 80, "{reads} calls to the file");
    }
}
