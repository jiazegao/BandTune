//! What the AstroBox plugin and the music player on the band have to do with each other.
//!
//! - [`wire`]: the messages, used by the plugin and by the player;
//! - [`receiver`]: takes songs in on the player's side. It knows the rules and leaves
//!   everything that touches the band to a [`receiver::Band`];
//! - [`remote`]: settings, playlists and headphones on the player's side.
//!
//! No heap, no standard library, no firmware: everything here runs on a PC too.
#![no_std]
#![forbid(unsafe_code)]

pub mod receiver;
pub mod remote;
pub mod wire;
