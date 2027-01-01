//! The song files on the band.
//!
//! They lie in the player's own folder, where the receiver in `band-upload` puts what the
//! AstroBox plugin sends. A watch face can bring songs along as well, as a "song pack": the
//! band unpacks it into `/data/app/watchface/market/<id>/`. Either folder holds
//!
//! - `songs.bin`: one [`HEADER`]-byte header, then one [`RECORD`]-byte record a song;
//! - `s001.bin`, `s002.bin`, ...: MP3 frames without any tags, 44.1 kHz stereo;
//! - `c001.bin`, ...: the cover, 130 x 130 in the firmware's image format, if there is one.
//!
//! All numbers are little endian. Texts are UTF-8, filled up with zeros and
//! always ended by at least one zero.
//!
//! | Header | |
//! |---|---|
//! | 0, 4 bytes | `BPM1` |
//! | 4, u16 | number of songs, 1 to 999 |
//! | 6, u16 | size of a record, 512 |
//! | 8, 8 bytes | zero |
//! | 16, 48 bytes | name of the pack |
//!
//! | Record | |
//! |---|---|
//! | 0, u32 | size of the MP3 file in bytes; 0: deleted on the band, the place is free |
//! | 4, u32 | length in milliseconds |
//! | 8, u16 | number in the file names, 1 to 999 |
//! | 10, u16 | bit 0: there is a cover |
//! | 12, u32 | a dark color that suits the cover, 0xRRGGBB; 0: none |
//! | 16, 16 bytes | zero |
//! | 32, 96 bytes | title |
//! | 128, 96 bytes | artist |
//! | 224, 32 bytes | zero |
//! | 256, 64 x u32 | byte offset of the first frame at or after i/64 of the length |

pub const HEADER: usize = 64;
pub const RECORD: usize = 512;
pub const SEEK_POINTS: usize = 64;
pub const MAX_SONGS_IN_PACK: u16 = 999;

/// The smallest MP3 frame at 44.1 kHz stereo: 32 kbit/s, without padding.
const SMALLEST_FILE: u32 = 104;
const SHORTEST_MS: u32 = 100;
const LONGEST_MS: u32 = 24 * 60 * 60 * 1_000;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Pack {
    pub songs: u16,
}

/// Checked fields of one record; the texts stay in the caller's buffer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Song<'a> {
    pub bytes: u32,
    pub length_ms: u32,
    pub number: u16,
    pub has_cover: bool,
    pub tint: u32,
    pub title: &'a str,
    pub artist: &'a str,
    seek: &'a [u8; 4 * SEEK_POINTS],
}

/// None for anything that is not a header this version understands.
pub fn read_header(header: &[u8; HEADER]) -> Option<Pack> {
    let &[b'B', b'P', b'M', b'1', n0, n1, r0, r1, ..] = header else {
        return None;
    };
    let songs = u16::from_le_bytes([n0, n1]);
    let record = usize::from(u16::from_le_bytes([r0, r1]));
    if record != RECORD || !(1..=MAX_SONGS_IN_PACK).contains(&songs) {
        return None;
    }
    Some(Pack { songs })
}

/// A song that was deleted on the band. Its record stays, so that the others
/// keep their places.
pub fn is_deleted(record: &[u8; RECORD]) -> bool {
    record[..4] == [0; 4]
}

/// None for a record that cannot be played safely.
pub fn read_record(record: &[u8; RECORD]) -> Option<Song<'_>> {
    let bytes = u32_at(record, 0);
    let length_ms = u32_at(record, 4);
    let number = u16::from_le_bytes([record[8], record[9]]);
    if bytes < SMALLEST_FILE
        || !(SHORTEST_MS..=LONGEST_MS).contains(&length_ms)
        || !(1..=MAX_SONGS_IN_PACK).contains(&number)
    {
        return None;
    }
    let song = Song {
        bytes,
        length_ms,
        number,
        has_cover: record[10] & 1 != 0,
        tint: u32_at(record, 12) & 0xff_ffff,
        title: text(&record[32..128]),
        artist: text(&record[128..224]),
        seek: record.last_chunk()?,
    };
    let mut before = 0;
    for point in 0..SEEK_POINTS {
        let offset = song.point(point);
        if offset < before || offset >= bytes {
            return None;
        }
        before = offset;
    }
    Some(song)
}

impl Song<'_> {
    /// Where to start reading for a position; never past the last frame.
    pub fn offset_at(&self, ms: u32) -> u32 {
        let length = self.length_ms.max(1);
        // The time in 64ths of the length: whole ones, and what is left over.
        let time = u64::from(ms.min(length - 1)) * SEEK_POINTS as u64;
        let length = u64::from(length);
        let point = (time / length) as usize;
        let rest = time % length;
        let from = self.point(point);
        let to = if point + 1 < SEEK_POINTS {
            self.point(point + 1)
        } else {
            self.bytes
        };
        // `rest` is below `length`, so this never reaches `to`.
        from + (u64::from(to.saturating_sub(from)) * rest / length) as u32
    }

    fn point(&self, index: usize) -> u32 {
        u32_at(self.seek, index % SEEK_POINTS * 4)
    }
}

/// `at` has to leave room for four bytes.
fn u32_at<const N: usize>(bytes: &[u8; N], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The text of a field: up to the first zero, and only as far as it is UTF-8.
fn text(field: &[u8]) -> &str {
    let text = field.split(|byte| *byte == 0).next().unwrap_or(field);
    match core::str::from_utf8(text) {
        Ok(text) => text,
        Err(error) => {
            let valid = text.get(..error.valid_up_to()).unwrap_or_default();
            core::str::from_utf8(valid).unwrap_or_default()
        }
    }
}
