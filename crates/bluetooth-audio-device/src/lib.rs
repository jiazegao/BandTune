//! The music player as a Canopus module. It can only be built for a band; everything that needs
//! no band is in the other crates.
#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

mod module;
mod target;

/// The functions of the band's firmware. The Canopus tool chooses which one with the feature for
/// the target.
use band_firmware as band;

pub use module::*;

#[panic_handler]
fn canopus_panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}
