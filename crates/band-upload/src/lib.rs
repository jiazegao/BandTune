//! Songs for the band's music player, sent straight from the AstroBox plugin.
//!
//! - [`wire`]: the messages, used by the plugin and by the player;
//! - [`receiver`]: the player's side. It knows the rules and leaves everything
//!   that touches the band to a [`receiver::Band`].
//!
//! No heap, no standard library, no firmware: everything here runs on a PC too.
#![no_std]
#![forbid(unsafe_code)]

pub mod receiver;
pub mod wire;
