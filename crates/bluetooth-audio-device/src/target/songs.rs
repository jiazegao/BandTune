//! The songs on the band: finds them, reads single ones and deletes them.
//! The file format is described in `band_player_core::library`.

use core::ffi::{CStr, c_void};
use core::fmt::Write;

use band_player_core::library::{self, HEADER, RECORD};
use band_player_core::lists;
use band_player_core::player::MAX_SONGS;
use band_upload::wire::{self, MOST_MARKS};
use band10_firmware::*;

/// The band unpacks every installed watch face into a folder of its own here.
const MARKET: &str = "/data/app/watchface/market";
/// Songs that AstroBox's plugin sends directly lie here, in the format of a pack.
const OWN: &str = "/data/band_player";
const MAX_PACKS: usize = 25;
/// Longest folder name; the band uses numbers of up to 12 digits.
const ID: usize = 16;

/// A zero-terminated path.
#[derive(Clone, Copy)]
pub struct Path {
    bytes: [u8; 72],
    len: usize,
}

impl Path {
    pub const EMPTY: Self = Self {
        bytes: [0; 72],
        len: 0,
    };

    fn new(text: core::fmt::Arguments) -> Self {
        let mut path = Self::EMPTY;
        let _ = path.write_fmt(text);
        path
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl Write for Path {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.len + text.len();
        // One byte stays free for the zero.
        if end >= self.bytes.len() {
            return Err(core::fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// A folder with songs in it: a watch face, or the player's own folder.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Pack {
    id: [u8; ID],
}

impl Pack {
    const EMPTY: Self = Self { id: [0; ID] };
    /// Songs that arrive without a watch face around them.
    const OWN: Self = {
        let mut id = [0; ID];
        (id[0], id[1], id[2]) = (b'o', b'w', b'n');
        Self { id }
    };

    fn file(&self, name: core::fmt::Arguments) -> Path {
        if *self == Self::OWN {
            return Path::new(format_args!("{OWN}/{name}"));
        }
        Path::new(format_args!("{MARKET}/{}/{name}", self.name()))
    }

    /// The number of the watch face, or `own`.
    fn name(&self) -> &str {
        let len = self.id.iter().position(|byte| *byte == 0).unwrap_or(ID);
        core::str::from_utf8(&self.id[..len]).unwrap_or("")
    }

    fn list(&self) -> Path {
        self.file(format_args!("songs.bin"))
    }
}

/// Where the library's n-th song is: the pack, and the record in its list.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Slot {
    pack: u8,
    record: u16,
}

/// All songs on the band, counted through from 0.
#[derive(PartialEq, Eq)]
pub struct Library {
    packs: [Pack; MAX_PACKS],
    count: usize,
    slots: [Slot; MAX_SONGS as usize],
    /// What makes each song that song. Its place does not: a pack that was built
    /// anew may have another song there.
    keys: [u64; MAX_SONGS as usize],
    songs: u16,
    bytes: u64,
}

/// One song, independent of its number, which changes with the packs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pack: Pack,
    index: u16,
}

/// Songs that the phone is having deleted. From the next look on nobody knows them any
/// more, see [`Library::scan`]: the player goes on without them. Only then their files go.
pub struct Leaving {
    marks: [u32; MOST_MARKS],
    chosen: usize,
    /// Those that the last look has found and that are still there, with their keys.
    songs: [(Place, u64); MOST_MARKS],
    found: usize,
}

impl Leaving {
    pub const EMPTY: Self = {
        let nowhere = Place {
            pack: Pack::EMPTY,
            index: 0,
        };
        Self {
            marks: [0; MOST_MARKS],
            chosen: 0,
            songs: [(nowhere, 0); MOST_MARKS],
            found: 0,
        }
    };

    /// These instead of all that were chosen before.
    pub fn choose(&mut self, marks: impl Iterator<Item = u32>) {
        self.clear();
        for (to, mark) in self.marks.iter_mut().zip(marks) {
            *to = mark;
            self.chosen += 1;
        }
    }

    /// Whatever is still there may stay.
    pub fn clear(&mut self) {
        (self.chosen, self.found) = (0, 0);
    }

    pub fn is_empty(&self) -> bool {
        self.chosen == 0
    }

    /// How many are still there.
    pub fn left(&self) -> usize {
        self.found
    }

    /// Whether this song is one of them; then it is noted.
    fn takes(&mut self, place: Place, record: &Record) -> bool {
        let chosen = &self.marks[..self.chosen];
        if chosen.is_empty() || !chosen.contains(&place.mark(record)) {
            return false;
        }
        let Some(to) = self.songs.get_mut(self.found) else {
            return false;
        };
        *to = (place, record.key());
        self.found += 1;
        true
    }

    /// Deletes one of them and answers its key. None: that did not work.
    pub fn delete_one(&mut self, record: &mut Record) -> Option<u64> {
        let (place, key) = self.songs[..self.found].last()?;
        if !place.delete(*key, record) {
            return None;
        }
        let key = *key;
        self.found -= 1;
        Some(key)
    }
}

/// A song's record with the texts in it.
pub struct Record {
    bytes: [u8; RECORD],
}

impl Record {
    pub const EMPTY: Self = Self { bytes: [0; RECORD] };

    pub fn song(&self) -> Option<library::Song<'_>> {
        library::read_record(&self.bytes)
    }

    fn key(&self) -> u64 {
        lists::key(&self.bytes)
    }
}

/// An open file that closes itself.
struct File(i32);

impl File {
    fn open(path: &Path, flags: i32) -> Option<Self> {
        let fd = unsafe { nuttx_open(path.bytes().as_ptr(), flags) };
        // Not `then_some`: that would make a file of a failure, and close it.
        (fd >= 0).then(|| Self(fd))
    }

    fn go_to(&self, offset: usize) -> bool {
        let there = offset as i64;
        unsafe { nuttx_lseek(self.0, there, 0) == there }
    }

    /// Fills the buffer; false if the file ends before that.
    fn read(&self, buffer: &mut [u8]) -> bool {
        let (to, len) = (buffer.as_mut_ptr().cast::<c_void>(), buffer.len());
        unsafe { nuttx_read(self.0, to, len as u32) == len as i32 }
    }

    fn write(&self, bytes: &[u8]) -> bool {
        let (from, len) = (bytes.as_ptr().cast::<c_void>(), bytes.len());
        unsafe { nuttx_write(self.0, from, len as u32) == len as i32 }
    }

    /// Whether everything written has reached the file.
    fn close(self) -> bool {
        let fd = self.0;
        core::mem::forget(self);
        unsafe { nuttx_close(fd) == 0 }
    }
}

/// Opens a song's music, to be read from this place on. The number is worth something
/// only to the program that asked: every program has open files of its own.
pub fn open_at(music: &Path, offset: u32) -> Option<i32> {
    let file = File::open(music, O_RDONLY)?;
    if offset != 0 && !file.go_to(offset as usize) {
        return None;
    }
    let fd = file.0;
    core::mem::forget(file);
    Some(fd)
}

impl Drop for File {
    fn drop(&mut self) {
        unsafe { nuttx_close(self.0) };
    }
}

impl Library {
    pub const EMPTY: Self = Self {
        packs: [Pack::EMPTY; MAX_PACKS],
        count: 0,
        slots: [Slot { pack: 0, record: 0 }; MAX_SONGS as usize],
        keys: [0; MAX_SONGS as usize],
        songs: 0,
        bytes: 0,
    };

    /// Looks through all folders and reads every song's record. Those that are `leaving`
    /// are left out.
    pub fn scan(&mut self, record: &mut Record, leaving: &mut Leaving) {
        (self.count, self.songs, self.bytes) = (0, 0, 0);
        leaving.found = 0;
        self.find_packs();
        for pack in 0..self.count {
            self.read_pack(pack, record, leaving);
        }
        // Otherwise two libraries could differ in what neither of them uses.
        self.packs[self.count..].fill(Pack::EMPTY);
        self.slots[usize::from(self.songs)..].fill(Slot { pack: 0, record: 0 });
        self.keys[usize::from(self.songs)..].fill(0);
    }

    fn find_packs(&mut self) {
        let market = Path::new(format_args!("{MARKET}"));
        let folder = unsafe { nuttx_opendir(market.bytes().as_ptr()) };
        while !folder.is_null() {
            let entry = unsafe { nuttx_readdir(folder) };
            if entry.is_null() {
                unsafe { nuttx_closedir(folder) };
                break;
            }
            // SAFETY: the firmware ends the name in a zero.
            let name = unsafe { CStr::from_ptr(entry.add(1).cast()) }.to_bytes();
            if name.is_empty() || name.len() >= ID || !name.iter().all(u8::is_ascii_digit) {
                continue;
            }
            let mut pack = Pack::EMPTY;
            pack.id[..name.len()].copy_from_slice(name);
            // One place stays free for the player's own folder.
            if self.count == MAX_PACKS - 1 || header(&pack).is_none() {
                continue;
            }
            // Folders come in no particular order; the list should not jump around.
            let mut at = self.count;
            while at > 0 && self.packs[at - 1].id > pack.id {
                self.packs[at] = self.packs[at - 1];
                at -= 1;
            }
            self.packs[at] = pack;
            self.count += 1;
        }
        if header(&Pack::OWN).is_some() {
            self.packs[self.count] = Pack::OWN;
            self.count += 1;
        }
    }

    fn read_pack(&mut self, pack: usize, record: &mut Record, leaving: &mut Leaving) {
        let Some((file, songs)) = header(&self.packs[pack]) else {
            return;
        };
        for index in 0..songs {
            if self.songs == MAX_SONGS || !file.read(&mut record.bytes) {
                return;
            }
            let place = Place {
                pack: self.packs[pack],
                index,
            };
            if library::is_deleted(&record.bytes) || leaving.takes(place, record) {
                continue;
            }
            let at = usize::from(self.songs);
            self.slots[at] = Slot {
                pack: pack as u8,
                record: index,
            };
            self.keys[at] = record.key();
            self.songs += 1;
            self.bytes += u64::from(record.song().map_or(0, |song| song.bytes));
        }
    }

    pub fn copy_from(&mut self, other: &Self) {
        self.packs = other.packs;
        self.slots = other.slots;
        self.keys = other.keys;
        (self.count, self.songs, self.bytes) = (other.count, other.songs, other.bytes);
    }

    pub fn songs(&self) -> u16 {
        self.songs
    }

    /// What makes each song that song, by its number.
    pub fn keys(&self) -> &[u64] {
        &self.keys[..usize::from(self.songs)]
    }

    /// Where a song of an older look at the packs is now: in its old place, or
    /// wherever else it is found.
    pub fn follow(&self, old: &Self, song: u16) -> Option<u16> {
        let key = *old.keys().get(usize::from(song))?;
        self.look_up(&old.place(song)?, key)
    }

    /// The number of the song with this key, best the one in this place.
    pub fn look_up(&self, place: &Place, key: u64) -> Option<u16> {
        let here = |song: &u16| self.keys().get(usize::from(*song)) == Some(&key);
        let elsewhere = || self.keys().iter().position(|other| *other == key);
        let there = self.number_of(place).filter(here);
        there.or_else(|| u16::try_from(elsewhere()?).ok())
    }

    /// Size of all songs together.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn place(&self, song: u16) -> Option<Place> {
        let slot = self.slots[..usize::from(self.songs)].get(usize::from(song))?;
        Some(Place {
            pack: *self.packs.get(usize::from(slot.pack))?,
            index: slot.record,
        })
    }

    /// Where a song is now that the packs may have changed.
    ///
    /// `place` may also come from [`Place::load`], after a restart.
    pub fn number_of(&self, place: &Place) -> Option<u16> {
        let packs = &self.packs[..self.count];
        let pack = packs.iter().position(|pack| *pack == place.pack)?;
        let slots = &self.slots[..usize::from(self.songs)];
        let song = slots
            .iter()
            .position(|slot| usize::from(slot.pack) == pack && slot.record == place.index)?;
        u16::try_from(song).ok()
    }
}

/// Opens a pack's list and answers how many records it has.
fn header(pack: &Pack) -> Option<(File, u16)> {
    let file = File::open(&pack.list(), O_RDONLY)?;
    let mut header = [0; HEADER];
    if !file.read(&mut header) {
        return None;
    }
    let songs = library::read_header(&header)?.songs;
    Some((file, songs))
}

/// Reads records one after another and opens a pack's list only once.
#[derive(Default)]
pub struct Reader(Option<(Pack, File)>);

impl Reader {
    pub fn read(&mut self, place: &Place, record: &mut Record) -> bool {
        if self.0.as_ref().is_none_or(|(pack, _)| *pack != place.pack) {
            let file = File::open(&place.pack.list(), O_RDONLY);
            self.0 = file.map(|file| (place.pack, file));
        }
        self.0
            .as_ref()
            .is_some_and(|(_, file)| file.go_to(place.offset()) && file.read(&mut record.bytes))
            && record.song().is_some()
    }
}

/// Free bytes in the band's storage.
pub fn free_bytes() -> Option<u64> {
    let mut info = StorageInfo::default();
    // SAFETY: the path ends in a zero, and the firmware fills the 64 bytes.
    if unsafe { nuttx_statfs(c"/data".as_ptr().cast(), &mut info) } != 0 || info.block == 0 {
        return None;
    }
    Some(info.available.min(info.blocks) * u64::from(info.block))
}

/// Bytes of [`Place::save`].
pub const SAVED: usize = ID + 2;

impl Place {
    pub fn save(&self) -> [u8; SAVED] {
        let mut out = [0; SAVED];
        out[..ID].copy_from_slice(&self.pack.id);
        out[ID..].copy_from_slice(&self.index.to_le_bytes());
        out
    }

    /// Good for [`Library::number_of`] only; None if nothing was saved.
    pub fn load(saved: &[u8; SAVED]) -> Option<Self> {
        let mut pack = Pack::EMPTY;
        pack.id.copy_from_slice(&saved[..ID]);
        (pack.id[0] != 0 && pack.id[ID - 1] == 0).then_some(Self {
            pack,
            index: u16::from_le_bytes([saved[ID], saved[ID + 1]]),
        })
    }

    fn offset(&self) -> usize {
        HEADER + usize::from(self.index) * RECORD
    }

    pub fn read(&self, record: &mut Record) -> bool {
        Reader::default().read(self, record)
    }

    /// What the phone calls the song when it asks to delete it.
    pub fn mark(&self, record: &Record) -> u32 {
        wire::mark(&record.bytes, self.pack.name())
    }

    pub fn music(&self, song: &library::Song) -> Path {
        self.pack.file(format_args!("s{:03}.bin", song.number))
    }

    pub fn cover(&self, song: &library::Song) -> Option<Path> {
        song.has_cover
            .then(|| self.pack.file(format_args!("c{:03}.bin", song.number)))
    }

    /// Deletes the song for good, if it is still the one with this key. Its
    /// record goes first: whenever the power fails, no song is left in the list
    /// without its music.
    pub fn delete(&self, key: u64, record: &mut Record) -> bool {
        if !self.read(record) || record.key() != key {
            return false;
        }
        let Some(song) = record.song() else {
            return false;
        };
        let (music, cover) = (self.music(&song), self.cover(&song));
        let Some(file) = File::open(&self.pack.list(), O_RDWR) else {
            return false;
        };
        // A size of 0 is a deleted song.
        let gone = file.go_to(self.offset()) && file.write(&[0; 4]);
        if !(file.close() && gone) {
            return false;
        }
        unsafe {
            nuttx_unlink(music.bytes().as_ptr());
            if let Some(cover) = cover {
                nuttx_unlink(cover.bytes().as_ptr());
            }
        }
        true
    }
}
