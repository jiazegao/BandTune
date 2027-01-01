//! The Xiaomi Smart Band 9 Pro with firmware 3.1.190, the edition for China.

use super::*;

mod addresses;
pub(crate) mod lvgl8;
mod service;

pub use crate::no_touch_guard::*;
pub use addresses::*;
pub(crate) use lvgl8 as lvgl;
pub use service::*;

/// Where a task's record has its priority.
pub(crate) const TASK_PRIORITY: usize = 0x10;
/// The record of a job for a system worker, in words.
pub(crate) const JOB_WORDS: usize = 8;

/// Where the record that leads to the heap for pictures has it. No pictures are made here: with 32
/// bits a pixel they would take twice as much memory as on the other bands.
pub(crate) const STORE: usize = 0;
pub(crate) const STORE_HEAP: usize = 0;

/// The number of the event that a widget is deleted.
pub const DELETED: u32 = 35;
/// The title in the Supervisor's record of a page. It makes a new drawing for each page, and keeps
/// it until the page closes.
pub(crate) const TITLE_WORD: usize = 2;
pub const TITLE_EVERY_TIME: bool = false;

/// A device, found by a search or paired with the band.
#[repr(C)]
#[derive(Copy, Clone)]
pub struct DiscoveryResult {
    pub address: [u8; 6],
    _kind: [u8; 2],
    pub name: [u8; 64],
    pub rssi: i32,
    pub class_of_device: u32,
    _services: [u8; 160],
}
const _: () = {
    assert!(core::mem::offset_of!(DiscoveryResult, name) == 8);
    assert!(core::mem::offset_of!(DiscoveryResult, rssi) == 72);
    assert!(core::mem::offset_of!(DiscoveryResult, class_of_device) == 76);
    assert!(core::mem::size_of::<DiscoveryResult>() == 240);
};

/// Offset of the pointer to the receive cell inside the host state.
const GAP_STATE_RECEIVE_CELL: usize = 0x28;

/// The word that holds the receive handler, once Bluetooth has set it up.
pub(crate) unsafe fn gap_receive_cell() -> Option<*mut u32> {
    let cell = memory_word(memory_word(memory_word(RADIO_LINKS)?)? + GAP_STATE_RECEIVE_CELL)?;
    (cell != 0).then_some(cell as *mut u32)
}
