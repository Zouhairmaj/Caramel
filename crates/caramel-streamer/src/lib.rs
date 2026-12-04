//! 3-tier streaming engine: Direct Play, pure-Rust MKV→HLS remux + DV P7→8.1, and GPU fallback.

/// Playback strategy selected for a given client + media pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackMode {
    DirectPlay,
    DirectStreamRemux,
    HardwareTranscode,
}
