//! The one profile of the SBC codec that is used: 44.1 kHz, two channels, 16 blocks,
//! 8 subbands, Loudness. Only the bitpool, which sets the quality, can differ.

pub const MIN_BITPOOL: u8 = 27;
/// The codec's own limit for this profile.
pub const MAX_BITPOOL: u8 = 53;
/// A cap that suits headphones which starve at the codec's limit.
pub const PREFERRED_MAX_BITPOOL: u8 = 39;

/// Bytes of one frame. Joint stereo takes one more.
pub const fn frame_length(bitpool: u8, joint: bool) -> Option<usize> {
    if bitpool < MIN_BITPOOL || bitpool > MAX_BITPOOL {
        return None;
    }
    let length = 12 + 2 * bitpool as usize;
    Some(if joint { length + 1 } else { length })
}
