//! The music player as a Canopus module. It can only be built for a band; everything that needs
//! no band is in the other crates.
#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

mod module;
mod target;

/// The functions of the band's firmware. Each firmware has a crate of its own, all with the same
/// names in it; the Canopus tool chooses one with the feature for the target.
#[cfg(feature = "target-xiaomi-band-10-3-1-33")]
use band10_firmware as band;

pub use module::*;

#[panic_handler]
fn canopus_panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}
