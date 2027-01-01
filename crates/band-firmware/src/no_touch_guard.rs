//! The Band 10 waits up to a second for its touch chip. Whether the other bands do is not known, so
//! there everything is left alone. See `band10/touch.rs`.

/// What the Band 10 tells about the waits for its touch chip: nothing here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TouchReport {
    pub guarded: bool,
    pub held: u32,
    pub ended: u32,
    pub who: u8,
    pub longest_ms: u32,
}
pub fn touch_report() -> TouchReport {
    TouchReport::default()
}
pub fn touch_report_anew() {}
/// # Safety
/// None is needed here.
pub unsafe fn touch_guard() -> bool {
    false
}
