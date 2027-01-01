//! What the AstroBox plugin and the player on the band say to each other.
//!
//! Each message is one CanopusConnect message: at most [`MESSAGE`] bytes, never
//! torn, and acknowledged once the player has dealt with it. Several can be under
//! way at once; AstroBox may then swap neighbours. Numbers are little endian.
//!
//! | From the phone | byte 0 | 1 | 2 | 3 | then |
//! |---|---|---|---|---|---|
//! | Hello | `01` | number | version | 0 | |
//! | List | `02` | number | u16: first song | | |
//! | Begin | `10` | number | again | 0 | u32 checksum, u32 size of the cover, u32 size of the music, u32 checksum of the record |
//! | Data | `11` | tag | 0 | 0 | u32: which piece, then its [`PIECE`] bytes (the last one: fewer) |
//! | Finish | `12` | number | 0 | 0 | u32 checksum |
//! | Cancel | `13` | number | 0 | 0 | u32 checksum |
//! | Delete | `14` | number | how many | 0 | the u32 mark of each song, at most [`MOST_MARKS`] |
//!
//! | From the band | byte 0 | 1 | 2 | 3 | then |
//! |---|---|---|---|---|---|
//! | Answer | request + `80` | its number | status | pace | see below |
//! | Pace | `C0` | tag | 0 | pace | |
//! | Trouble | `C1` | tag | status | pace | u32: see [`Outcome::value`] |
//!
//! Data is only acknowledged, never answered. All other requests get one answer.
//! Asking again is always harmless, so the phone repeats what got no answer.
//!
//! - Hello: u8 version, u8 zero, u16 songs, u32 free KiB for songs, text: version of the player
//! - List: u16 songs in all, u16 first one here, u8 how many, then for each: u32 mark,
//!   u32 milliseconds, u32 bytes, u8 origin (1: sent directly, 0: from a song pack),
//!   text: title, text: artist
//! - Begin, Finish, Cancel, Delete: u32 value (see [`Outcome::value`]), u32 free KiB for songs
//!
//! A text is one byte with its length, then that many bytes of UTF-8.
//!
//! **A song is one stream**: its 512-byte record as the player keeps it, the cover,
//! the music. The cover and the music begin at multiples of [`BLOCK`], with zeros in
//! between, so that the band writes whole blocks. The checksum is the CRC-32 of the
//! whole stream; together with the sizes it also names the transfer, and its lowest
//! byte is the tag of the Data messages. So the same song goes on where it stopped,
//! even after AstroBox was closed.
//!
//! **Again** is 1 if this phone has asked to finish this very song before and does not
//! know what became of it. Then the band looks whether it has the song already. The
//! checksum of the record, which the phone sends with the number 1 in it, tells.
//!
//! **A mark** names a song for Delete, see [`mark`]. The phone only hands back what it got
//! with List. Two copies of a song have different marks, and a song never gets the mark
//! of another one, so a mark that no song has any more counts as done.
//!
//! **Pace** is how many Data messages may be under way. The band lowers it while
//! music plays.

/// The name of the player's module, which is its address.
pub const MODULE: &str = "bandtune";
pub const VERSION: u8 = 1;
/// The longest message that CanopusConnect carries.
pub const MESSAGE: usize = 480;
/// Bytes of the song in one Data message.
pub const PIECE: usize = MESSAGE - 8;
/// Parts of the stream begin at multiples of this, and the band writes so much at once.
pub const BLOCK: usize = 4096;
/// The record of a song as `band_player_core::library` describes it.
pub const RECORD: usize = 512;
/// More than a band can hold, and far from any overflow.
pub const LARGEST_MUSIC: u32 = 512 << 20;
pub const LARGEST_COVER: u32 = 1 << 20;
/// Songs in one Delete message.
pub const MOST_MARKS: usize = (MESSAGE - 4) / 4;

const HELLO: u8 = 0x01;
const LIST: u8 = 0x02;
const BEGIN: u8 = 0x10;
const DATA: u8 = 0x11;
const FINISH: u8 = 0x12;
const CANCEL: u8 = 0x13;
const DELETE: u8 = 0x14;
const ANSWER: u8 = 0x80;
const PACE: u8 = 0xC0;
const TROUBLE: u8 = 0xC1;

/// One byte in every answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Status {
    Done = 0,
    /// Not a request that this version understands.
    NotUnderstood = 1,
    /// The storage has no room for this song.
    Full = 2,
    /// Pieces are missing.
    Incomplete = 3,
    /// Everything arrived, but the checksum is wrong.
    Damaged = 4,
    /// The band could not read or write a file.
    Storage = 5,
    /// The band knows nothing of this transfer; it has to begin again.
    Unknown = 6,
    /// 999 songs are there.
    TooMany = 7,
    /// The list of songs on the band cannot be read. Nothing was changed.
    ListUnreadable = 8,
    /// The player could not play this song.
    NotPlayable = 9,
}

impl Status {
    fn from(byte: u8) -> Option<Self> {
        Some(match byte {
            0 => Self::Done,
            1 => Self::NotUnderstood,
            2 => Self::Full,
            3 => Self::Incomplete,
            4 => Self::Damaged,
            5 => Self::Storage,
            6 => Self::Unknown,
            7 => Self::TooMany,
            8 => Self::ListUnreadable,
            9 => Self::NotPlayable,
            _ => return None,
        })
    }
}

/// The sizes of a song, which say where its parts are in the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// 0: there is no cover.
    pub cover: u32,
    pub music: u32,
}

impl Plan {
    pub const COVER_AT: u32 = BLOCK as u32;

    pub const fn sensible(&self) -> bool {
        self.music != 0 && self.music <= LARGEST_MUSIC && self.cover <= LARGEST_COVER
    }

    pub const fn music_at(&self) -> u32 {
        Self::COVER_AT + self.cover.next_multiple_of(BLOCK as u32)
    }

    /// The length of the whole stream.
    pub const fn total(&self) -> u32 {
        self.music_at() + self.music
    }

    pub const fn pieces(&self) -> u32 {
        self.total().div_ceil(PIECE as u32)
    }

    /// Where a piece begins, and how long it is; 0 for one behind the end.
    pub const fn piece(&self, number: u32) -> (u32, usize) {
        if number >= self.pieces() {
            return (self.total(), 0);
        }
        let at = number * PIECE as u32;
        let rest = (self.total() - at) as usize;
        (at, if rest < PIECE { rest } else { PIECE })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request<'a> {
    Hello {
        version: u8,
    },
    List {
        from: u16,
    },
    Begin {
        sum: u32,
        plan: Plan,
        song: u32,
        again: bool,
    },
    Data {
        piece: u32,
        bytes: &'a [u8],
    },
    Finish {
        sum: u32,
    },
    Cancel {
        sum: u32,
    },
    Delete {
        marks: Marks<'a>,
    },
}

/// The songs that a Delete message is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marks<'a>(&'a [u8]);

impl<'a> Marks<'a> {
    pub fn iter(&self) -> impl ExactSizeIterator<Item = u32> + Clone + use<'a> {
        let (marks, _) = self.0.as_chunks();
        marks.iter().map(|mark| u32::from_le_bytes(*mark))
    }
}

/// What the band says about a transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub status: Status,
    /// - [`Status::Done`] after Begin, and [`Status::Incomplete`]: the first piece
    ///   that is still missing;
    /// - [`Status::Done`] after Finish: the song's number in the player's own folder;
    /// - [`Status::Done`] after Delete: how many of these songs are still there. The player
    ///   has to let go of one that plays, and it deletes for a moment at a time, so that the
    ///   band is not busy with it for seconds. So ask again soon, for the same songs;
    /// - [`Status::Storage`]: the band's error number;
    /// - otherwise 0.
    pub value: u32,
}

impl Outcome {
    pub const fn new(status: Status, value: u32) -> Self {
        Self { status, value }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Greeting<'a> {
    pub version: u8,
    pub songs: u16,
    /// What songs may still take, in KiB.
    pub free: u32,
    pub player: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    /// Names the song for Delete.
    pub mark: u32,
    pub length_ms: u32,
    pub bytes: u32,
    /// Sent directly, as opposed to a song from a pack.
    pub own: bool,
    pub title: &'a str,
    pub artist: &'a str,
}

/// A part of the list of songs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entries<'a> {
    pub songs: u16,
    pub first: u16,
    pub count: u8,
    rest: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer<'a> {
    Hello(Greeting<'a>),
    List(Entries<'a>),
    /// To Begin, Finish and Cancel, and to anything but Delete that failed.
    Transfer {
        outcome: Outcome,
        free: u32,
    },
    Delete {
        outcome: Outcome,
        free: u32,
    },
}

/// What comes from the band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News<'a> {
    Answer {
        number: u8,
        pace: u8,
        answer: Answer<'a>,
    },
    Pace {
        tag: u8,
        pace: u8,
    },
    Trouble {
        tag: u8,
        pace: u8,
        outcome: Outcome,
    },
}

/// A message that is being put together.
#[derive(Clone, Copy)]
pub struct Message {
    bytes: [u8; MESSAGE],
    len: usize,
}

impl Message {
    const fn new(head: [u8; 4]) -> Self {
        let mut bytes = [0; MESSAGE];
        let mut i = 0;
        while i < 4 {
            bytes[i] = head[i];
            i += 1;
        }
        Self { bytes, len: 4 }
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    /// Adds nothing and answers false if there is no room.
    fn add(&mut self, bytes: &[u8]) -> bool {
        let end = self.len + bytes.len();
        let Some(room) = self.bytes.get_mut(self.len..end) else {
            return false;
        };
        room.copy_from_slice(bytes);
        self.len = end;
        true
    }

    fn with(mut self, bytes: &[u8]) -> Self {
        self.add(bytes);
        self
    }

    fn with_u32(self, value: u32) -> Self {
        self.with(&value.to_le_bytes())
    }

    /// As much of the text as `most` bytes hold, without cutting a character.
    fn with_text(self, text: &str, most: usize) -> Self {
        let text = shorten(text, most.min(255));
        self.with(&[text.len() as u8]).with(text.as_bytes())
    }
}

fn shorten(text: &str, most: usize) -> &str {
    let mut len = text.len().min(most);
    while !text.is_char_boundary(len) {
        len -= 1;
    }
    &text[..len]
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (taken, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*taken)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|[byte]| byte)
    }

    fn u16(&mut self) -> Option<u16> {
        self.take().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn text(&mut self) -> Option<&'a str> {
        let len = usize::from(self.u8()?);
        let (text, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        core::str::from_utf8(text).ok()
    }
}

// ---- the phone's side ----

/// `number` comes back in the answer; for Data it is the tag, see [`tag`].
pub fn request(number: u8, request: &Request) -> Message {
    match *request {
        Request::Hello { version } => Message::new([HELLO, number, version, 0]),
        Request::List { from } => {
            let [low, high] = from.to_le_bytes();
            Message::new([LIST, number, low, high])
        }
        Request::Begin {
            sum,
            plan,
            song,
            again,
        } => Message::new([BEGIN, number, u8::from(again), 0])
            .with_u32(sum)
            .with_u32(plan.cover)
            .with_u32(plan.music)
            .with_u32(song),
        Request::Data { piece, bytes } => Message::new([DATA, number, 0, 0])
            .with_u32(piece)
            .with(bytes),
        Request::Finish { sum } => Message::new([FINISH, number, 0, 0]).with_u32(sum),
        Request::Cancel { sum } => Message::new([CANCEL, number, 0, 0]).with_u32(sum),
        Request::Delete { marks } => delete(number, marks.iter()),
    }
}

/// What names a song for Delete: the CRC-32 of its record as it is on the band, which holds
/// the song's number, and of the name of its folder. That is `own` for the player's own
/// one, and the number of the watch face for a pack.
pub fn mark(record: &[u8; RECORD], folder: &str) -> u32 {
    let mut sum = Checksum::START;
    sum.add(record);
    sum.add(folder.as_bytes());
    sum.value()
}

/// Asks the band to delete these songs, at most [`MOST_MARKS`]; the rest is left out.
pub fn delete(number: u8, marks: impl Iterator<Item = u32>) -> Message {
    let mut message = Message::new([DELETE, number, 0, 0]);
    for mark in marks.take(MOST_MARKS) {
        message = message.with_u32(mark);
        message.bytes[2] += 1;
    }
    message
}

/// Goes into the Data messages of the transfer with this checksum.
pub const fn tag(sum: u32) -> u8 {
    sum as u8
}

pub fn read_news(message: &[u8]) -> Option<News<'_>> {
    let mut reader = Reader(message);
    let [kind, number, status, pace] = reader.take()?;
    let status = Status::from(status)?;
    let answer = match kind {
        PACE => return Some(News::Pace { tag: number, pace }),
        TROUBLE => {
            let outcome = Outcome::new(status, reader.u32()?);
            return Some(News::Trouble {
                tag: number,
                pace,
                outcome,
            });
        }
        _ if kind == HELLO | ANSWER && status == Status::Done => {
            let [version, _] = reader.take()?;
            Answer::Hello(Greeting {
                version,
                songs: reader.u16()?,
                free: reader.u32()?,
                player: reader.text()?,
            })
        }
        _ if kind == LIST | ANSWER && status == Status::Done => {
            let entries = Entries {
                songs: reader.u16()?,
                first: reader.u16()?,
                count: reader.u8()?,
                rest: reader.0,
            };
            if entries.iter().count() != usize::from(entries.count) {
                return None;
            }
            Answer::List(entries)
        }
        _ if kind == DELETE | ANSWER => Answer::Delete {
            outcome: Outcome::new(status, reader.u32()?),
            free: reader.u32()?,
        },
        _ if [HELLO, LIST, BEGIN, FINISH, CANCEL].contains(&(kind ^ ANSWER)) => Answer::Transfer {
            outcome: Outcome::new(status, reader.u32()?),
            free: reader.u32()?,
        },
        _ => return None,
    };
    Some(News::Answer {
        number,
        pace,
        answer,
    })
}

impl<'a> Entries<'a> {
    pub fn iter(&self) -> impl Iterator<Item = Entry<'a>> + use<'a> {
        let mut reader = Reader(self.rest);
        (0..self.count).map_while(move |_| {
            Some(Entry {
                mark: reader.u32()?,
                length_ms: reader.u32()?,
                bytes: reader.u32()?,
                own: reader.u8()? == 1,
                title: reader.text()?,
                artist: reader.text()?,
            })
        })
    }
}

// ---- the band's side ----

/// The request and its number or tag. None: nobody knows what this is.
pub fn read_request(message: &[u8]) -> Option<(u8, Request<'_>)> {
    let mut reader = Reader(message);
    let [kind, number, low, high] = reader.take()?;
    let request = match kind {
        HELLO => Request::Hello { version: low },
        LIST => Request::List {
            from: u16::from_le_bytes([low, high]),
        },
        BEGIN => Request::Begin {
            sum: reader.u32()?,
            plan: Plan {
                cover: reader.u32()?,
                music: reader.u32()?,
            },
            song: reader.u32()?,
            again: low == 1,
        },
        DATA => Request::Data {
            piece: reader.u32()?,
            bytes: reader.0,
        },
        FINISH => Request::Finish { sum: reader.u32()? },
        CANCEL => Request::Cancel { sum: reader.u32()? },
        DELETE => Request::Delete {
            marks: Marks(reader.0.get(..usize::from(low) * 4)?),
        },
        _ => return None,
    };
    Some((number, request))
}

/// To Begin, Finish, Cancel and Delete, and to anything that failed. `to` is the request.
pub fn answer(to: &[u8], pace: u8, outcome: Outcome, free: u32) -> Message {
    let kind = to.first().copied().unwrap_or(0) | ANSWER;
    let number = to.get(1).copied().unwrap_or(0);
    Message::new([kind, number, outcome.status as u8, pace])
        .with_u32(outcome.value)
        .with_u32(free)
}

pub fn greeting(number: u8, pace: u8, greeting: &Greeting) -> Message {
    Message::new([HELLO | ANSWER, number, Status::Done as u8, pace])
        .with(&[greeting.version, 0])
        .with(&greeting.songs.to_le_bytes())
        .with_u32(greeting.free)
        .with_text(greeting.player, 32)
}

/// A part of the list, to be filled with [`EntriesMessage::add`].
pub struct EntriesMessage(Message);

/// Where a list message says how many songs there are, and how many it holds.
const SONGS_AT: usize = 4;
const COUNT_AT: usize = 8;

impl EntriesMessage {
    pub fn new(number: u8, pace: u8, first: u16) -> Self {
        Self(
            Message::new([LIST | ANSWER, number, Status::Done as u8, pace])
                .with(&[0, 0])
                .with(&first.to_le_bytes())
                .with(&[0]),
        )
    }

    /// False: the message is full, and the entry belongs into the next one.
    pub fn add(&mut self, entry: &Entry) -> bool {
        // The player keeps 95 bytes at most, so one entry always fits.
        let (title, artist) = (shorten(entry.title, 96), shorten(entry.artist, 96));
        let start = self.0.len;
        let fits = self.0.add(&entry.mark.to_le_bytes())
            && self.0.add(&entry.length_ms.to_le_bytes())
            && self.0.add(&entry.bytes.to_le_bytes())
            && self.0.add(&[u8::from(entry.own), title.len() as u8])
            && self.0.add(title.as_bytes())
            && self.0.add(&[artist.len() as u8])
            && self.0.add(artist.as_bytes());
        if fits && self.0.bytes[COUNT_AT] < u8::MAX {
            self.0.bytes[COUNT_AT] += 1;
            true
        } else {
            self.0.len = start;
            false
        }
    }

    /// `songs`: how many there are in all.
    pub fn finish(mut self, songs: u16) -> Message {
        self.0.bytes[SONGS_AT..COUNT_AT - 2].copy_from_slice(&songs.to_le_bytes());
        self.0
    }
}

pub fn pace(tag: u8, pace: u8) -> Message {
    Message::new([PACE, tag, Status::Done as u8, pace])
}

pub fn trouble(tag: u8, pace: u8, outcome: Outcome) -> Message {
    Message::new([TROUBLE, tag, outcome.status as u8, pace]).with_u32(outcome.value)
}

// ---- the checksum ----

/// CRC-32 as in zip and png files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checksum(u32);

const TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut value = i as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 != 0 {
                value >> 1 ^ 0xEDB8_8320
            } else {
                value >> 1
            };
            bit += 1;
        }
        table[i] = value;
        i += 1;
    }
    table
};

impl Checksum {
    pub const START: Self = Self(!0);

    pub fn of(bytes: &[u8]) -> u32 {
        let mut sum = Self::START;
        sum.add(bytes);
        sum.value()
    }

    pub fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = self.0 >> 8 ^ TABLE[usize::from(self.0 as u8 ^ byte)];
        }
    }

    pub const fn value(self) -> u32 {
        !self.0
    }
}
