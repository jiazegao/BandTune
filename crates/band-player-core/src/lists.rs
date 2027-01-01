//! Which songs belong together: all songs on the band, or one of the
//! playlists. And the queue: the songs that play one after another.
//!
//! A playlist remembers songs by what they are, not by where they lie. A song
//! keeps its place in it when its pack is built anew, and one whose pack is
//! missing comes back together with the pack.

use crate::library::RECORD;
use crate::player::MAX_SONGS;

/// "Liked songs" and three more with fixed names: the band has no keyboard.
pub const PLAYLISTS: usize = 4;
/// So many songs fit into one playlist.
pub const LISTED: usize = 256;
/// All songs of the band, and the playlists.
pub const SOURCES: usize = 1 + PLAYLISTS;

/// Where a list of songs comes from.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// All songs on the band.
    #[default]
    Local,
    /// A playlist; 0 is "Liked songs".
    Playlist(u8),
}

impl Source {
    /// From 0 to [`SOURCES`] - 1.
    pub fn number(self) -> u8 {
        match self {
            Self::Local => 0,
            Self::Playlist(list) => list.min(PLAYLISTS as u8 - 1) + 1,
        }
    }

    pub fn from_number(number: u8) -> Option<Self> {
        match number {
            0 => Some(Self::Local),
            1.. if usize::from(number) < SOURCES => Some(Self::Playlist(number - 1)),
            _ => None,
        }
    }
}

/// What makes a song this song: its size, its length, title and artist.
/// Never 0.
pub fn key(record: &[u8; RECORD]) -> u64 {
    // FNV-1a over the first two numbers and the two texts.
    let parts = record[..8].iter().chain(&record[32..224]);
    let hash = parts.fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3)
    });
    hash.max(1)
}

/// The keys of a playlist's songs, in the order they were added.
struct Playlist {
    keys: [u64; LISTED],
    count: u16,
}

pub struct Playlists {
    lists: [Playlist; PLAYLISTS],
}

impl Default for Playlists {
    fn default() -> Self {
        Self::new()
    }
}

impl Playlists {
    pub const fn new() -> Self {
        Self {
            lists: [const {
                Playlist {
                    keys: [0; LISTED],
                    count: 0,
                }
            }; PLAYLISTS],
        }
    }

    pub fn keys(&self, list: u8) -> &[u64] {
        let list = self.lists.get(usize::from(list));
        list.and_then(|list| list.keys.get(..usize::from(list.count)))
            .unwrap_or(&[])
    }

    pub fn holds(&self, list: u8, key: u64) -> bool {
        self.keys(list).contains(&key)
    }

    /// Puts a song at the end. False if it is there already or the list is full.
    pub fn add(&mut self, list: u8, key: u64) -> bool {
        if key == 0 || self.holds(list, key) {
            return false;
        }
        let Some(list) = self.lists.get_mut(usize::from(list)) else {
            return false;
        };
        let Some(free) = list.keys.get_mut(usize::from(list.count)) else {
            return false;
        };
        *free = key;
        list.count += 1;
        true
    }

    /// False if the song was not in the list.
    pub fn remove(&mut self, list: u8, key: u64) -> bool {
        let Some(at) = self.keys(list).iter().position(|other| *other == key) else {
            return false;
        };
        let Some(list) = self.lists.get_mut(usize::from(list)) else {
            return false;
        };
        list.keys.copy_within(at + 1.., at);
        list.count -= 1;
        true
    }

    /// The song comes to this place, counted from 0, or to the end, and the others make room.
    /// False if that changes nothing.
    pub fn place(&mut self, list: u8, key: u64, to: u16) -> bool {
        let Some(at) = self.keys(list).iter().position(|other| *other == key) else {
            return false;
        };
        let Some(list) = self.lists.get_mut(usize::from(list)) else {
            return false;
        };
        let to = usize::from(to.min(list.count.saturating_sub(1)));
        let (first, last) = (at.min(to), at.max(to));
        let Some(between) = list.keys.get_mut(first..=last) else {
            return false;
        };
        if to < at {
            between.rotate_right(1);
        } else {
            between.rotate_left(1);
        }
        to != at
    }

    /// Writes the file in pieces of at most 256 bytes. False as soon as
    /// `write` fails.
    ///
    /// | Bytes | |
    /// |---|---|
    /// | 0, 4 bytes | `BPL1` |
    /// | 4, 4 x u16 | number of songs in each list |
    /// | 12, u32 | zero |
    /// | 16, u64 each | the keys, one list after the other |
    /// | after them, u32 | FNV-1a checksum of the bytes before it |
    pub fn save(&self, mut write: impl FnMut(&[u8]) -> bool) -> bool {
        let mut head = [0; HEAD];
        head[..4].copy_from_slice(b"BPL1");
        for (to, list) in head[4..].chunks_exact_mut(2).zip(&self.lists) {
            to.copy_from_slice(&list.count.to_le_bytes());
        }
        let mut sum = checksum(START, &head);
        if !write(&head) {
            return false;
        }
        for list in 0..PLAYLISTS as u8 {
            for keys in self.keys(list).chunks(PIECE / 8) {
                let mut piece = [0; PIECE];
                for (to, key) in piece.chunks_exact_mut(8).zip(keys) {
                    to.copy_from_slice(&key.to_le_bytes());
                }
                let piece = piece.get(..8 * keys.len()).unwrap_or(&[]);
                sum = checksum(sum, piece);
                if !write(piece) {
                    return false;
                }
            }
        }
        write(&sum.to_le_bytes())
    }

    /// Reads what [`Self::save`] wrote; `read` fills its buffer or answers
    /// false. If anything is wrong with the file all lists are empty.
    pub fn load(&mut self, read: impl FnMut(&mut [u8]) -> bool) -> bool {
        let good = self.read(read);
        if !good {
            for list in &mut self.lists {
                list.count = 0;
            }
        }
        good
    }

    fn read(&mut self, mut read: impl FnMut(&mut [u8]) -> bool) -> bool {
        let mut head = [0; HEAD];
        if !read(&mut head) || head[..4] != *b"BPL1" || head[12..] != [0; 4] {
            return false;
        }
        let mut sum = checksum(START, &head);
        for (list, count) in self.lists.iter_mut().zip(head[4..].chunks_exact(2)) {
            let count = u16::from_le_bytes([count[0], count[1]]);
            let Some(keys) = list.keys.get_mut(..usize::from(count)) else {
                return false;
            };
            for keys in keys.chunks_mut(PIECE / 8) {
                let mut piece = [0; PIECE];
                let piece = piece.get_mut(..8 * keys.len()).unwrap_or(&mut []);
                if !read(piece) {
                    return false;
                }
                sum = checksum(sum, piece);
                for (key, bytes) in keys.iter_mut().zip(piece.chunks_exact(8)) {
                    let mut eight = [0; 8];
                    eight.copy_from_slice(bytes);
                    *key = u64::from_le_bytes(eight);
                }
            }
            list.count = count;
        }
        let mut stored = [0; 4];
        read(&mut stored) && u32::from_le_bytes(stored) == sum
    }
}

const HEAD: usize = 16;
const PIECE: usize = 256;
const START: u32 = 0x811c_9dc5;

fn checksum(sum: u32, bytes: &[u8]) -> u32 {
    bytes.iter().fold(sum, |sum, byte| {
        (sum ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
    })
}

/// Where the songs of a playlist are in the library now, given the keys of all
/// songs in it. Songs that are not on the band are left out.
pub fn on_band<'a>(keys: &'a [u64], library: &'a [u64]) -> impl Iterator<Item = u16> + Clone + 'a {
    keys.iter()
        .filter_map(|key| library.iter().position(|other| other == key))
        .filter_map(|at| u16::try_from(at).ok())
}

/// The songs that play one after another, by their numbers in the library. It
/// is made when a song is tapped in a list; later changes of a playlist do not
/// disturb the music.
pub struct Queue {
    source: Source,
    songs: [u16; MAX_SONGS as usize],
    count: u16,
}

impl Default for Queue {
    fn default() -> Self {
        Self::new()
    }
}

impl Queue {
    pub const fn new() -> Self {
        Self {
            source: Source::Local,
            songs: [0; MAX_SONGS as usize],
            count: 0,
        }
    }

    pub fn source(&self) -> Source {
        self.source
    }

    pub fn songs(&self) -> &[u16] {
        self.songs.get(..usize::from(self.count)).unwrap_or(&[])
    }

    /// The library's number of the queue's n-th song.
    pub fn song(&self, n: u16) -> Option<u16> {
        self.songs().get(usize::from(n)).copied()
    }

    /// Where a song of the library is in the queue.
    pub fn find(&self, song: u16) -> Option<u16> {
        let at = self.songs().iter().position(|other| *other == song)?;
        u16::try_from(at).ok()
    }

    pub fn fill(&mut self, source: Source, songs: impl Iterator<Item = u16>) {
        self.source = source;
        self.count = 0;
        for (to, song) in self.songs.iter_mut().zip(songs) {
            *to = song;
            self.count += 1;
        }
    }

    /// The library was read again. `now` tells where a song is now; those that
    /// are gone leave the queue. All songs of the band stay all songs.
    pub fn follow(&mut self, library: u16, now: impl Fn(u16) -> Option<u16>) {
        if self.source == Source::Local {
            self.fill(Source::Local, 0..library.min(MAX_SONGS));
            return;
        }
        let mut kept = 0;
        for at in 0..usize::from(self.count).min(self.songs.len()) {
            if let Some(song) = now(self.songs[at]) {
                self.songs[kept] = song;
                kept += 1;
            }
        }
        self.count = kept as u16;
    }
}
