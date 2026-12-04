//! RFC 9110 single byte-range parser for HTTP `Range` requests.

/// A validated, inclusive byte range `[start, end]` within a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteRange {
    /// Inclusive starting byte offset.
    pub start: u64,
    /// Inclusive ending byte offset (`end >= start`).
    pub end: u64,
}

impl ByteRange {
    /// Number of bytes covered by this inclusive range.
    pub fn len(self) -> u64 {
        self.end - self.start + 1
    }

    /// Always `false` for a valid inclusive byte range.
    pub fn is_empty(self) -> bool {
        false
    }

    /// Formats the `Content-Range` response header value (`bytes start-end/total`).
    pub fn content_range_header(self, total_size: u64) -> String {
        format!("bytes {}-{}/{total_size}", self.start, self.end)
    }
}

/// Failure modes when parsing an HTTP `Range` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeError {
    /// Header syntax is invalid, unsupported unit, or multi-range.
    InvalidSyntax,
    /// Parsed byte range cannot be satisfied for the file size.
    Unsatisfiable,
}

/// Parses an RFC 9110 single-range `Range` header value against `file_size`.
///
/// Supported forms:
/// - `bytes=start-end` (end is clamped to `file_size - 1`)
/// - `bytes=start-` (from `start` to `file_size - 1`)
/// - `bytes=-suffix` (last `suffix` bytes, clamped to `file_size`)
pub fn parse_byte_range(header_value: &str, file_size: u64) -> Result<ByteRange, RangeError> {
    let trimmed = header_value.trim();
    let Some((unit, spec)) = trimmed.split_once('=') else {
        return Err(RangeError::InvalidSyntax);
    };

    if !unit.trim().eq_ignore_ascii_case("bytes") {
        return Err(RangeError::InvalidSyntax);
    }

    let spec = spec.trim();
    if spec.is_empty() || spec.contains(',') {
        return Err(RangeError::InvalidSyntax);
    }

    let Some((start_str, end_str)) = spec.split_once('-') else {
        return Err(RangeError::InvalidSyntax);
    };

    let start_str = start_str.trim();
    let end_str = end_str.trim();

    match (start_str.is_empty(), end_str.is_empty()) {
        // `bytes=-`
        (true, true) => Err(RangeError::InvalidSyntax),
        // Suffix range: `bytes=-suffix`
        (true, false) => {
            let suffix: u64 = end_str.parse().map_err(|_| RangeError::InvalidSyntax)?;
            if suffix == 0 || file_size == 0 {
                return Err(RangeError::Unsatisfiable);
            }
            let len = suffix.min(file_size);
            Ok(ByteRange {
                start: file_size - len,
                end: file_size - 1,
            })
        }
        // Open-ended range: `bytes=start-`
        (false, true) => {
            let start: u64 = start_str.parse().map_err(|_| RangeError::InvalidSyntax)?;
            if file_size == 0 || start >= file_size {
                return Err(RangeError::Unsatisfiable);
            }
            Ok(ByteRange {
                start,
                end: file_size - 1,
            })
        }
        // Explicit range: `bytes=start-end`
        (false, false) => {
            let start: u64 = start_str.parse().map_err(|_| RangeError::InvalidSyntax)?;
            let end: u64 = end_str.parse().map_err(|_| RangeError::InvalidSyntax)?;
            if start > end || file_size == 0 || start >= file_size {
                return Err(RangeError::Unsatisfiable);
            }
            let clamped_end = end.min(file_size - 1);
            Ok(ByteRange {
                start,
                end: clamped_end,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_ranges() {
        assert_eq!(
            parse_byte_range("bytes=0-15", 1000),
            Ok(ByteRange { start: 0, end: 15 })
        );
        assert_eq!(
            parse_byte_range("bytes=100-199", 1000),
            Ok(ByteRange {
                start: 100,
                end: 199
            })
        );
        assert_eq!(
            parse_byte_range("bytes=500-", 1000),
            Ok(ByteRange {
                start: 500,
                end: 999
            })
        );
        assert_eq!(
            parse_byte_range("bytes=-32", 1000),
            Ok(ByteRange {
                start: 968,
                end: 999
            })
        );
    }

    #[test]
    fn clamps_end_and_suffix_to_file_size() {
        assert_eq!(
            parse_byte_range("bytes=900-999999", 1000),
            Ok(ByteRange {
                start: 900,
                end: 999
            })
        );
        assert_eq!(
            parse_byte_range("bytes=-5000", 100),
            Ok(ByteRange { start: 0, end: 99 })
        );
    }

    #[test]
    fn rejects_unsatisfiable_and_empty_file_ranges() {
        assert_eq!(
            parse_byte_range("bytes=1000-", 1000),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_byte_range("bytes=50-10", 1000),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_byte_range("bytes=-0", 1000),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_byte_range("bytes=0-0", 0),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_byte_range("bytes=-10", 0),
            Err(RangeError::Unsatisfiable)
        );
    }

    #[test]
    fn rejects_invalid_syntax_and_multi_range() {
        assert_eq!(
            parse_byte_range("items=0-10", 100),
            Err(RangeError::InvalidSyntax)
        );
        assert_eq!(
            parse_byte_range("bytes=0-10, 20-30", 100),
            Err(RangeError::InvalidSyntax)
        );
        assert_eq!(
            parse_byte_range("bytes=-", 100),
            Err(RangeError::InvalidSyntax)
        );
        assert_eq!(
            parse_byte_range("bytes=abc-def", 100),
            Err(RangeError::InvalidSyntax)
        );
    }
}
