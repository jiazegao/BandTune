//! The music player as a Canopus module for the Xiaomi Smart Band 10 with firmware 3.1.33.
//! It can only be built for the band; everything that needs no band is in the other crates.
#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

mod module;
mod target;

pub use module::*;

#[panic_handler]
fn canopus_panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}
