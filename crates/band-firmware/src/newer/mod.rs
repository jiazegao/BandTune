//! The Xiaomi Smart Band 11 and the Band 10 Pro: their firmwares are one generation newer than
//! the Band 10's. This file and [`screen`] have what both share.
//!
//! **The player has never run on such a band.**

use core::sync::atomic::{AtomicU32, Ordering};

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
#[cfg(feature = "target-xiaomi-band-10-pro-3-101-043")]
#[path = "band10_pro.rs"]
mod own;
#[cfg(not(feature = "target-xiaomi-band-10-pro-3-101-043"))]
#[path = "band11.rs"]
mod own;
pub mod screen;

pub use addresses::*;
pub use own::*;

/// What a search has found. The name follows right after it.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub struct DiscoveryResult {
    pub address: [u8; 6],
    pub rssi: i8,
    pub reserved: u8,
    pub class_of_device: u32,
}
const _: () = {
    assert!(core::mem::offset_of!(DiscoveryResult, rssi) == 6);
    assert!(core::mem::offset_of!(DiscoveryResult, class_of_device) == 8);
    assert!(core::mem::size_of::<DiscoveryResult>() == 12);
};

/// The advertised name. `capacity` is the size of the whole record as the caller knows it.
pub unsafe fn discovery_name<'a>(result: *const DiscoveryResult, capacity: usize) -> &'a [u8] {
    let header = core::mem::size_of::<DiscoveryResult>();
    if result.is_null() || capacity <= header {
        return &[];
    }
    let name = unsafe { result.cast::<u8>().add(header) };
    let mut length = 0;
    while length < capacity - header && unsafe { *name.add(length) } != 0 {
        length += 1;
    }
    unsafe { core::slice::from_raw_parts(name, length) }
}

// The numbers of the requests for the devices that the band is paired with, their names and their
// kinds are not known for these bands. The player then offers only those it has paired itself.
pub unsafe fn bt_bonded_devices(_out: &mut [[u8; 6]]) -> Option<usize> {
    None
}
pub unsafe fn bt_device_class(_address: &[u8; 6]) -> u32 {
    0
}
pub unsafe fn bt_device_name(_address: &[u8; 6], _out: &mut [u8]) -> usize {
    0
}
/// The address of the phone that the band belongs to. Where it is, is not known for these bands.
pub unsafe fn bt_bound_phone() -> [u8; 6] {
    [0; 6]
}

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

/// Widget classes as [`screen::make`] has seen them, 0 until then.
static CLASSES: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];

fn class_of_kind(kind: Kind) -> usize {
    CLASSES[kind as usize].load(Ordering::Relaxed) as usize
}
