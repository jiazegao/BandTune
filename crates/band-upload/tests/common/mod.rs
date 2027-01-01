//! A band for tests: files that can lose power or fail at any moment.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use band_player_core::library;
use band_upload::receiver::{Band, FULL_PACE, WINDOW, Window};
use band_upload::remote::Remote;
use band_upload::wire::{
    self, Address, BLOCK, Change, Checksum, Connection, Edit, Entry, Headset, LISTED, Link, Marks,
    News, Outcome, PIECE, PLAYLISTS, Plan, RECORD, Request, Settings, Status, Trouble, Wish,
};

/// What a file holds, and what of it would survive a power cut.
#[derive(Clone, Default, Debug)]
pub struct Content {
    pub now: Vec<u8>,
    pub safe: Vec<u8>,
}

pub type Shared = Rc<RefCell<Content>>;
pub type Files = BTreeMap<String, Shared>;

pub struct Handle {
    file: Shared,
    at: usize,
}

pub struct FakeBand {
    pub files: Files,
    pub free: u64,
    /// Changing steps so far.
    pub steps: usize,
    /// Before this step the power goes: nothing happens any more.
    pub cut: Option<usize>,
    /// The step that was cut off is a write: half of its bytes got through.
    pub torn: bool,
    /// This step fails, once.
    pub fail: Option<usize>,
    /// The failing step does its work all the same.
    pub fail_late: bool,
    pub said: Vec<Vec<u8>>,
    pub deaf: bool,
    pub pace: u8,
    pub windows: usize,
    pub open: usize,
    pub packs: Vec<Song>,
    /// The player has these songs open; it closes one each time it is asked to delete it.
    pub playing: Vec<u32>,
    /// The most songs that it deletes at a time.
    pub portion: usize,
    /// What covers begin with here, if not with what the phone sends.
    pub cover_head: Option<[u8; 4]>,
    pub player: FakePlayer,
}

/// Settings, playlists and headphones.
#[derive(Clone)]
pub struct FakePlayer {
    pub settings: Settings,
    pub lists: [Vec<u64>; PLAYLISTS],
    pub headsets: Vec<FakeHeadset>,
    /// Every request is refused with this.
    pub refuses: Option<Outcome>,
    /// So many more looks at the connection until a call is over.
    pub rings: u32,
    /// Changes that were carried out, those included that changed nothing.
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeHeadset {
    pub address: Address,
    pub name: String,
    pub paired: bool,
    pub last: bool,
    pub active: bool,
    /// 0 until a search finds them.
    pub signal: i8,
    /// Out of reach they answer neither a call nor a search.
    pub near: bool,
}

impl FakeHeadset {
    pub fn new(last_byte: u8, name: &str, paired: bool) -> Self {
        Self {
            address: [1, 2, 3, 4, 5, last_byte],
            name: name.into(),
            paired,
            last: false,
            active: false,
            signal: 0,
            near: true,
        }
    }
}

impl Default for FakePlayer {
    fn default() -> Self {
        Self {
            settings: Settings {
                quality: 53,
                ..Settings::default()
            },
            lists: Default::default(),
            headsets: Vec::new(),
            refuses: None,
            rings: 0,
            changes: Vec::new(),
        }
    }
}

impl FakePlayer {
    /// A call goes on with every look.
    fn ring(&mut self) {
        let link = &mut self.settings.link;
        if link.connection != Connection::Connecting {
            return;
        }
        if self.rings != 0 {
            self.rings -= 1;
            return;
        }
        let called = self.headsets.iter().position(|one| one.active).unwrap();
        if self.headsets[called].near {
            for (at, one) in self.headsets.iter_mut().enumerate() {
                one.last = at == called;
            }
            self.headsets[called].paired = true;
            (link.connection, link.trouble) = (Connection::Connected, Trouble::None);
            self.settings.volume = Some(64);
            self.settings.agreed = Some((self.settings.quality, self.settings.joint));
        } else {
            self.headsets[called].active = false;
            (link.connection, link.trouble) = (Connection::Failed, Trouble::NoAnswer);
        }
    }

    fn call(&mut self, address: Address) {
        let link = &mut self.settings.link;
        if [Connection::Connecting, Connection::Connected].contains(&link.connection) {
            return;
        }
        for one in &mut self.headsets {
            one.active = one.address == address;
        }
        (link.connection, link.searching) = (Connection::Connecting, false);
    }
}

impl Remote for FakeBand {
    fn settings(&mut self) -> Result<Settings, Outcome> {
        self.player.refuses.map_or(Ok(()), Err)?;
        self.player.ring();
        Ok(self.player.settings)
    }

    fn change(&mut self, change: Change) -> Result<(), Outcome> {
        let player = &mut self.player;
        player.refuses.map_or(Ok(()), Err)?;
        let settings = &mut player.settings;
        match change {
            Change::Volume(wanted) => match &mut settings.volume {
                Some(volume) => *volume = wanted,
                None => return Err(Trouble::NoHeadphones.into()),
            },
            Change::Quality(quality) => {
                settings.quality = quality;
                settings.agreed = settings.agreed.map(|(_, joint)| (quality, joint));
            }
            Change::Joint(on) => settings.joint = on,
            Change::Reserve(reserve) => settings.reserve = reserve,
            Change::Order { list, order } => settings.orders[usize::from(list)] = order,
            Change::Sleep(minutes) => settings.sleep = minutes,
        }
        player.changes.push(change);
        Ok(())
    }

    fn headphones(&mut self, see: &mut dyn FnMut(&Headset)) -> Result<Link, Outcome> {
        self.player.refuses.map_or(Ok(()), Err)?;
        self.player.ring();
        for one in &self.player.headsets {
            if one.paired || one.signal != 0 || one.active {
                see(&Headset {
                    address: one.address,
                    paired: one.paired,
                    last: one.last,
                    active: one.active,
                    signal: one.signal,
                    name: &one.name,
                });
            }
        }
        Ok(self.player.settings.link)
    }

    fn wish(&mut self, wish: Wish) -> Result<(), Outcome> {
        let player = &mut self.player;
        player.refuses.map_or(Ok(()), Err)?;
        match wish {
            Wish::Search => {
                player.settings.link.searching = true;
                for (place, one) in (0..).zip(&mut player.headsets) {
                    one.signal = if one.near { -40 - place } else { 0 };
                }
            }
            Wish::StopSearch => player.settings.link.searching = false,
            Wish::Connect(address) => player.call(address),
            Wish::Disconnect => {
                player
                    .headsets
                    .iter_mut()
                    .for_each(|one| one.active = false);
                player.settings.link.connection = Connection::Away;
                (player.settings.volume, player.settings.agreed) = (None, None);
            }
            Wish::PairAgain => {
                let last = player.headsets.iter().find(|one| one.last);
                if let Some(address) = last.map(|one| one.address) {
                    player.call(address);
                }
            }
            Wish::Forget(address) => {
                let one = player
                    .headsets
                    .iter_mut()
                    .find(|one| one.address == address);
                if let Some(one) = one {
                    if one.active {
                        return Err(Trouble::Busy.into());
                    }
                    (one.paired, one.last) = (false, false);
                }
            }
        }
        Ok(())
    }

    fn playlist(&mut self, list: u8) -> Result<&[u64], Outcome> {
        self.player.refuses.map_or(Ok(()), Err)?;
        Ok(&self.player.lists[usize::from(list)])
    }

    fn edit(&mut self, list: u8, edit: Edit) -> Result<(), Outcome> {
        self.player.refuses.map_or(Ok(()), Err)?;
        let keys = &mut self.player.lists[usize::from(list)];
        match edit {
            Edit::Remove(gone) => keys.retain(|key| !gone.iter().any(|one| one == *key)),
            Edit::Add(new) => {
                for key in new.iter() {
                    if keys.contains(&key) {
                        continue;
                    }
                    if keys.len() == usize::from(LISTED) {
                        return Err(Outcome::new(Status::Full, LISTED.into()));
                    }
                    keys.push(key);
                }
            }
            Edit::Move { key, to } => {
                if let Some(at) = keys.iter().position(|one| *one == key) {
                    keys.remove(at);
                    keys.insert(usize::from(to).min(keys.len()), key);
                }
            }
        }
        self.player.settings.edition = self.player.settings.edition.wrapping_add(1);
        Ok(())
    }
}

impl Default for FakeBand {
    fn default() -> Self {
        Self {
            files: Files::new(),
            free: 100 << 20,
            steps: 0,
            cut: None,
            torn: false,
            fail: None,
            fail_late: false,
            said: Vec::new(),
            deaf: false,
            pace: FULL_PACE,
            windows: 0,
            open: 0,
            packs: Vec::new(),
            playing: Vec::new(),
            portion: usize::MAX,
            cover_head: None,
            player: FakePlayer::default(),
        }
    }
}

const IO: i32 = -5;

impl FakeBand {
    pub fn dead(&self) -> bool {
        self.cut.is_some_and(|cut| self.steps >= cut)
    }

    /// One changing step. Err: it does not happen, or (second value) it happens and still fails.
    fn step(&mut self) -> Result<bool, i32> {
        if self.dead() {
            return Err(IO);
        }
        self.steps += 1;
        if self.fail == Some(self.steps) {
            return if self.fail_late { Ok(true) } else { Err(IO) };
        }
        Ok(false)
    }

    fn done(late: bool) -> Result<(), i32> {
        if late { Err(IO) } else { Ok(()) }
    }

    /// The band after a power cut. `keep`: what was written without a sync is there, too.
    pub fn restart(&self, keep: bool) -> Self {
        let mut files = Files::new();
        for (name, content) in &self.files {
            let content = content.borrow();
            let bytes = if keep {
                content.now.clone()
            } else {
                content.safe.clone()
            };
            files.insert(
                name.clone(),
                Rc::new(RefCell::new(Content {
                    now: bytes.clone(),
                    safe: bytes,
                })),
            );
        }
        Self {
            files,
            free: self.free,
            packs: self.packs.clone(),
            player: self.player.clone(),
            ..Self::default()
        }
    }

    pub fn put(&mut self, name: &str, bytes: &[u8]) {
        let content = Content {
            now: bytes.to_vec(),
            safe: bytes.to_vec(),
        };
        self.files
            .insert(name.into(), Rc::new(RefCell::new(content)));
    }

    pub fn get(&self, name: &str) -> Option<Vec<u8>> {
        self.files.get(name).map(|file| file.borrow().now.clone())
    }

    pub fn names(&self) -> Vec<&str> {
        self.files.keys().map(String::as_str).collect()
    }

    /// The songs as the player finds them, read with its own code.
    pub fn found(&self) -> Vec<Song> {
        let Some(list) = self.get("songs.bin") else {
            return Vec::new();
        };
        let pack = library::read_header(list.first_chunk().expect("a header")).expect("a list");
        (0..usize::from(pack.songs))
            .filter_map(|index| {
                let record: &[u8; RECORD] = list[library::HEADER + index * RECORD..]
                    .first_chunk()
                    .expect("a record");
                if record[..4] == [0; 4] {
                    return None; // deleted
                }
                let song = library::read_record(record).expect("a playable song");
                let music = self
                    .get(&format!("s{:03}.bin", song.number))
                    .expect("its music");
                assert_eq!(music.len(), song.bytes as usize);
                let cover = song.has_cover.then(|| {
                    self.get(&format!("c{:03}.bin", song.number))
                        .expect("its cover")
                });
                assert_eq!(usize::from(song.number), index + 1);
                Some(Song {
                    title: song.title.into(),
                    artist: song.artist.into(),
                    length_ms: song.length_ms,
                    music,
                    cover,
                })
            })
            .collect()
    }

    /// The record of a song that was sent, by its place in the list.
    pub fn record(&self, index: usize) -> Option<[u8; RECORD]> {
        let list = self.get("songs.bin")?;
        let record = list
            .get(library::HEADER + index * RECORD..)?
            .first_chunk()?;
        (record[..4] != [0; 4]).then_some(*record)
    }

    /// Takes the last message that is an answer or news.
    pub fn heard(&mut self) -> Option<Vec<u8>> {
        self.said.pop()
    }

    fn used(&self) -> u64 {
        self.files
            .values()
            .map(|file| file.borrow().now.len() as u64)
            .sum()
    }
}

impl Band for FakeBand {
    type File = Handle;

    fn create(&mut self, name: &str) -> Result<Handle, i32> {
        let late = self.step()?;
        let file = Shared::default();
        self.files.insert(name.into(), file.clone());
        Self::done(late)?;
        self.open += 1;
        Ok(Handle { file, at: 0 })
    }

    fn open(&mut self, name: &str) -> Result<Option<Handle>, i32> {
        if self.dead() {
            return Err(IO);
        }
        Ok(self.files.get(name).map(|file| {
            self.open += 1;
            Handle {
                file: file.clone(),
                at: 0,
            }
        }))
    }

    fn seek(&mut self, file: &mut Handle, to: u32) -> Result<(), i32> {
        file.at = to as usize;
        Ok(())
    }

    fn read(&mut self, file: &mut Handle, buffer: &mut [u8]) -> Result<usize, i32> {
        if self.dead() {
            return Err(IO);
        }
        let content = file.file.borrow();
        let rest = content.now.get(file.at..).unwrap_or_default();
        let len = rest.len().min(buffer.len());
        buffer[..len].copy_from_slice(&rest[..len]);
        file.at += len;
        Ok(len)
    }

    fn write(&mut self, file: &mut Handle, bytes: &[u8]) -> Result<(), i32> {
        if self.used() + bytes.len() as u64 > self.free + (64 << 20) {
            return Err(-28);
        }
        // Four bytes are never torn: the band's file system writes whole pages.
        let half = self.dead() && self.torn && bytes.len() > 4;
        let bytes = if half {
            &bytes[..bytes.len() / 2]
        } else {
            bytes
        };
        let late = if half { true } else { self.step()? };
        self.torn = false;
        let mut content = file.file.borrow_mut();
        let end = file.at + bytes.len();
        if content.now.len() < end {
            content.now.resize(end, 0);
        }
        content.now[file.at..end].copy_from_slice(bytes);
        file.at = end;
        Self::done(late)
    }

    fn sync(&mut self, file: &mut Handle) -> Result<(), i32> {
        let late = self.step()?;
        let mut content = file.file.borrow_mut();
        content.safe = content.now.clone();
        Self::done(late)
    }

    fn close(&mut self, _file: Handle) -> Result<(), i32> {
        self.open -= 1;
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), i32> {
        let late = self.step()?;
        let file = self.files.remove(from).ok_or(-2)?;
        assert!(
            self.files.insert(to.into(), file).is_none(),
            "{to} was in the way"
        );
        Self::done(late)
    }

    fn remove(&mut self, name: &str) -> Result<(), i32> {
        if !self.files.contains_key(name) {
            return if self.dead() { Err(IO) } else { Ok(()) };
        }
        let late = self.step()?;
        self.files.remove(name);
        Self::done(late)
    }

    fn free(&mut self) -> Result<u64, i32> {
        Ok(self.free.saturating_sub(self.used()))
    }

    fn window(&mut self) -> Option<&'static mut Window> {
        self.windows += 1;
        // Not zeros, so that a forgotten byte shows.
        Some(Box::leak(Box::new([0xA5; WINDOW])))
    }

    fn give_back(&mut self, window: &'static mut Window) {
        self.windows -= 1;
        // SAFETY is not at stake: the box is simply leaked again.
        let _ = window;
    }

    fn say(&mut self, message: &[u8]) -> bool {
        assert!(message.len() <= wire::MESSAGE);
        if !self.deaf && !self.dead() {
            self.said.push(message.to_vec());
        }
        !self.deaf
    }

    fn pace(&mut self) -> u8 {
        self.pace
    }

    fn cover_head(&self, sent: &[u8; 12]) -> Option<[u8; 4]> {
        assert_ne!(sent, &[0; 12], "the beginning of a cover");
        self.cover_head
    }

    fn playable(&self, record: &[u8; RECORD]) -> bool {
        library::read_record(record).is_some()
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    fn delete(&mut self, marks: Marks) -> Result<u32, i32> {
        let (mut left, mut portion) = (0, self.portion);
        for index in 0..999 {
            let Some(record) = self.record(index) else {
                continue;
            };
            let mark = wire::mark(&record, "own");
            if !marks.iter().any(|wanted| wanted == mark) {
                continue;
            }
            if let Some(at) = self.playing.iter().position(|open| *open == mark) {
                self.playing.remove(at);
                left += 1;
                continue;
            }
            if portion == 0 {
                left += 1;
                continue;
            }
            portion -= 1;
            let late = self.step()?;
            let at = library::HEADER + index * RECORD;
            self.files["songs.bin"].borrow_mut().now[at..at + 4].fill(0);
            Self::done(late)?;
            for kind in ["s", "c"] {
                self.files.remove(&format!("{kind}{:03}.bin", index + 1));
            }
        }
        self.packs.retain(|song| {
            !marks
                .iter()
                .any(|wanted| wanted == wire::mark(&song.record(), "pack"))
        });
        Ok(left)
    }

    fn each_song(&mut self, see: &mut dyn FnMut(&Entry, &[u8; RECORD], &str)) {
        let own = self.found();
        let records = (0..999).filter_map(|index| self.record(index));
        let own = own
            .iter()
            .zip(records)
            .map(|(song, record)| (song, record, true));
        let packs = self.packs.iter().map(|song| (song, song.record(), false));
        for (song, record, own) in own.chain(packs) {
            let entry = Entry {
                mark: 0,
                length_ms: song.length_ms,
                bytes: song.music.len() as u32,
                own,
                title: &song.title,
                artist: &song.artist,
            };
            see(&entry, &record, if own { "own" } else { "pack" });
        }
    }
}

/// A repeatable sequence of numbers.
pub struct Dice(pub u64);

impl Dice {
    pub fn roll(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, end: usize) -> usize {
        (self.roll() % end as u64) as usize
    }

    pub fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.roll() as u8).collect()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub length_ms: u32,
    pub music: Vec<u8>,
    pub cover: Option<Vec<u8>>,
}

impl std::fmt::Debug for Song {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let cover = self.cover.as_ref().map_or(0, Vec::len);
        write!(f, "{:?} ({} + {cover} bytes)", self.title, self.music.len())
    }
}

impl Song {
    pub fn new(seed: u64, music: usize, cover: usize) -> Self {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        Self {
            title: format!("Song {seed}"),
            artist: format!("Artist {}", seed % 7),
            length_ms: (music / 40 + 100) as u32,
            music: dice.bytes(music),
            cover: (cover != 0).then(|| dice.bytes(cover)),
        }
    }

    pub fn record(&self) -> [u8; RECORD] {
        let mut record = [0; RECORD];
        record[..4].copy_from_slice(&(self.music.len() as u32).to_le_bytes());
        record[4..8].copy_from_slice(&self.length_ms.to_le_bytes());
        record[8] = 1;
        record[10] = u8::from(self.cover.is_some());
        record[32..32 + self.title.len()].copy_from_slice(self.title.as_bytes());
        record[128..128 + self.artist.len()].copy_from_slice(self.artist.as_bytes());
        for point in 0..64 {
            let at = (self.music.len() * point / 64) as u32;
            record[256 + 4 * point..][..4].copy_from_slice(&at.to_le_bytes());
        }
        record
    }

    pub fn plan(&self) -> Plan {
        Plan {
            cover: self.cover.as_ref().map_or(0, Vec::len) as u32,
            music: self.music.len() as u32,
        }
    }

    pub fn stream(&self) -> Vec<u8> {
        let mut stream = self.record().to_vec();
        stream.resize(BLOCK, 0);
        stream.extend(self.cover.iter().flatten());
        stream.resize(stream.len().next_multiple_of(BLOCK), 0);
        stream.extend(&self.music);
        assert_eq!(stream.len(), self.plan().total() as usize);
        stream
    }
}

pub fn sum(stream: &[u8]) -> u32 {
    Checksum::of(stream)
}

/// All Data messages of a stream.
pub fn pieces(stream: &[u8]) -> Vec<Vec<u8>> {
    let tag = wire::tag(sum(stream));
    stream
        .chunks(PIECE)
        .enumerate()
        .map(|(piece, bytes)| {
            let data = Request::Data {
                piece: piece as u32,
                bytes,
            };
            wire::request(tag, &data).as_bytes().to_vec()
        })
        .collect()
}

/// Nothing at all, as from a band without power, counts as unknown.
pub fn outcome(news: &[u8]) -> wire::Outcome {
    if news.is_empty() {
        return wire::Outcome::new(wire::Status::Unknown, u32::MAX);
    }
    match wire::read_news(news) {
        Some(News::Answer {
            answer: wire::Answer::Transfer { outcome, .. },
            ..
        }) => outcome,
        Some(News::Trouble { outcome, .. }) => outcome,
        other => panic!("no outcome: {other:?}"),
    }
}
