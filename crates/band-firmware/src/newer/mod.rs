//! The Xiaomi Smart Band 11 and the Band 10 Pro: their firmwares are one generation newer than
//! the Band 10's, and alike in everything that the player needs.

use super::*;

#[cfg(feature = "target-xiaomi-band-10-pro-3-101-043")]
#[path = "band10_pro_3_101_043.rs"]
mod addresses;
#[cfg(feature = "target-xiaomi-band-11-4-100-179")]
#[path = "band11_4_100_179.rs"]
mod addresses;
#[cfg(feature = "target-xiaomi-band-11-4-100-211")]
#[path = "band11_4_100_211.rs"]
mod addresses;

pub use addresses::*;

/// How their Bluetooth service looks. The Band 10 has the same with other numbers, and explanations.
pub(crate) mod service {
    pub const CLIENT_ANSWERED: usize = 0x24;
    pub const CLIENT_FILE: usize = 0x30;
    pub const CLIENT_PACKET: usize = 0x48;
    pub const WORDS: usize = 708 / 4;
    pub const QUESTION: usize = 60;
    pub const ANSWER: usize = 12;
    pub const BONDED_LINK: usize = 256;
    pub const BONDED_COUNT: usize = QUESTION;
    pub const NAME_ADDRESS: usize = 128;
    pub const NAME: usize = QUESTION;
    pub const GET_NAME: u32 = 82;
    pub const GET_CLASS: u32 = 83;
    pub const BOND_STATE: u32 = 92;
    pub const PAIR: u32 = 94;
    pub const UNPAIR: u32 = 95;
    pub const ANSWER_PAIRING: u32 = 97;
    pub const CONFIRM_PAIRING: u32 = 98;
}

/// Where a task's record has its priority.
pub(crate) const TASK_PRIORITY: usize = 0x30;
/// The record of a job for a system worker, in words.
pub(crate) const JOB_WORDS: usize = 10;
pub(crate) const STOCK_CALLBACK_WORDS: usize = CALLBACK_WORDS;
/// The heap for pictures: where the record that [`STORE`] leads to has it.
pub(crate) const STORE_HEAP: usize = 0x20;

/// The number of the event that a widget is deleted.
pub const DELETED: u32 = 36;
/// The title in the Supervisor's record of a page, a `canopus_ui_host_view`. The Supervisor makes
/// a new drawing each time that a page comes to the screen.
pub(crate) const TITLE_WORD: usize = 6;
pub const TITLE_EVERY_TIME: bool = true;

/// What a search has found.
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct DiscoveryResult {
    pub address: [u8; 6],
    pub rssi: i8,
    _gap: u8,
    pub class_of_device: u32,
    pub name: [u8; 64],
    _flags: [u8; 4],
}
const _: () = {
    assert!(core::mem::offset_of!(DiscoveryResult, rssi) == 6);
    assert!(core::mem::offset_of!(DiscoveryResult, class_of_device) == 8);
    assert!(core::mem::offset_of!(DiscoveryResult, name) == 12);
    assert!(core::mem::size_of::<DiscoveryResult>() == 80);
};

/// The word that holds the receive handler. On these bands it has a fixed place.
pub(crate) unsafe fn gap_receive_cell() -> Option<*mut u32> {
    let cell = GAP_HOST_RECEIVE_SLOT as *mut u32;
    (unsafe { cell.read_volatile() } != 0).then_some(cell)
}

// ---- the touch chip ----
//
// The Band 10 waits up to a second for its touch chip. Whether these bands do is not known, so
// everything is left alone here.

/// See the Band 10: there something ends long waits for the touch chip.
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
