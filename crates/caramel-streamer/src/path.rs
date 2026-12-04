//! Path containment and traversal protection for media libraries.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use caramel_core::{CaramelError, CaramelResult};

/// Canonicalizes `library_root` and `candidate`, verifying that the resolved
/// `candidate` lies strictly inside `library_root` and points to a regular file.
///
/// This blocks directory traversal (`..`), symlink escapes pointing outside the
/// library root, and non-regular filesystem entries (directories, FIFOs, sockets,
/// device nodes).
pub fn resolve_safe_media_path(library_root: &Path, candidate: &Path) -> CaramelResult<PathBuf> {
    let canonical_root = canonicalize_or_error(library_root, "library root")?;
    if !canonical_root.is_dir() {
        return Err(CaramelError::Validation(format!(
            "library root is not a directory: {}",
            library_root.display()
        )));
    }

    let raw_target = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        canonical_root.join(candidate)
    };

    let canonical_candidate = canonicalize_or_error(&raw_target, "media path")?;

    if !canonical_candidate.starts_with(&canonical_root) || canonical_candidate == canonical_root {
        return Err(CaramelError::Validation(format!(
            "path escapes library root: {}",
            candidate.display()
        )));
    }

    let metadata = std::fs::metadata(&canonical_candidate)?;
    if !metadata.is_file() {
        return Err(CaramelError::Validation(format!(
            "media path is not a regular file: {}",
            candidate.display()
        )));
    }

    Ok(canonical_candidate)
}

fn canonicalize_or_error(path: &Path, label: &str) -> CaramelResult<PathBuf> {
    std::fs::canonicalize(path).map_err(|err| match err.kind() {
        ErrorKind::NotFound => CaramelError::NotFound(format!("{label}: {}", path.display())),
        _ => CaramelError::Io(err),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn allows_regular_file_inside_library() {
        let root = tempdir().unwrap();
        let nested = root.path().join("movies/inception");
        fs::create_dir_all(&nested).unwrap();
        let file = nested.join("movie.mkv");
        fs::write(&file, b"matroska").unwrap();

        let resolved =
            resolve_safe_media_path(root.path(), Path::new("movies/inception/movie.mkv")).unwrap();
        assert_eq!(resolved, fs::canonicalize(&file).unwrap());
    }

    #[test]
    fn rejects_directory_as_candidate() {
        let root = tempdir().unwrap();
        let dir = root.path().join("subdir");
        fs::create_dir(&dir).unwrap();

        let err = resolve_safe_media_path(root.path(), &dir).unwrap_err();
        assert!(matches!(err, CaramelError::Validation(_)));
    }

    #[test]
    fn rejects_library_root_itself() {
        let root = tempdir().unwrap();
        let err = resolve_safe_media_path(root.path(), Path::new(".")).unwrap_err();
        assert!(matches!(err, CaramelError::Validation(_)));
    }
}
