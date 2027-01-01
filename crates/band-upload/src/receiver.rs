//! The player's side of an upload.
//!
//! Nothing of a song is visible to the player until all of it is there. Until then
//! it lies in `music.new` and `cover.new`, which nobody else looks at. Whatever
//! happens in between, a restart of the band included, the player's folder holds
//! exactly the songs from before, and the next start removes the rest.
//!
//! When the whole song is there and its checksum is right:
//!
//! 1. The two files get their final names, `s001.bin` and `c001.bin`. No record
//!    names them yet, so nobody sees them. After a cut here, [`Receiver::tidy`]
//!    removes them.
//! 2. The record goes into the list, with 0 as the size. That is how a deleted song
//!    looks, so the player still sees nothing.
//! 3. If the list has become longer, its header gets the new number of songs.
//! 4. The size goes into the record: four bytes, written in one go. Now the song is
//!    there.

use crate::remote::{self, Remote};
use crate::wire::{
    self, BLOCK, Checksum, Entry, Marks, Outcome, PIECE, Plan, RECORD, Request, Status,
};

/// Data messages under way when nothing speaks against it: what AstroBox allows
/// for a Supervisor that holds 16 requests.
pub const FULL_PACE: u8 = 15;

/// Pieces wait here until a whole block is complete, because the band writes whole
/// blocks best. It also puts pieces that overtook each other back in order.
pub const WINDOW: usize = 4 * BLOCK;
pub type Window = [u8; WINDOW];

// A block that is not complete yet, and behind it everything that can be under way.
const _: () = assert!(WINDOW >= BLOCK + FULL_PACE as usize * PIECE && WINDOW % BLOCK == 0);

const MUSIC: &str = "music.new";
const COVER: &str = "cover.new";
const LIST: &str = "songs.bin";
const NEW_LIST: &str = "songs.new";

/// The list as `band_player_core::library` describes it.
const HEADER: usize = 64;
const MAGIC: [u8; 4] = *b"BPM1";
const NAME_OF_FOLDER: &[u8] = b"From AstroBox";
const COUNT_AT: u32 = 4;
const MOST_SONGS: u16 = 999;

/// What the file system needs besides the song itself.
const SLACK: u64 = 64 << 10;
/// How often a running transfer looks at the free storage.
const LOOK_EVERY: u32 = 1 << 20;

/// Everything the receiver needs from the band. Names are files in the player's own
/// folder. Errors are the band's error numbers.
pub trait Band: Remote {
    type File;

    /// Opens an empty file, in place of an old one with this name.
    fn create(&mut self, name: &str) -> Result<Self::File, i32>;
    /// Opens a file to read and write. None: there is no such file.
    fn open(&mut self, name: &str) -> Result<Option<Self::File>, i32>;
    fn seek(&mut self, file: &mut Self::File, to: u32) -> Result<(), i32>;
    /// Fewer bytes than asked for only at the end of the file.
    fn read(&mut self, file: &mut Self::File, buffer: &mut [u8]) -> Result<usize, i32>;
    /// All of the bytes, or an error.
    fn write(&mut self, file: &mut Self::File, bytes: &[u8]) -> Result<(), i32>;
    /// Comes back when everything written so far would survive a power cut.
    fn sync(&mut self, file: &mut Self::File) -> Result<(), i32>;
    fn close(&mut self, file: Self::File) -> Result<(), i32>;
    fn rename(&mut self, from: &str, to: &str) -> Result<(), i32>;
    /// Fine if there is no such file.
    fn remove(&mut self, name: &str) -> Result<(), i32>;
    /// The bytes songs may still take, with a reserve for the band already taken off.
    fn free(&mut self) -> Result<u64, i32>;

    /// Memory for one transfer. None: there is none.
    fn window(&mut self) -> Option<&'static mut Window>;
    fn give_back(&mut self, window: &'static mut Window);

    /// Sends a message to the phone. False: not possible right now.
    fn say(&mut self, message: &[u8]) -> bool;
    /// How many Data messages may be under way, 1 to [`FULL_PACE`].
    fn pace(&mut self) -> u8;

    /// What a cover has to begin with on this band, in place of the first 12 bytes that the phone
    /// sends. None: those are right.
    fn cover_head(&self, _sent: &[u8; 12]) -> Option<[u8; 4]> {
        None
    }
    /// Whether the player could play the song with this record.
    fn playable(&self, record: &[u8; RECORD]) -> bool;
    fn version(&self) -> &str;
    /// Shows every song the player has, from everywhere, always in the same order, with its
    /// record and the name of its folder. [`Entry::mark`] is 0: working it out takes a moment,
    /// and only the songs that are told need one.
    fn each_song(&mut self, see: &mut dyn FnMut(&Entry, &[u8; RECORD], &str));
    /// Deletes songs with these marks, see [`wire::mark`], for a moment only. Answers how
    /// many of them are still there; then the phone asks again.
    fn delete(&mut self, marks: Marks) -> Result<u32, i32>;
}

struct Transfer<F> {
    sum: u32,
    plan: Plan,
    window: &'static mut Window,
    /// Pieces that are there without a gap.
    have: u32,
    /// Bit n: piece `have + n` is there, too.
    ahead: u64,
    /// Bytes of the stream that have left the window.
    written: u32,
    checksum: Checksum,
    record: [u8; RECORD],
    music: F,
    cover: Option<F>,
}

/// Keeps one transfer. All of it runs on the task that gets the messages.
pub struct Receiver<F> {
    transfer: Option<Transfer<F>>,
    /// Why the last transfer was given up, for whoever still asks.
    failed: Option<(u32, Outcome)>,
    /// The song that was taken in last, should the answer have got lost.
    finished: Option<(u32, u16)>,
    /// The pace the phone knows.
    pace: u8,
    /// The trouble the phone knows.
    trouble: Option<Outcome>,
    taken: u32,
}

const fn storage(error: i32) -> Outcome {
    Outcome::new(Status::Storage, error.unsigned_abs())
}

impl<F> Default for Receiver<F> {
    fn default() -> Self {
        Self::new()
    }
}

impl<F> Receiver<F> {
    pub const fn new() -> Self {
        Self {
            transfer: None,
            failed: None,
            finished: None,
            pace: 0,
            trouble: None,
            taken: 0,
        }
    }

    /// How far the running transfer is: bytes that are there, bytes in all.
    pub fn progress(&self) -> Option<(u32, u32)> {
        let transfer = self.transfer.as_ref()?;
        let (at, _) = transfer.plan.piece(transfer.have);
        Some((at, transfer.plan.total()))
    }

    /// How many songs have been taken in since the start.
    pub fn songs_taken(&self) -> u32 {
        self.taken
    }

    /// Deals with one message from the phone.
    pub fn take<B: Band<File = F>>(&mut self, band: &mut B, message: &[u8]) {
        let Some((number, request)) = wire::read_request(message) else {
            self.answer(band, message, Outcome::new(Status::NotUnderstood, 0));
            return;
        };
        let outcome = match request {
            Request::Data { piece, bytes } => return self.data(band, number, piece, bytes),
            Request::Hello { .. } => match self.hello(band, number) {
                Ok(()) => return,
                Err(error) => storage(error),
            },
            Request::List { from } => return self.list(band, number, from),
            Request::Begin {
                sum,
                plan,
                song,
                again,
            } => {
                if again && self.has_already(band, sum, song) {
                    // Nothing is missing. The phone finishes next, and learns the number.
                    self.answer(band, message, Outcome::new(Status::Done, plan.pieces()));
                    return;
                }
                self.begin(band, sum, plan)
            }
            Request::Finish { sum } => self.finish(band, sum),
            Request::Cancel { sum } => {
                if self
                    .transfer
                    .as_ref()
                    .is_some_and(|transfer| transfer.sum == sum)
                {
                    self.abandon(band);
                }
                Outcome::new(Status::Done, 0)
            }
            Request::Delete { marks } => {
                let outcome = match band.delete(marks) {
                    Ok(left) => Outcome::new(Status::Done, left),
                    Err(error) => storage(error),
                };
                // Whoever sends a song does not read this answer. So a new pace in it does
                // not count as told, and the next piece brings it.
                let told = self.pace;
                self.answer(band, message, outcome);
                self.pace = told;
                return;
            }
            Request::Settings
            | Request::Headphones
            | Request::Playlist { .. }
            | Request::Change(_)
            | Request::Edit { .. }
            | Request::Wish(_) => {
                // The same goes for the pace in these.
                let pace = band.pace();
                if let Some(answer) = remote::answer(band, message, &request, pace) {
                    band.say(answer.as_bytes());
                }
                return;
            }
        };
        self.answer(band, message, outcome);
    }

    /// Forgets the running transfer and gives its storage back.
    pub fn abandon<B: Band<File = F>>(&mut self, band: &mut B) {
        if let Some(transfer) = self.transfer.take() {
            transfer.drop_files(band);
        }
    }

    /// Removes what a cut left behind. Songs are never touched: only files that no
    /// record names.
    pub fn tidy<B: Band<File = F>>(&mut self, band: &mut B) {
        if self.transfer.is_some() {
            return;
        }
        for name in [MUSIC, COVER, NEW_LIST] {
            let _ = band.remove(name);
        }
        let _ = look_through(band, |band, number, record| {
            if record.is_none() {
                let _ = band.remove(Name::music(number).as_str());
                let _ = band.remove(Name::cover(number).as_str());
            }
        });
    }

    fn answer<B: Band<File = F>>(&mut self, band: &mut B, to: &[u8], outcome: Outcome) {
        let pace = band.pace();
        let free = kib(band.free().unwrap_or(0));
        if band.say(wire::answer(to, pace, outcome, free).as_bytes()) {
            self.pace = pace;
        }
    }

    fn hello<B: Band<File = F>>(&mut self, band: &mut B, number: u8) -> Result<(), i32> {
        self.tidy(band);
        let pace = band.pace();
        let mut songs = 0;
        band.each_song(&mut |_, _, _| songs += 1);
        let greeting = wire::Greeting {
            version: wire::VERSION,
            extras: wire::EXTRAS,
            songs,
            free: kib(band.free()?),
            player: band.version(),
        };
        let message = wire::greeting(number, pace, &greeting);
        if band.say(message.as_bytes()) {
            self.pace = pace;
        }
        Ok(())
    }

    fn list<B: Band<File = F>>(&mut self, band: &mut B, number: u8, from: u16) {
        let pace = band.pace();
        let mut message = wire::EntriesMessage::new(number, pace, from);
        let (mut songs, mut room) = (0, true);
        band.each_song(&mut |entry, record, folder| {
            if songs >= from && room {
                let mark = wire::mark(record, folder);
                room = message.add(&Entry { mark, ..*entry });
            }
            songs += 1;
        });
        if band.say(message.finish(songs).as_bytes()) {
            self.pace = pace;
        }
    }

    /// Whether the song with this record is there. Even a restart does not matter then.
    fn has_already<B: Band<File = F>>(&mut self, band: &mut B, sum: u32, song: u32) -> bool {
        if self.transfer.is_some() {
            return false;
        }
        let mut found = self.finished.filter(|(last, _)| *last == sum);
        let _ = look_through(band, |_, number, record| {
            if let Some(record) = record {
                let mut record = *record;
                record[8..10].copy_from_slice(&1u16.to_le_bytes());
                if wire::Checksum::of(&record) == song {
                    found = Some((sum, number));
                }
            }
        });
        self.finished = found.or(self.finished);
        found.is_some()
    }

    fn begin<B: Band<File = F>>(&mut self, band: &mut B, sum: u32, plan: Plan) -> Outcome {
        self.failed = None;
        self.trouble = None;
        if let Some(transfer) = &self.transfer
            && transfer.sum == sum
            && transfer.plan == plan
        {
            return Outcome::new(Status::Done, transfer.have);
        }
        self.abandon(band);
        self.finished = None;
        match Transfer::begin(band, sum, plan) {
            Ok(transfer) => {
                self.transfer = Some(transfer);
                Outcome::new(Status::Done, 0)
            }
            Err(outcome) => outcome,
        }
    }

    fn data<B: Band<File = F>>(&mut self, band: &mut B, tag: u8, piece: u32, bytes: &[u8]) {
        let result = match &mut self.transfer {
            Some(transfer) if wire::tag(transfer.sum) == tag => {
                let result = transfer.take(band, piece, bytes);
                if let Err(outcome) = result
                    && outcome.status != Status::Incomplete
                {
                    self.failed = Some((transfer.sum, outcome));
                    self.abandon(band);
                }
                result
            }
            _ => Err(match self.failed {
                Some((sum, outcome)) if wire::tag(sum) == tag => outcome,
                _ => Outcome::new(Status::Unknown, 0),
            }),
        };
        let pace = band.pace();
        match result {
            // Everything behind the gap brings the same trouble: say it once.
            Err(outcome) if self.trouble != Some(outcome) => {
                if band.say(wire::trouble(tag, pace, outcome).as_bytes()) {
                    self.trouble = Some(outcome);
                    self.pace = pace;
                }
            }
            _ if self.pace != pace => {
                if band.say(wire::pace(tag, pace).as_bytes()) {
                    self.pace = pace;
                }
            }
            _ => {}
        }
    }

    fn finish<B: Band<File = F>>(&mut self, band: &mut B, sum: u32) -> Outcome {
        let transfer = match self.transfer.take() {
            Some(transfer) if transfer.sum == sum => transfer,
            other => {
                self.transfer = other;
                return match (self.finished, self.failed) {
                    (Some((last, number)), _) if last == sum => {
                        Outcome::new(Status::Done, number.into())
                    }
                    (_, Some((last, outcome))) if last == sum => outcome,
                    _ => Outcome::new(Status::Unknown, 0),
                };
            }
        };
        if transfer.have < transfer.plan.pieces() {
            let missing = Outcome::new(Status::Incomplete, transfer.have);
            self.transfer = Some(transfer);
            return missing;
        }
        match transfer.finish(band) {
            Ok(number) => {
                self.finished = Some((sum, number));
                self.taken = self.taken.wrapping_add(1);
                Outcome::new(Status::Done, number.into())
            }
            Err(outcome) => {
                self.failed = Some((sum, outcome));
                outcome
            }
        }
    }
}

impl<F> Transfer<F> {
    fn begin<B: Band<File = F>>(band: &mut B, sum: u32, plan: Plan) -> Result<Self, Outcome> {
        if !plan.sensible() {
            return Err(Outcome::new(Status::NotUnderstood, 0));
        }
        // Better to find out now than after minutes of sending.
        look_through(band, |_, _, _| {})?;
        if band.free().map_err(storage)? < u64::from(plan.total()) + SLACK {
            return Err(Outcome::new(Status::Full, 0));
        }
        let music = band.create(MUSIC).map_err(storage)?;
        let cover = match plan.cover {
            0 => Ok(None),
            _ => band.create(COVER).map(Some),
        };
        let cover = match cover {
            Ok(cover) => cover,
            Err(error) => {
                let _ = band.close(music);
                let _ = band.remove(MUSIC);
                return Err(storage(error));
            }
        };
        let Some(window) = band.window() else {
            close_and_remove(band, music, cover);
            const NO_MEMORY: i32 = 12;
            return Err(storage(NO_MEMORY));
        };
        Ok(Self {
            sum,
            plan,
            window,
            have: 0,
            ahead: 0,
            written: 0,
            checksum: Checksum::START,
            record: [0; RECORD],
            music,
            cover,
        })
    }

    fn drop_files<B: Band<File = F>>(self, band: &mut B) {
        band.give_back(self.window);
        close_and_remove(band, self.music, self.cover);
    }

    fn take<B: Band<File = F>>(
        &mut self,
        band: &mut B,
        piece: u32,
        bytes: &[u8],
    ) -> Result<(), Outcome> {
        let (at, len) = self.plan.piece(piece);
        if len == 0 || len != bytes.len() {
            return Err(Outcome::new(Status::NotUnderstood, 0));
        }
        if piece < self.have {
            return Ok(()); // It came twice.
        }
        let place = piece - self.have;
        if at + len as u32 > self.written + WINDOW as u32 || place >= u64::BITS {
            return Err(Outcome::new(Status::Incomplete, self.have));
        }
        let from = at as usize % WINDOW;
        let (first, second) = bytes.split_at(len.min(WINDOW - from));
        self.window[from..from + first.len()].copy_from_slice(first);
        self.window[..second.len()].copy_from_slice(second);
        self.ahead |= 1 << place;
        while self.ahead & 1 != 0 {
            self.ahead >>= 1;
            self.have += 1;
        }
        self.write(band)
    }

    /// Writes every block that is complete.
    fn write<B: Band<File = F>>(&mut self, band: &mut B) -> Result<(), Outcome> {
        let total = self.plan.total();
        let (there, _) = self.plan.piece(self.have);
        while self.written < total {
            let end = (self.written + BLOCK as u32).min(total);
            if end > there {
                break;
            }
            let from = self.written as usize % WINDOW;
            let block = &self.window[from..from + (end - self.written) as usize];
            self.checksum.add(block);
            if self.written < Plan::COVER_AT {
                self.record.copy_from_slice(&block[..RECORD]);
                if !self.promising(band) {
                    return Err(Outcome::new(Status::NotPlayable, 0));
                }
            } else if self.written >= self.plan.music_at() {
                band.write(&mut self.music, block).map_err(storage)?;
            } else if let Some(cover) = &mut self.cover {
                // The zeros behind the cover only fill up its last block.
                let rest = (Plan::COVER_AT + self.plan.cover - self.written) as usize;
                let mut part = &block[..block.len().min(rest)];
                if self.written == Plan::COVER_AT
                    && let Some((sent, pixels)) = part.split_first_chunk()
                    && let Some(own) = band.cover_head(sent)
                {
                    band.write(cover, &own).map_err(storage)?;
                    part = pixels;
                }
                band.write(cover, part).map_err(storage)?;
            }
            self.written = end;
            // Somebody else may be using the storage, too.
            if self.written % LOOK_EVERY == 0
                && band.free().map_err(storage)? < u64::from(total - self.written)
            {
                return Err(Outcome::new(Status::Full, 0));
            }
        }
        Ok(())
    }

    /// The record fits to what was announced, and the player accepts it.
    fn promising<B: Band<File = F>>(&self, band: &B) -> bool {
        let size = self
            .record
            .first_chunk()
            .map(|size| u32::from_le_bytes(*size));
        size == Some(self.plan.music)
            && (self.record[10] & 1 != 0) == (self.plan.cover != 0)
            && band.playable(&self.record)
    }

    fn finish<B: Band<File = F>>(mut self, band: &mut B) -> Result<u16, Outcome> {
        band.give_back(self.window);
        let mut safe = band.sync(&mut self.music);
        if let Some(cover) = &mut self.cover {
            safe = safe.and(band.sync(cover));
        }
        let has_cover = self.cover.is_some();
        safe = safe.and(band.close(self.music));
        if let Some(cover) = self.cover {
            safe = safe.and(band.close(cover));
        }
        let result = if let Err(error) = safe {
            Err(storage(error))
        } else if self.checksum.value() != self.sum {
            Err(Outcome::new(Status::Damaged, 0))
        } else {
            add_song(band, &self.record, has_cover)
        };
        if result.is_err() {
            let _ = band.remove(MUSIC);
            let _ = band.remove(COVER);
        }
        result
    }
}

fn close_and_remove<B: Band>(band: &mut B, music: B::File, cover: Option<B::File>) {
    let _ = band.close(music);
    let _ = band.remove(MUSIC);
    if let Some(cover) = cover {
        let _ = band.close(cover);
        let _ = band.remove(COVER);
    }
}

fn kib(bytes: u64) -> u32 {
    u32::try_from(bytes >> 10).unwrap_or(u32::MAX)
}

// ---- the list of songs ----

/// `s001.bin` or `c001.bin`.
struct Name([u8; 8]);

impl Name {
    fn new(kind: u8, number: u16) -> Self {
        let digit = |value: u16| b'0' + (value % 10) as u8;
        Self([
            kind,
            digit(number / 100),
            digit(number / 10),
            digit(number),
            b'.',
            b'b',
            b'i',
            b'n',
        ])
    }

    fn music(number: u16) -> Self {
        Self::new(b's', number)
    }

    fn cover(number: u16) -> Self {
        Self::new(b'c', number)
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.0).unwrap_or("")
    }
}

/// Where the next song goes.
#[derive(Clone, Copy)]
struct Place {
    /// Counted from 0; the files have one more in their names.
    index: u16,
    /// Songs in the list, deleted ones included. None: there is no list yet.
    listed: Option<u16>,
}

const fn record_at(index: u16) -> u32 {
    (HEADER + index as usize * RECORD) as u32
}

/// Finds a place for a new song. `see` gets every number up to the first one behind
/// the list, with the record of its song, or None if no song has it.
fn look_through<B: Band>(
    band: &mut B,
    mut see: impl FnMut(&mut B, u16, Option<&[u8; RECORD]>),
) -> Result<Place, Outcome> {
    let Some(mut file) = band.open(LIST).map_err(storage)? else {
        see(band, 1, None);
        return Ok(Place {
            index: 0,
            listed: None,
        });
    };
    let place = look_into(band, &mut file, &mut see);
    let closed = band.close(file).map_err(storage);
    let place = place?;
    closed?;
    if place.index >= MOST_SONGS {
        return Err(Outcome::new(Status::TooMany, 0));
    }
    Ok(place)
}

fn look_into<B: Band>(
    band: &mut B,
    file: &mut B::File,
    see: &mut impl FnMut(&mut B, u16, Option<&[u8; RECORD]>),
) -> Result<Place, Outcome> {
    let unreadable = Outcome::new(Status::ListUnreadable, 0);
    let mut header = [0; HEADER];
    if band.read(file, &mut header).map_err(storage)? != HEADER {
        return Err(unreadable);
    }
    let listed = u16::from_le_bytes([header[4], header[5]]);
    let size = u16::from_le_bytes([header[6], header[7]]);
    if header[..4] != MAGIC || usize::from(size) != RECORD || listed > MOST_SONGS {
        return Err(unreadable);
    }
    let mut free = None;
    let mut record = [0; RECORD];
    for index in 0..listed {
        if band.read(file, &mut record).map_err(storage)? != RECORD {
            return Err(unreadable);
        }
        let deleted = record[..4] == [0; 4];
        if deleted {
            free = free.or(Some(index));
        }
        see(band, index + 1, (!deleted).then_some(&record));
    }
    if listed < MOST_SONGS {
        see(band, listed + 1, None);
    }
    Ok(Place {
        index: free.unwrap_or(listed),
        listed: Some(listed),
    })
}

/// Makes the two new files a song of the player. See the top of this file for the
/// order. Answers the number in the names of its files.
fn add_song<B: Band>(band: &mut B, record: &[u8; RECORD], cover: bool) -> Result<u16, Outcome> {
    let place = look_through(band, |_, _, _| {})?;
    let number = place.index + 1;
    let (music, picture) = (Name::music(number), Name::cover(number));
    let mut add = || {
        band.remove(music.as_str())?;
        band.remove(picture.as_str())?;
        band.rename(MUSIC, music.as_str())?;
        if cover {
            band.rename(COVER, picture.as_str())?;
        }
        let mut record = *record;
        record[8..10].copy_from_slice(&number.to_le_bytes());
        enter(band, &record, place)
    };
    let result = add();
    if let Err(error) = result {
        // The last write may have worked although it reported an error. Then the song
        // is in the list, and its files have to stay unless it can be taken out again.
        if withdraw(band, place.index).is_ok() {
            let _ = band.remove(music.as_str());
            let _ = band.remove(picture.as_str());
        }
        let _ = band.remove(NEW_LIST);
        return Err(storage(error));
    }
    Ok(number)
}

/// Makes sure that no song is in the list at this place.
fn withdraw<B: Band>(band: &mut B, index: u16) -> Result<(), i32> {
    let Some(mut file) = band.open(LIST)? else {
        return Ok(());
    };
    let mut hide = || {
        let mut size = [0; 4];
        band.seek(&mut file, record_at(index))?;
        if band.read(&mut file, &mut size)? == 0 || size == [0; 4] {
            return Ok(());
        }
        band.seek(&mut file, record_at(index))?;
        band.write(&mut file, &[0; 4])?;
        band.sync(&mut file)
    };
    let hidden = hide();
    hidden.and(band.close(file))
}

fn enter<B: Band>(band: &mut B, record: &[u8; RECORD], place: Place) -> Result<(), i32> {
    let mut hidden = *record;
    hidden[..4].fill(0);
    let Some(listed) = place.listed else {
        // The first song: the list appears at once, and complete.
        let mut header = [0; HEADER];
        header[..4].copy_from_slice(&MAGIC);
        header[4..6].copy_from_slice(&1u16.to_le_bytes());
        header[6..8].copy_from_slice(&(RECORD as u16).to_le_bytes());
        header[16..16 + NAME_OF_FOLDER.len()].copy_from_slice(NAME_OF_FOLDER);
        let mut file = band.create(NEW_LIST)?;
        let written = band
            .write(&mut file, &header)
            .and_then(|()| band.write(&mut file, &hidden))
            .and_then(|()| band.sync(&mut file));
        written.and(band.close(file))?;
        band.rename(NEW_LIST, LIST)?;
        return show(band, record, place.index, None);
    };
    show(band, record, place.index, Some((&hidden, listed)))
}

/// Writes the record, hidden at first, and then the size that makes it a song.
fn show<B: Band>(
    band: &mut B,
    record: &[u8; RECORD],
    index: u16,
    hidden: Option<(&[u8; RECORD], u16)>,
) -> Result<(), i32> {
    const NOT_THERE: i32 = 2;
    let mut file = band.open(LIST)?.ok_or(NOT_THERE)?;
    let mut write = || {
        if let Some((hidden, listed)) = hidden {
            band.seek(&mut file, record_at(index))?;
            band.write(&mut file, hidden)?;
            band.sync(&mut file)?;
            if index == listed {
                band.seek(&mut file, COUNT_AT)?;
                band.write(&mut file, &(listed + 1).to_le_bytes())?;
                band.sync(&mut file)?;
            }
        }
        band.seek(&mut file, record_at(index))?;
        band.write(&mut file, &record[..4])?;
        band.sync(&mut file)
    };
    let written = write();
    written.and(band.close(file))
}
