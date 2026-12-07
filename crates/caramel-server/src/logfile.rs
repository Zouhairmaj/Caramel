//! Size-rotated log file for `tracing` output, written by a dedicated thread.
//!
//! `caramel.log` is rotated to `caramel.log.1` once it reaches the configured size; older
//! copies shift to `.2`, `.3`… and the oldest is deleted, so the total disk usage stays
//! bounded at about `max_bytes × (keep + 1)`.
//!
//! Request handlers never touch the disk: each log line is handed to a bounded queue and
//! a background thread writes it. If the disk stalls and the queue fills up, new lines are
//! dropped (and counted) instead of blocking the server.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::thread::JoinHandle;

use tracing_subscriber::fmt::MakeWriter;

/// Number of rotated copies kept next to the live file (`.1` … `.KEEP`).
pub const DEFAULT_KEEP: usize = 2;

/// Log lines that may wait for the writer thread before new ones are dropped.
const QUEUE_CAPACITY: usize = 8_192;

/// Longest record kept, in bytes; longer ones are cut. With [`QUEUE_CAPACITY`] this
/// bounds the queue to about 32 MiB even if the disk stops completely.
const MAX_RECORD_BYTES: usize = 4_096;

/// Copy a record, cutting it to [`MAX_RECORD_BYTES`] (on a UTF-8 boundary) if needed.
fn bounded_record(buf: &[u8]) -> Vec<u8> {
    if buf.len() <= MAX_RECORD_BYTES {
        return buf.to_vec();
    }
    const MARK: &[u8] = "… [cut]\n".as_bytes();
    let mut end = MAX_RECORD_BYTES - MARK.len();
    while end > 0 && (buf[end] & 0b1100_0000) == 0b1000_0000 {
        end -= 1;
    }
    let mut out = Vec::with_capacity(end + MARK.len());
    out.extend_from_slice(&buf[..end]);
    out.extend_from_slice(MARK);
    out
}

/// A log file that rotates itself by size. Single-threaded: used by the writer thread.
pub struct RotatingFile {
    path: PathBuf,
    file: File,
    size: u64,
    max_bytes: u64,
    keep: usize,
    /// Opens the live file after a rotation (replaceable in tests to inject failures).
    reopen: fn(&Path) -> io::Result<File>,
    /// Set when a failed rotation left the handle on a renamed file: further rotations
    /// would move or delete the file being written, so they stop until restart.
    rotation_disabled: bool,
}

impl RotatingFile {
    /// Open (or create) `path` for appending. If the existing file is already larger than
    /// `max_bytes` (for instance a log left by an older version), it is rotated right away.
    pub fn open(path: impl Into<PathBuf>, max_bytes: u64, keep: usize) -> io::Result<Self> {
        let path = path.into();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let file = open_append(&path)?;
        let size = file.metadata()?.len();
        let mut log = Self {
            path,
            file,
            size,
            max_bytes: max_bytes.max(1),
            keep,
            reopen: open_append,
            rotation_disabled: false,
        };
        if log.size >= log.max_bytes {
            log.rotate()?;
        }
        Ok(log)
    }

    fn rotated_path(&self, index: usize) -> PathBuf {
        let mut name = self.path.as_os_str().to_owned();
        name.push(format!(".{index}"));
        PathBuf::from(name)
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.file.flush()?;
        if self.keep == 0 {
            self.file = open_truncate(&self.path)?;
            self.size = 0;
            return Ok(());
        }
        let oldest = self.rotated_path(self.keep);
        if oldest.exists() {
            std::fs::remove_file(&oldest)?;
        }
        for index in (1..self.keep).rev() {
            let from = self.rotated_path(index);
            if from.exists() {
                std::fs::rename(&from, self.rotated_path(index + 1))?;
            }
        }
        let first = self.rotated_path(1);
        std::fs::rename(&self.path, &first)?;
        match (self.reopen)(&self.path) {
            Ok(file) => {
                self.file = file;
                self.size = 0;
                Ok(())
            }
            Err(err) => {
                // Put the live file back so the current handle keeps writing to
                // `caramel.log` and the next rotation does not shift it away.
                if let Err(restore_err) = std::fs::rename(&first, &self.path) {
                    // The handle now points at `.1`: never rotate again, or that file
                    // would be moved and then deleted while it is being written.
                    self.rotation_disabled = true;
                    return Err(io::Error::new(
                        restore_err.kind(),
                        format!(
                            "{err}; restoring the live file also failed: {restore_err}; rotation stopped until restart"
                        ),
                    ));
                }
                Err(err)
            }
        }
    }

    /// Append one formatted log record, rotating first if it would exceed the limit.
    pub fn write_record(&mut self, buf: &[u8]) -> io::Result<()> {
        if !self.rotation_disabled && self.size > 0 && self.size + buf.len() as u64 > self.max_bytes
        {
            // A failed rotation must never stop logging: keep appending to the live file.
            if let Err(err) = self.rotate() {
                let _ = writeln!(self.file, "caramel: log rotation failed: {err}");
            }
        }
        self.file.write_all(buf)?;
        self.size += buf.len() as u64;
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

fn open_append(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

fn open_truncate(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)
}

/// `MakeWriter` handed to `tracing`: queues each record for the writer thread.
#[derive(Clone)]
pub struct QueuedLogWriter {
    tx: SyncSender<Vec<u8>>,
    dropped: Arc<AtomicU64>,
}

impl Write for QueuedLogWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self.tx.try_send(bounded_record(buf)) {
            Ok(()) => {}
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for QueuedLogWriter {
    type Writer = QueuedLogWriter;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Keeps the writer thread alive; dropping it writes every queued line and stops the thread.
pub struct LogFileGuard {
    tx: Option<SyncSender<Vec<u8>>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for LogFileGuard {
    fn drop(&mut self) {
        // The thread exits once every sender is gone. `tracing` keeps a clone of the
        // writer for the whole process, so ask it to stop with an empty record.
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Vec::new());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Open `path` and start the writer thread.
pub fn spawn_log_file(
    path: &Path,
    max_bytes: u64,
    keep: usize,
) -> io::Result<(QueuedLogWriter, LogFileGuard)> {
    let file = RotatingFile::open(path, max_bytes, keep)?;
    let (tx, rx) = sync_channel::<Vec<u8>>(QUEUE_CAPACITY);
    let dropped = Arc::new(AtomicU64::new(0));
    let dropped_bg = Arc::clone(&dropped);
    let thread = std::thread::Builder::new()
        .name("caramel-log".to_owned())
        .spawn(move || writer_loop(file, &rx, &dropped_bg))?;
    Ok((
        QueuedLogWriter {
            tx: tx.clone(),
            dropped,
        },
        LogFileGuard {
            tx: Some(tx),
            thread: Some(thread),
        },
    ))
}

fn writer_loop(mut file: RotatingFile, rx: &Receiver<Vec<u8>>, dropped: &AtomicU64) {
    while let Ok(record) = rx.recv() {
        if record.is_empty() {
            break;
        }
        let lost = dropped.swap(0, Ordering::Relaxed);
        if lost > 0 {
            let note = format!("caramel: {lost} log lines dropped (disk too slow)\n");
            let _ = file.write_record(note.as_bytes());
        }
        let _ = file.write_record(&record);
        // Flush when the queue is drained so a crash loses as little as possible.
        if let Ok(next) = rx.try_recv() {
            if next.is_empty() {
                break;
            }
            let _ = file.write_record(&next);
        } else {
            let _ = file.flush();
        }
    }
    let _ = file.flush();
}

/// Read the last `max_lines` lines of the log at `path`, oldest first.
///
/// Only the end of the file is read (at most `max_bytes` in total), never the whole
/// log. When the live file was read from its very start and still holds fewer lines
/// than asked (it has just been rotated), the missing ones are taken from the end of
/// `<path>.1`. A rotation between the two reads can repeat a few lines.
pub fn read_tail(path: &Path, max_lines: usize, max_bytes: u64) -> io::Result<Vec<String>> {
    let (mut lines, reached_start) = match tail_of_file(path, max_lines, max_bytes) {
        Ok(tail) => tail,
        // Mid-rotation the live file is briefly missing: everything is in `.1`.
        Err(err) if err.kind() == io::ErrorKind::NotFound => (Vec::new(), true),
        Err(err) => return Err(err),
    };
    if reached_start && lines.len() < max_lines {
        let used: u64 = lines.iter().map(|line| line.len() as u64 + 1).sum();
        let mut previous = path.as_os_str().to_owned();
        previous.push(".1");
        let budget = max_bytes.saturating_sub(used);
        if budget > 0 {
            match tail_of_file(Path::new(&previous), max_lines - lines.len(), budget) {
                Ok((mut older, _)) => {
                    older.append(&mut lines);
                    lines = older;
                }
                // Neither file exists: report it, do not pretend the log is empty.
                Err(err) if lines.is_empty() && !path.exists() => return Err(err),
                Err(_) => {}
            }
        }
    }
    Ok(lines)
}

/// Last lines of one file, and whether the read went back to the start of the file.
fn tail_of_file(path: &Path, max_lines: usize, max_bytes: u64) -> io::Result<(Vec<String>, bool)> {
    use std::io::{Read, Seek, SeekFrom};

    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(max_bytes);
    // Read one byte earlier to know whether `start` falls on a line boundary.
    let from = start.saturating_sub(1);
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    file.take(max_bytes + (start - from))
        .read_to_end(&mut bytes)?;

    let mut window = bytes.as_slice();
    if start > 0 {
        let on_boundary = window.first() == Some(&b'\n');
        window = &window[1..];
        if !on_boundary {
            // Starting inside a line: drop what is left of it.
            let next = window.iter().position(|b| *b == b'\n');
            window = next.map_or(&[][..], |at| &window[at + 1..]);
        }
    }
    let text = String::from_utf8_lossy(window);
    let lines: Vec<&str> = text.lines().collect();
    let skip = lines.len().saturating_sub(max_lines);
    let reached_start = start == 0 && skip == 0;
    Ok((
        lines[skip..]
            .iter()
            .map(|line| (*line).to_owned())
            .collect(),
        reached_start,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn rotates_when_size_is_reached_and_keeps_bounded_copies() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("caramel.log");
        let mut log = RotatingFile::open(&path, 20, 2).expect("open");

        for i in 0..6 {
            log.write_record(format!("line {i} 123456\n").as_bytes())
                .expect("write");
        }

        // Each 15-byte line exceeds half of the 20-byte limit: one line per file.
        assert_eq!(read(&path), "line 5 123456\n");
        assert_eq!(read(&dir.path().join("caramel.log.1")), "line 4 123456\n");
        assert_eq!(read(&dir.path().join("caramel.log.2")), "line 3 123456\n");
        assert!(!dir.path().join("caramel.log.3").exists());
    }

    #[test]
    fn oversized_existing_file_is_rotated_on_open() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("caramel.log");
        std::fs::write(&path, "x".repeat(100)).expect("seed");

        let mut log = RotatingFile::open(&path, 50, 1).expect("open");
        log.write_record(b"fresh\n").expect("write");

        assert_eq!(read(&path), "fresh\n");
        assert_eq!(read(&dir.path().join("caramel.log.1")).len(), 100);
    }

    #[test]
    fn appends_to_small_existing_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("caramel.log");
        std::fs::write(&path, "old\n").expect("seed");

        let mut log = RotatingFile::open(&path, 1024, 2).expect("open");
        log.write_record(b"new\n").expect("write");

        assert_eq!(read(&path), "old\nnew\n");
    }

    fn failing_open(_: &Path) -> io::Result<File> {
        Err(io::Error::other("injected reopen failure"))
    }

    #[test]
    fn failed_reopen_after_rename_restores_the_live_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("caramel.log");
        std::fs::write(dir.path().join("caramel.log.1"), "older\n").expect("seed");
        let mut log = RotatingFile::open(&path, 10, 2).expect("open");
        log.reopen = failing_open;
        log.write_record(b"first 1234\n").expect("write");

        // Rotation: `.1` shifts to `.2`, the live file is renamed to `.1`, the reopen
        // fails, and the live file is renamed back.
        log.write_record(b"second 123\n").expect("write");
        log.write_record(b"third 1234\n").expect("write");

        let live = std::fs::read_to_string(&path).expect("live file exists");
        assert!(live.starts_with("first 1234\n"), "{live}");
        assert!(live.contains("injected reopen failure"), "{live}");
        assert!(live.ends_with("third 1234\n"), "{live}");
        assert!(!rotation_target_holds(&dir, "first"));
        assert!(!log.rotation_disabled);

        // Once reopening works again, rotation resumes normally.
        log.reopen = open_append;
        log.write_record(b"fourth 123\n").expect("write");
        assert_eq!(read(&path), "fourth 123\n");
        assert!(read(&dir.path().join("caramel.log.1")).ends_with("third 1234\n"));
    }

    fn rotation_target_holds(dir: &tempfile::TempDir, needle: &str) -> bool {
        ["caramel.log.1", "caramel.log.2"]
            .iter()
            .any(|name| read(&dir.path().join(name)).contains(needle))
    }

    #[test]
    fn failed_restore_stops_rotation_and_keeps_writing() {
        fn remove_dir_then_fail(path: &Path) -> io::Result<File> {
            // Make the restoring rename fail: its target directory disappears.
            let dir = path.parent().expect("parent");
            let moved = dir.with_extension("moved");
            std::fs::rename(dir, &moved)?;
            Err(io::Error::other("injected reopen failure"))
        }

        let root = tempfile::tempdir().expect("tempdir");
        let dir = root.path().join("logs");
        std::fs::create_dir(&dir).expect("mkdir");
        let path = dir.join("caramel.log");
        let mut log = RotatingFile::open(&path, 10, 2).expect("open");
        log.reopen = remove_dir_then_fail;
        log.write_record(b"first 1234\n").expect("write");
        log.write_record(b"second 123\n").expect("write");
        assert!(log.rotation_disabled);

        // No more rotation: later records keep going to the same handle (now `.1`).
        log.write_record(b"third 1234\n").expect("write");
        let handle_file = root.path().join("logs.moved").join("caramel.log.1");
        let content = read(&handle_file);
        assert!(content.starts_with("first 1234\n"), "{content}");
        assert!(
            content.contains("rotation stopped until restart"),
            "{content}"
        );
        assert!(content.ends_with("third 1234\n"), "{content}");
    }

    #[test]
    fn long_records_are_cut_on_a_char_boundary() {
        let short = b"short line\n";
        assert_eq!(bounded_record(short), short.to_vec());

        let long = "é".repeat(MAX_RECORD_BYTES);
        let cut = bounded_record(long.as_bytes());
        assert!(cut.len() <= MAX_RECORD_BYTES);
        let text = String::from_utf8(cut).expect("valid UTF-8");
        assert!(text.ends_with("… [cut]\n"));
    }

    #[test]
    fn queued_writer_writes_everything_before_guard_drop_returns() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("caramel.log");
        let (writer, guard) = spawn_log_file(&path, 1024 * 1024, 2).expect("spawn");
        for i in 0..1000 {
            let mut w = writer.make_writer();
            w.write_all(format!("line {i}\n").as_bytes())
                .expect("write");
        }
        drop(guard);
        let content = read(&path);
        assert_eq!(content.lines().count(), 1000);
        assert!(content.ends_with("line 999\n"));
    }

    #[test]
    fn read_tail_returns_the_last_lines_and_reaches_into_the_rotated_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("caramel.log");
        std::fs::write(dir.path().join("caramel.log.1"), "old 1\nold 2\nold 3\n").unwrap();
        std::fs::write(&path, "new 1\nnew 2\n").unwrap();

        assert_eq!(read_tail(&path, 1, 1024).unwrap(), ["new 2"]);
        assert_eq!(
            read_tail(&path, 4, 1024).unwrap(),
            ["old 2", "old 3", "new 1", "new 2"]
        );
        assert_eq!(read_tail(&path, 100, 1024).unwrap().len(), 5);
    }

    #[test]
    fn read_tail_respects_the_byte_cap_and_drops_the_cut_line() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("caramel.log");
        std::fs::write(&path, "aaaaaaaaaa\nbbbb\ncccc\n").unwrap();

        // 12 bytes from the end start inside "aaaaaaaaaa": that partial line is dropped.
        assert_eq!(read_tail(&path, 100, 12).unwrap(), ["bbbb", "cccc"]);
        // 10 bytes from the end start exactly on "bbbb": the whole line is kept.
        assert_eq!(read_tail(&path, 100, 10).unwrap(), ["bbbb", "cccc"]);
        // The live file was not read from its start: never jump to the rotated copy,
        // that would leave a hole in the middle.
        std::fs::write(dir.path().join("caramel.log.1"), "old\n").unwrap();
        assert_eq!(read_tail(&path, 100, 12).unwrap(), ["bbbb", "cccc"]);
        assert!(read_tail(&dir.path().join("missing.log"), 10, 1024).is_err());
        // Mid-rotation: the live file is gone for an instant, its content is in `.1`.
        std::fs::remove_file(&path).unwrap();
        assert_eq!(read_tail(&path, 100, 1024).unwrap(), ["old"]);
    }
}
