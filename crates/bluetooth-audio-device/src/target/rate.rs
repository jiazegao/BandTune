//! The quality of the stream. The headphones are asked for the largest usual bitpool, so the
//! listener can choose a smaller one for each playback without a new connection: a source may
//! send any bitpool in the range that was agreed.

use canopus_bluetooth_audio_core::{MAX_SBC_BITPOOL as MAX_BITPOOL, avdtp::SbcPolicy};
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// Steady, good, best. Best is the most that headphones usually take at 44.1 kHz.
pub const LEVELS: [u8; 3] = [31, 39, MAX_BITPOOL];

/// AirPods Pro 2 sound clean with 39 and with 53, and harsh with 31.
static LEVEL: AtomicU8 = AtomicU8::new(MAX_BITPOOL);
static JOINT: AtomicBool = AtomicBool::new(false);
/// How much more music than usual the headphones get in advance, in milliseconds. A stall of
/// the band or of the radio that is shorter cannot be heard. It is off by default: AirPods
/// Pro 2 fall silent within a second when they get half a second of it, and their noise
/// cancelling breaks down as well. Other headphones may take it.
pub const RESERVES: [u32; 3] = [0, 500, 1_000];
static RESERVE: AtomicU8 = AtomicU8::new(0);
/// Where it is in the byte of the settings file. Bits 1 to 3 had another meaning before
/// version 1.0 and are ignored.
const RESERVE_AT: u32 = 4;
/// The radio could not carry more than this since the headphones connected.
static CEILING: AtomicU8 = AtomicU8::new(MAX_BITPOOL);

pub fn policy() -> SbcPolicy {
    SbcPolicy {
        maximum_bitpool: MAX_BITPOOL,
        prefer_joint: JOINT.load(Ordering::Acquire),
    }
}

pub fn playback_bitpool(minimum: u8, maximum: u8) -> u8 {
    in_use().max(minimum).min(maximum)
}

/// The chosen quality, or less while the radio is weak.
pub fn in_use() -> u8 {
    level().min(CEILING.load(Ordering::Acquire))
}

/// One step down from what is in use, unless that is the lowest.
pub fn lower() {
    let now = in_use();
    if let Some(less) = LEVELS.iter().rev().find(|one| **one < now) {
        CEILING.store(*less, Ordering::Release);
    }
}

/// New headphones, new luck.
pub fn forget_ceiling() {
    CEILING.store(MAX_BITPOOL, Ordering::Release);
}

pub fn level() -> u8 {
    LEVEL.load(Ordering::Acquire)
}

/// 31, 39, 53, and round again.
pub fn next_level() {
    let at = LEVELS.iter().position(|one| *one == level()).unwrap_or(0);
    set_level(LEVELS[(at + 1) % LEVELS.len()]);
}

/// The next packet has it already. Nothing else than the [`LEVELS`].
pub fn set_level(level: u8) {
    if LEVELS.contains(&level) {
        LEVEL.store(level, Ordering::Release);
        forget_ceiling();
    }
}

pub fn reserve_ms() -> u32 {
    RESERVES[usize::from(RESERVE.load(Ordering::Acquire)) % RESERVES.len()]
}

/// The next one, and round again.
pub fn next_reserve() {
    let next = (RESERVE.load(Ordering::Acquire) + 1) % RESERVES.len() as u8;
    RESERVE.store(next, Ordering::Release);
}

/// Nothing else than the [`RESERVES`].
pub fn set_reserve(ms: u32) {
    if let Some(at) = RESERVES.iter().position(|one| *one == ms) {
        RESERVE.store(at as u8, Ordering::Release);
    }
}

/// Joint stereo and the reserve, in one byte of the settings file.
pub fn save() -> u8 {
    u8::from(joint()) | RESERVE.load(Ordering::Acquire) << RESERVE_AT
}

/// Takes back saved settings; an unknown level is ignored.
pub fn restore(level: u8, others: u8) {
    if LEVELS.contains(&level) {
        LEVEL.store(level, Ordering::Release);
    }
    JOINT.store(others & 1 != 0, Ordering::Release);
    let reserve = others >> RESERVE_AT;
    if usize::from(reserve) < RESERVES.len() {
        RESERVE.store(reserve, Ordering::Release);
    }
}

pub fn joint() -> bool {
    JOINT.load(Ordering::Acquire)
}

/// Takes effect when the next connection is configured.
pub fn set_joint(on: bool) {
    JOINT.store(on, Ordering::Release);
}
