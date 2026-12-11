//! Property tests of the HTTP `Range` parser (proptest): whatever a client sends, it never
//! panics and never returns a range outside the file.

use caramel_streamer::{RangeError, parse_byte_range};
use proptest::prelude::*;

proptest! {
    /// Any header text (random, or close to `bytes=…`), any file size: no panic, and an `Ok`
    /// range is inside the file.
    #[test]
    fn any_header_gives_a_range_inside_the_file(
        header in prop_oneof![".{0,40}", "[bB]ytes ?= ?[0-9 ,-]{0,30}"],
        size in any::<u64>(),
    ) {
        if let Ok(range) = parse_byte_range(&header, size) {
            prop_assert!(range.start <= range.end);
            prop_assert!(range.end < size);
        }
    }

    /// Headers that look real (`bytes=…-…` with numbers), including huge values.
    #[test]
    fn numeric_headers_stay_inside_the_file(
        start in proptest::option::of(any::<u64>()),
        end in proptest::option::of(any::<u64>()),
        size in any::<u64>(),
    ) {
        let header = format!(
            "bytes={}-{}",
            start.map(|n| n.to_string()).unwrap_or_default(),
            end.map(|n| n.to_string()).unwrap_or_default(),
        );
        if let Ok(range) = parse_byte_range(&header, size) {
            prop_assert!(range.start <= range.end);
            prop_assert!(range.end < size);
            prop_assert!(range.len() <= size);
        }
    }

    /// `bytes=start-end` inside the file: exactly that range, with `end` clamped to the
    /// last byte.
    #[test]
    fn explicit_range_is_kept_and_clamped(size in 1u64..u64::MAX, a in any::<u64>(), b in any::<u64>()) {
        let start = a % size;
        let end = start.saturating_add(b % (size - start + 1));
        let range = parse_byte_range(&format!("bytes={start}-{end}"), size).expect("valid range");
        prop_assert_eq!(range.start, start);
        prop_assert_eq!(range.end, end.min(size - 1));
    }

    /// `bytes=-n`: the last `n` bytes, or the whole file when `n` is larger.
    #[test]
    fn suffix_range_is_the_end_of_the_file(size in 1u64..u64::MAX, suffix in 1u64..u64::MAX) {
        let range = parse_byte_range(&format!("bytes=-{suffix}"), size).expect("valid suffix");
        prop_assert_eq!(range.end, size - 1);
        prop_assert_eq!(range.len(), suffix.min(size));
    }

    /// A start at or past the end of the file is never served.
    #[test]
    fn start_past_the_end_is_unsatisfiable(size in any::<u64>(), extra in any::<u64>()) {
        let start = size.saturating_add(extra);
        prop_assert_eq!(
            parse_byte_range(&format!("bytes={start}-"), size),
            Err(RangeError::Unsatisfiable)
        );
    }
}
