//! The Xiaomi Smart Band 10 with firmware 3.1.33, in all its editions for China.

use super::*;

pub(crate) use crate::lvgl9 as lvgl;

mod addresses;
mod touch;

pub use addresses::*;
pub use touch::*;

/// How its Bluetooth service looks, see `service`.
pub(crate) mod service {
    /// In the client's record: the semaphore, the number of its open file, the packet under way.
    pub const CLIENT_ANSWERED: usize = 0x20;
    pub const CLIENT_FILE: usize = 0x2c;
    pub const CLIENT_PACKET: usize = 0x44;
    /// The length of a request, and where the question and a simple answer are in it.
    pub const WORDS: usize = 612 / 4;
    pub const QUESTION: usize = 44;
    pub const ANSWER: usize = 4;
    /// Paired devices: the kind of link that is asked about, and how many there are. The list
    /// follows.
    pub const BONDED_LINK: usize = QUESTION;
    pub const BONDED_COUNT: usize = QUESTION + 4;
    /// The name of a device: the address that is asked about, and the answer.
    pub const NAME_ADDRESS: usize = QUESTION;
    pub const NAME: usize = QUESTION + 6;
    /// The numbers of the requests that other bands have other numbers for.
    pub const GET_NAME: u32 = 76;
    pub const GET_CLASS: u32 = 77;
    pub const BOND_STATE: u32 = 87;
    pub const PAIR: u32 = 89;
    pub const UNPAIR: u32 = 90;
    pub const ANSWER_PAIRING: u32 = 92;
    pub const CONFIRM_PAIRING: u32 = 93;
}

/// Where a task's record has its priority and its name, and where that of its group has the open
/// files.
pub(crate) const TASK_PRIORITY: usize = 0x10;
pub(crate) const TASK_NAME: usize = 0x98;
pub(crate) const GROUP_FILES: usize = 0x58;
/// The record of a job for a system worker, in words.
pub(crate) const JOB_WORDS: usize = 8;
/// The stock table of callbacks ends after the link-mode slot.
pub(crate) const STOCK_CALLBACK_WORDS: usize = 15;

/// The number of the event that a widget is deleted.
pub const DELETED: u32 = 35;
/// The title in the Supervisor's record of a page. It makes a new drawing for each page, and keeps
/// it until the page closes.
pub(crate) const TITLE_WORD: usize = 2;
pub const TITLE_EVERY_TIME: bool = false;

/// What a search has found. The name comes before the class and the signal strength, unlike on the
/// newer bands.
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct DiscoveryResult {
    pub address: [u8; 6],
    pub name: [u8; 66],
    pub class_of_device: u32,
    pub rssi: i8,
    _flags: [u8; 3],
}
const _: () = {
    assert!(core::mem::offset_of!(DiscoveryResult, name) == 6);
    assert!(core::mem::offset_of!(DiscoveryResult, class_of_device) == 72);
    assert!(core::mem::offset_of!(DiscoveryResult, rssi) == 76);
    assert!(core::mem::size_of::<DiscoveryResult>() == 80);
};

/// Offset of the pointer to the receive cell inside the host state.
const GAP_STATE_RECEIVE_CELL: usize = 0x28;

/// The word that holds the receive handler, once Bluetooth has set it up.
pub(crate) unsafe fn gap_receive_cell() -> Option<*mut u32> {
    unsafe {
        let owner = core::ptr::read_volatile(RADIO_LINKS as *const *const usize);
        if owner.is_null() {
            return None;
        }
        let state = core::ptr::read_volatile(owner);
        if state == 0 {
            return None;
        }
        let cell = core::ptr::read_volatile((state + GAP_STATE_RECEIVE_CELL) as *const *mut u32);
        (!cell.is_null()).then_some(cell)
    }
}

/// The heap for pictures: where the record that [`STORE`] leads to has it.
pub(crate) const STORE_HEAP: usize = 8;
