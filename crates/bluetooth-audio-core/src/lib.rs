//! Portable, allocator-free Bluetooth headphone manager.
#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

pub mod address;
pub mod audio_input;
pub mod avdtp;
pub mod avrcp;
pub mod compatibility;
pub mod controller;
pub mod discovery;
pub mod media;
pub mod model;
pub mod mp3;
pub mod peer;
mod sbc;
/// Highest bitpool of the codec profile this module encodes.
pub use sbc::MAX_BITPOOL as MAX_SBC_BITPOOL;

pub use address::{Address, AddressText};
pub use controller::{BondPreparation, Controller, Platform};
pub use discovery::{DISCOVERY_CAPACITY, DeviceName, DiscoveredDevice, DiscoveryTable, device_key};
pub use model::*;
