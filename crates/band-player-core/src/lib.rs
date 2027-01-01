//! The parts of the band's music player that need no firmware: the song
//! library's file format, the playlist and the queue, the player's rules, the
//! music that is kept in memory, and what each page shows.
#![no_std]
#![forbid(unsafe_code)]

pub mod icons;
pub mod library;
pub mod lists;
pub mod player;
pub mod reserve;
pub mod scene;
pub mod screens;
