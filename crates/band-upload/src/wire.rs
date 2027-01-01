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
//! | Settings | `03` | number | 0 | 0 | |
//! | Headphones | `04` | number | 0 | 0 | |
//! | Playlist | `05` | number | list | 0 | u16: first song |
//! | Begin | `10` | number | again | 0 | u32 checksum, u32 size of the cover, u32 size of the music, u32 checksum of the record |
//! | Data | `11` | tag | 0 | 0 | u32: which piece, then its [`PIECE`] bytes (the last one: fewer) |
//! | Finish | `12` | number | 0 | 0 | u32 checksum |
//! | Cancel | `13` | number | 0 | 0 | u32 checksum |
//! | Delete | `14` | number | how many | 0 | the u32 mark of each song, at most [`MOST_MARKS`] |
//! | Change | `20` | number | which setting | of which list | u32: the new value, see [`Change`] |
//! | Edit | `21` | number | list | 0: take out, 1: add, 2: move | u16: where to, then the u64 key of each song, at most [`MOST_KEYS`] |
//! | Wish | `22` | number | which, see [`Wish`] | 0 | 6 bytes: the address of the headphones |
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
//! - Hello: u8 version, u8 [`EXTRAS`], u16 songs, u32 free KiB for songs, text: version of the player
//! - List: u16 songs in all, u16 first one here, u8 how many, then for each: u32 mark,
//!   u32 milliseconds, u32 bytes, u8 origin (1: sent directly, 0: from a song pack),
//!   text: title, text: artist
//! - Begin, Finish, Cancel, Delete: u32 value (see [`Outcome::value`]), u32 free KiB for songs
//! - Settings, Change: how the player is set now, see [`Settings`]
//! - Headphones, Wish: see [`Link`], then u8 how many, then for each: 6 bytes address, u8 what they
//!   are (1: paired, 2: the last ones, 4: in use), i8 signal in dBm, text: name
//! - Playlist, Edit: u8 list, u16 songs in it, u16 first one here, u8 how many, then the u64 key of each
//! - any of these six that failed: as Begin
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
//! **A key** names a song in a playlist, see [`key`]. Two copies of a song have the same one, and it
//! stays the same when a song pack is built anew. The phone works it out from what List says. A
//! playlist can hold songs that are not on the band at the moment.
//!
//! **Pace** is how many Data messages may be under way. The band lowers it while
//! music plays.

/// The name of the player's module, which is its address.
pub const MODULE: &str = "bandtune";
pub const VERSION: u8 = 1;
/// What else a player understands. 0, as before version 1.1: songs only. 1: its settings,
/// playlists and headphones, too.
pub const EXTRAS: u8 = 1;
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
/// Songs in one Edit message. An answer about a playlist holds no more either.
pub const MOST_KEYS: usize = (MESSAGE - 10) / 8;

/// The playlists. The first one is for the songs that the listener likes.
pub const PLAYLISTS: usize = 4;
/// So many songs fit into one of them.
pub const LISTED: u16 = 256;
/// What can be chosen as quality (the largest SBC bitpool), as music that the headphones get in
/// advance (in milliseconds), and for the sleep timer (in minutes; 0: off).
pub const QUALITIES: [u8; 3] = [31, 39, 53];
pub const RESERVES: [u16; 3] = [0, 500, 1_000];
pub const SLEEPS: [u8; 5] = [0, 15, 30, 60, 90];
/// In order, repeat all, repeat one, shuffle.
pub const ORDERS: u8 = 4;
/// The highest volume that headphones know.
pub const LOUDEST: u8 = 127;

/// A volume as both sides show it.
pub const fn percent(volume: u8) -> u8 {
    let volume = if volume < LOUDEST { volume } else { LOUDEST };
    (volume as u32 * 100).div_ceil(LOUDEST as u32) as u8
}

const HELLO: u8 = 0x01;
const LIST: u8 = 0x02;
const SETTINGS: u8 = 0x03;
const HEADPHONES: u8 = 0x04;
const PLAYLIST: u8 = 0x05;
const BEGIN: u8 = 0x10;
const DATA: u8 = 0x11;
const FINISH: u8 = 0x12;
const CANCEL: u8 = 0x13;
const DELETE: u8 = 0x14;
const CHANGE: u8 = 0x20;
const EDIT: u8 = 0x21;
const WISH: u8 = 0x22;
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
    /// Not possible at the moment; the value is a [`Trouble`].
    NotNow = 10,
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
            10 => Self::NotNow,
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
    Settings,
    Headphones,
    Playlist {
        list: u8,
        from: u16,
    },
    Change(Change),
    Edit {
        list: u8,
        edit: Edit<'a>,
    },
    Wish(Wish),
}

/// The new value of one setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Of the headphones, up to [`LOUDEST`].
    Volume(u8),
    /// One of [`QUALITIES`].
    Quality(u8),
    /// Takes effect with the next connection.
    Joint(bool),
    /// One of [`RESERVES`].
    Reserve(u16),
    /// The play order of a list, less than [`ORDERS`]. List 0 is the library, and the playlists
    /// come after it.
    Order { list: u8, order: u8 },
    /// One of [`SLEEPS`]. The timer starts now.
    Sleep(u8),
}

/// A change of a playlist. Asking again changes nothing more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit<'a> {
    Remove(Keys<'a>),
    /// Puts songs at the end, in this order. Those that are in the list already stay where they
    /// are.
    Add(Keys<'a>),
    /// The song comes to this place, counted from 0, and the others make room.
    Move {
        key: u64,
        to: u16,
    },
}

/// The songs that a message about a playlist names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keys<'a>(&'a [u8]);

impl<'a> Keys<'a> {
    pub fn iter(&self) -> impl ExactSizeIterator<Item = u64> + Clone + use<'a> {
        let (keys, _) = self.0.as_chunks();
        keys.iter().map(|key| u64::from_le_bytes(*key))
    }
}

pub type Address = [u8; 6];

/// What the player is to do with headphones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    Search,
    StopSearch,
    /// Calls these. If the band is not paired with them yet, it pairs first. Nothing happens
    /// while others are connected.
    Connect(Address),
    /// Also ends a call.
    Disconnect,
    /// Calls those of the last attempt, and pairs with them anew.
    PairAgain,
    /// The band is not paired with them any more. Not while they are in use.
    Forget(Address),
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
    /// - [`Status::NotNow`]: see [`Trouble::value`];
    /// - [`Status::Full`] after Edit: how many songs the list holds now;
    /// - otherwise 0.
    pub value: u32,
}

impl Outcome {
    pub const fn new(status: Status, value: u32) -> Self {
        Self { status, value }
    }
}

/// What is wrong on the band.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trouble {
    #[default]
    None,
    /// The headphones did not answer.
    NoAnswer,
    /// The headphones cannot play what this player sends.
    Unfit,
    /// Bluetooth is busy. It may work a moment later.
    Busy,
    /// Another player uses the band's Bluetooth until the band restarts.
    OtherPlayer,
    /// The song cannot be read.
    Song,
    /// This needs headphones that are connected, and that let others set their volume.
    NoHeadphones,
    /// The player is deleting everything.
    Leaving,
    /// The player's own error number, which is negative.
    Code(i32),
}

impl Trouble {
    pub const fn value(self) -> u32 {
        match self {
            Self::None => 0,
            Self::NoAnswer => 1,
            Self::Unfit => 2,
            Self::Busy => 3,
            Self::OtherPlayer => 4,
            Self::Song => 5,
            Self::NoHeadphones => 6,
            Self::Leaving => 7,
            Self::Code(code) => code.cast_unsigned(),
        }
    }

    pub const fn from_value(value: u32) -> Self {
        match value {
            0 => Self::None,
            1 => Self::NoAnswer,
            2 => Self::Unfit,
            3 => Self::Busy,
            4 => Self::OtherPlayer,
            5 => Self::Song,
            6 => Self::NoHeadphones,
            7 => Self::Leaving,
            code => Self::Code(code.cast_signed()),
        }
    }
}

impl From<Trouble> for Outcome {
    fn from(trouble: Trouble) -> Self {
        Self::new(Status::NotNow, trouble.value())
    }
}

/// Where the player is with its headphones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Connection {
    #[default]
    Away = 0,
    Connecting = 1,
    Connected = 2,
    /// The last call came to nothing.
    Failed = 3,
    /// Bluetooth is switched off on the band.
    Off = 4,
}

/// Three bytes: the connection, 1 while the player searches, and a zero. Then the trouble as u32.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Link {
    pub connection: Connection,
    pub searching: bool,
    pub trouble: Trouble,
}

/// How the player is set, in this order: u8 volume (255: not known), u8 quality, u8 joint
/// stereo, u16 reserve, u8 minutes until the music ends (0: never), u8 order of the library and of
/// each playlist, u8 quality and u8 joint stereo that the headphones agreed to (0 and 0: none are
/// connected), u8 list that plays (0: the library), u8 1 while it plays, u64 key of the song (0:
/// none), u8 edition, and the [`Link`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub volume: Option<u8>,
    pub quality: u8,
    pub joint: bool,
    pub reserve: u16,
    /// Minutes that are left. 0: the timer is off.
    pub sleep: u8,
    pub orders: [u8; 1 + PLAYLISTS],
    pub agreed: Option<(u8, bool)>,
    pub queue: u8,
    pub plays: bool,
    pub song: u64,
    /// Another number whenever songs or playlists have changed on the band.
    pub edition: u8,
    pub link: Link,
}

/// Headphones that the band is paired with, or that a search has found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Headset<'a> {
    pub address: Address,
    pub paired: bool,
    /// Play calls these.
    pub last: bool,
    /// They are connected, or being called.
    pub active: bool,
    /// In dBm, if a search has found them. 0: not known.
    pub signal: i8,
    pub name: &'a str,
}

/// The headphones, those that matter most first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Headsets<'a> {
    pub link: Link,
    pub count: u8,
    rest: &'a [u8],
}

/// A part of a playlist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listed<'a> {
    pub list: u8,
    /// Songs in the whole list, those included that are not on the band.
    pub songs: u16,
    pub first: u16,
    pub keys: Keys<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Greeting<'a> {
    pub version: u8,
    /// See [`EXTRAS`].
    pub extras: u8,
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
    /// To Begin, Finish and Cancel, and to a Hello or List that failed.
    Transfer {
        outcome: Outcome,
        free: u32,
    },
    Delete {
        outcome: Outcome,
        free: u32,
    },
    /// To Settings and Change.
    Settings(Settings),
    /// To Headphones and Wish.
    Headphones(Headsets<'a>),
    /// To Playlist and Edit.
    Playlist(Listed<'a>),
    /// To one of these six that failed.
    Refused(Outcome),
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

#[derive(Clone)]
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

    fn u64(&mut self) -> Option<u64> {
        self.take().map(u64::from_le_bytes)
    }

    /// So many keys, all of them.
    fn keys(&mut self, count: u8) -> Option<Keys<'a>> {
        let (keys, rest) = self.0.split_at_checked(usize::from(count) * 8)?;
        self.0 = rest;
        Some(Keys(keys))
    }

    fn link(&mut self) -> Option<Link> {
        let [connection, searching, _] = self.take()?;
        let connection = match connection {
            0 => Connection::Away,
            1 => Connection::Connecting,
            2 => Connection::Connected,
            3 => Connection::Failed,
            4 => Connection::Off,
            _ => return None,
        };
        Some(Link {
            connection,
            searching: searching != 0,
            trouble: Trouble::from_value(self.u32()?),
        })
    }

    fn settings(&mut self) -> Option<Settings> {
        let volume = self.u8()?;
        let [quality, joint] = self.take()?;
        let reserve = self.u16()?;
        let (sleep, orders) = (self.u8()?, self.take()?);
        let [agreed, agreed_joint, queue, plays] = self.take()?;
        Some(Settings {
            volume: (volume <= LOUDEST).then_some(volume),
            quality,
            joint: joint != 0,
            reserve,
            sleep,
            orders,
            agreed: (agreed != 0).then_some((agreed, agreed_joint != 0)),
            queue,
            plays: plays != 0,
            song: self.u64()?,
            edition: self.u8()?,
            link: self.link()?,
        })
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
        Request::Settings => Message::new([SETTINGS, number, 0, 0]),
        Request::Headphones => Message::new([HEADPHONES, number, 0, 0]),
        Request::Playlist { list, from } => {
            Message::new([PLAYLIST, number, list, 0]).with(&from.to_le_bytes())
        }
        Request::Change(change) => {
            let (what, list, value) = match change {
                Change::Volume(volume) => (1, 0, volume.into()),
                Change::Quality(quality) => (2, 0, quality.into()),
                Change::Joint(on) => (3, 0, on.into()),
                Change::Reserve(reserve) => (4, 0, reserve.into()),
                Change::Order { list, order } => (5, list, order.into()),
                Change::Sleep(minutes) => (6, 0, minutes.into()),
            };
            Message::new([CHANGE, number, what, list]).with_u32(value)
        }
        Request::Edit { list, edit } => match edit {
            Edit::Remove(keys) => edit_list(number, list, false, keys.iter()),
            Edit::Add(keys) => edit_list(number, list, true, keys.iter()),
            Edit::Move { key, to } => Message::new([EDIT, number, list, 2])
                .with(&to.to_le_bytes())
                .with(&key.to_le_bytes()),
        },
        Request::Wish(wish) => {
            let (what, address) = match wish {
                Wish::Search => (1, [0; 6]),
                Wish::StopSearch => (2, [0; 6]),
                Wish::Connect(address) => (3, address),
                Wish::Disconnect => (4, [0; 6]),
                Wish::PairAgain => (5, [0; 6]),
                Wish::Forget(address) => (6, address),
            };
            Message::new([WISH, number, what, 0]).with(&address)
        }
    }
}

/// Adds these songs to a playlist or takes them out, at most [`MOST_KEYS`]; the rest is left out.
pub fn edit_list(number: u8, list: u8, add: bool, keys: impl Iterator<Item = u64>) -> Message {
    let message = Message::new([EDIT, number, list, u8::from(add)]).with(&[0; 2]);
    keys.take(MOST_KEYS)
        .fold(message, |message, key| message.with(&key.to_le_bytes()))
}

/// What names a song in the playlists, as `band_player_core::lists::key` has it from the song's
/// record: FNV-1a over the size, the length and the two names, each of them in 96 bytes.
pub fn key(entry: &Entry) -> u64 {
    const NAME: usize = 96;
    let names = [entry.title, entry.artist].into_iter().flat_map(|name| {
        let name = shorten(name, NAME).as_bytes();
        name.iter()
            .copied()
            .chain(core::iter::repeat_n(0, NAME - name.len()))
    });
    let numbers = [entry.bytes, entry.length_ms].into_iter();
    let bytes = numbers.flat_map(u32::to_le_bytes).chain(names);
    let hash = bytes.fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    });
    hash.max(1)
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
            let [version, extras] = reader.take()?;
            Answer::Hello(Greeting {
                version,
                extras,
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
        _ if ![SETTINGS, HEADPHONES, PLAYLIST, CHANGE, EDIT, WISH].contains(&(kind ^ ANSWER)) => {
            return None;
        }
        _ if status != Status::Done => Answer::Refused(Outcome::new(status, reader.u32()?)),
        _ if [SETTINGS, CHANGE].contains(&(kind ^ ANSWER)) => Answer::Settings(reader.settings()?),
        _ if [PLAYLIST, EDIT].contains(&(kind ^ ANSWER)) => {
            let (list, songs, first) = (reader.u8()?, reader.u16()?, reader.u16()?);
            let count = reader.u8()?;
            Answer::Playlist(Listed {
                list,
                songs,
                first,
                keys: reader.keys(count)?,
            })
        }
        _ => {
            let (link, count) = (reader.link()?, reader.u8()?);
            let headsets = Headsets {
                link,
                count,
                rest: reader.0,
            };
            if headsets.iter().count() != usize::from(count) {
                return None;
            }
            Answer::Headphones(headsets)
        }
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

impl<'a> Headsets<'a> {
    pub fn iter(&self) -> impl Iterator<Item = Headset<'a>> + use<'a> {
        let mut reader = Reader(self.rest);
        (0..self.count).map_while(move |_| {
            let address = reader.take()?;
            let [what, signal] = reader.take()?;
            Some(Headset {
                address,
                paired: what & 1 != 0,
                last: what & 2 != 0,
                active: what & 4 != 0,
                signal: signal.cast_signed(),
                name: reader.text()?,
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
        SETTINGS => Request::Settings,
        HEADPHONES => Request::Headphones,
        PLAYLIST if usize::from(low) < PLAYLISTS => Request::Playlist {
            list: low,
            from: reader.u16()?,
        },
        CHANGE => Request::Change(read_change(low, high, reader.u32()?)?),
        EDIT if usize::from(low) < PLAYLISTS => {
            let to = reader.u16()?;
            let edit = match high {
                0 | 1 => {
                    let count = (reader.0.len() / 8).min(MOST_KEYS) as u8;
                    let keys = reader.keys(count)?;
                    if high == 0 {
                        Edit::Remove(keys)
                    } else {
                        Edit::Add(keys)
                    }
                }
                2 => Edit::Move {
                    key: reader.u64()?,
                    to,
                },
                _ => return None,
            };
            Request::Edit { list: low, edit }
        }
        WISH => {
            let address = reader.take()?;
            Request::Wish(match low {
                1 => Wish::Search,
                2 => Wish::StopSearch,
                3 => Wish::Connect(address),
                4 => Wish::Disconnect,
                5 => Wish::PairAgain,
                6 => Wish::Forget(address),
                _ => return None,
            })
        }
        _ => return None,
    };
    Some((number, request))
}

/// None for a value that no player has.
fn read_change(what: u8, list: u8, value: u32) -> Option<Change> {
    let small = u8::try_from(value).ok();
    Some(match what {
        1 => Change::Volume(small.filter(|volume| *volume <= LOUDEST)?),
        2 => Change::Quality(small.filter(|quality| QUALITIES.contains(quality))?),
        3 => Change::Joint(value != 0),
        4 => {
            let reserve = u16::try_from(value).ok();
            Change::Reserve(reserve.filter(|reserve| RESERVES.contains(reserve))?)
        }
        5 if usize::from(list) <= PLAYLISTS => Change::Order {
            list,
            order: small.filter(|order| *order < ORDERS)?,
        },
        6 => Change::Sleep(small.filter(|minutes| SLEEPS.contains(minutes))?),
        _ => return None,
    })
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
        .with(&[greeting.version, greeting.extras])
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

impl Message {
    fn with_link(self, link: &Link) -> Self {
        self.with(&[link.connection as u8, u8::from(link.searching), 0])
            .with_u32(link.trouble.value())
    }
}

/// The first bytes of an answer to this request that went well.
fn done(to: &[u8], pace: u8) -> Message {
    let kind = to.first().copied().unwrap_or(0) | ANSWER;
    let number = to.get(1).copied().unwrap_or(0);
    Message::new([kind, number, Status::Done as u8, pace])
}

/// To Settings and Change. `to` is the request.
pub fn settings(to: &[u8], pace: u8, now: &Settings) -> Message {
    let (agreed, agreed_joint) = now.agreed.unwrap_or_default();
    done(to, pace)
        .with(&[now.volume.unwrap_or(u8::MAX), now.quality])
        .with(&[u8::from(now.joint)])
        .with(&now.reserve.to_le_bytes())
        .with(&[now.sleep])
        .with(&now.orders)
        .with(&[agreed, u8::from(agreed_joint)])
        .with(&[now.queue, u8::from(now.plays)])
        .with(&now.song.to_le_bytes())
        .with(&[now.edition])
        .with_link(&now.link)
}

/// To Headphones and Wish, to be filled with [`HeadsetsMessage::add`]. `to` is the request.
pub struct HeadsetsMessage(Message);

/// The bytes of a [`Link`], and where the message says how many headphones it holds.
const LINK: usize = 7;
const HEADSETS_AT: usize = 4 + LINK;

impl HeadsetsMessage {
    pub fn new(to: &[u8], pace: u8) -> Self {
        Self(done(to, pace).with_link(&Link::default()).with(&[0]))
    }

    /// False: the message is full.
    pub fn add(&mut self, headset: &Headset) -> bool {
        // Longer names are rare, and with them everybody still finds room.
        let name = shorten(headset.name, 30);
        let what =
            u8::from(headset.paired) | u8::from(headset.last) << 1 | u8::from(headset.active) << 2;
        let start = self.0.len;
        let fits = self.0.add(&headset.address)
            && self
                .0
                .add(&[what, headset.signal.cast_unsigned(), name.len() as u8])
            && self.0.add(name.as_bytes());
        if fits {
            self.0.bytes[HEADSETS_AT] += 1;
        } else {
            self.0.len = start;
        }
        fits
    }

    pub fn finish(mut self, link: &Link) -> Message {
        let end = core::mem::replace(&mut self.0.len, HEADSETS_AT - LINK);
        self.0 = self.0.with_link(link);
        self.0.len = end;
        self.0
    }
}

/// To Playlist and Edit: the songs from `first` on, as many as fit. `to` is the request.
pub fn playlist(to: &[u8], pace: u8, list: u8, keys: &[u64], first: u16) -> Message {
    let here = keys.get(usize::from(first)..).unwrap_or(&[]);
    let here = here.get(..MOST_KEYS).unwrap_or(here);
    let message = done(to, pace)
        .with(&[list])
        .with(&(keys.len() as u16).to_le_bytes())
        .with(&first.to_le_bytes())
        .with(&[here.len() as u8]);
    here.iter()
        .fold(message, |message, key| message.with(&key.to_le_bytes()))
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
