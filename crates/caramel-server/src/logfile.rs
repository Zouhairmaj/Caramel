//! Size-rotated log file for `tracing` output.
//!
//! `caramel.log` is rotated to `caramel.log.1` once it reaches the configured size; older
//! copies shift to `.2`, `.3`… and the oldest is deleted, so the total disk usage stays
//! bounded at about `max_bytes × (keep + 1)`.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use tracing_subscriber::fmt::MakeWriter;

/// Number of rotated copies kept next to the live file (`.1` … `.KEEP`).
pub const DEFAULT_KEEP: usize = 2;

struct Inner {
    path: PathBuf,
    file: File,
    size: u64,
    max_bytes: u64,
    keep: usize,
}

impl Inner {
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
        std::fs::rename(&self.path, self.rotated_path(1))?;
        self.file = open_append(&self.path)?;
        self.size = 0;
        Ok(())
    }

    fn write_line(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.size > 0 && self.size + buf.len() as u64 > self.max_bytes {
            // A failed rotation must never stop logging: keep appending to the live file.
            if let Err(err) = self.rotate() {
                let _ = writeln!(self.file, "caramel: log rotation failed: {err}");
            }
        }
        self.file.write_all(buf)?;
        self.size += buf.len() as u64;
        Ok(buf.len())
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

/// A log file that rotates itself by size. Cheap to clone; all clones share one file.
#[derive(Clone)]
pub struct RotatingFile {
    inner: Arc<Mutex<Inner>>,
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
        let mut inner = Inner {
            path,
            file,
            size,
            max_bytes: max_bytes.max(1),
            keep,
        };
        if inner.size >= inner.max_bytes {
            inner.rotate()?;
        }
        Ok(Self {
            inner: Arc::new(Mutex::new(inner)),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic while holding the lock leaves the file usable: recover the guard.
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Write for RotatingFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.lock().write_line(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.lock().file.flush()
    }
}

impl<'a> MakeWriter<'a> for RotatingFile {
    type Writer = RotatingFile;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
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
            log.write_all(format!("line {i} 123456\n").as_bytes())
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
        log.write_all(b"fresh\n").expect("write");

        assert_eq!(read(&path), "fresh\n");
        assert_eq!(read(&dir.path().join("caramel.log.1")).len(), 100);
    }

    #[test]
    fn appends_to_small_existing_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("caramel.log");
        std::fs::write(&path, "old\n").expect("seed");

        let mut log = RotatingFile::open(&path, 1024, 2).expect("open");
        log.write_all(b"new\n").expect("write");

        assert_eq!(read(&path), "old\nnew\n");
    }
}
