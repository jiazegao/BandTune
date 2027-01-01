//! The functions of a band's firmware that the player needs: Bluetooth, files, clock, tasks and
//! the touch chip, and in [`screen`] the ones it draws with.
//!
//! Every firmware has its own addresses; a feature with Canopus's name for it chooses them. Ask
//! [`is_this_firmware`] first: on any other firmware they hold something else. Callbacks that are
//! published here stay until the band restarts.
//!
//! What is the same on all bands is in this folder. Each kind of band has a folder of its own with
//! the rest: how its records look, and one table of addresses for each firmware. Comments that name
//! an address mean the Band 10's 3.1.33, which was read first; the same function was then found in
//! the other firmwares by comparing them.
//!
//! The form follows `canopus-target-private` of Canopus (AGPL-3.0), and so does part of what is
//! known about the newer bands.
#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
#![allow(non_camel_case_types)]
#![allow(clippy::missing_safety_doc)]

use core::ffi::c_void;

/// Calls the function at one of the addresses.
macro_rules! call {
    ($symbol:ident, $ty:ty $(, $arg:expr)*) => {{
        #[allow(unused_unsafe)] // Some callers are already inside an unsafe block.
        // SAFETY: the address holds a function of this type, see the tables.
        unsafe {
            let function: $ty = core::mem::transmute(crate::fw::$symbol);
            function($($arg),*)
        }
    }};
}

#[cfg(feature = "target-xiaomi-band-10-3-1-33")]
mod band10;
#[cfg(feature = "target-xiaomi-band-10-3-1-33")]
use band10 as fw;

#[cfg(not(feature = "target-xiaomi-band-10-3-1-33"))]
mod newer;
#[cfg(not(feature = "target-xiaomi-band-10-3-1-33"))]
use newer as fw;

mod files;
mod records;
pub mod screen;
mod service;
mod shared;
mod timers;

pub use files::*;
pub use fw::*;
pub use records::*;
pub use service::*;
pub use shared::*;
pub use timers::*;

const ERR_UNSUPPORTED: i32 = -38;

/// The address to call a function at: the lowest bit tells the processor that it is Thumb code.
const fn code(entry: usize) -> usize {
    entry | 1
}

/// The three kinds of widgets that the player draws with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Label,
    Image,
}

/// Whether the band runs exactly this firmware. Nothing else here may be used before.
pub fn is_this_firmware() -> bool {
    let same = |(address, text): (usize, &[u8])| {
        // SAFETY: both places are in the flash of every band of this model.
        let byte = |at: usize| unsafe { ((address + at) as *const u8).read_volatile() };
        text.iter()
            .enumerate()
            .all(|(at, letter)| byte(at) == *letter)
            && matches!(byte(text.len()), 0 | b'\n' | b'\r')
    };
    same(fw::VERSION) && same(fw::BUILD)
}
