//! Shared domain types, configuration, and error definitions for Caramel Media Server.

/// High-level media type recognized by Caramel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Movie,
    Episode,
}

/// Video dynamic range / HDR format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DynamicRange {
    Sdr,
    Hdr10,
    Hdr10Plus,
    Hlg,
    DolbyVision { profile: u8 },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dynamic_range_eq() {
        assert_eq!(
            DynamicRange::DolbyVision { profile: 7 },
            DynamicRange::DolbyVision { profile: 7 }
        );
    }
}
