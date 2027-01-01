//! What the plugin does, without AstroBox: which song is next, what the band said, what
//! went wrong. [`App::next`] hands out what has to be done, and the plugin reports back.

use std::collections::{BTreeSet, VecDeque};

use band_upload::wire::{
    self, Address, Answer, Change, LOUDEST, MODULE, MOST_MARKS, News, Outcome, PLAYLISTS, Request,
    Settings, Status, Wish,
};

use crate::desk::{Desk, Edit, Tab};
use crate::page::{self, click};
use crate::sender::{Missing, Problem, Step, Ticket, Upload};
use crate::song::{Song, Unusable};

/// How often a band without the player is asked again, and for how long without a click.
const LOOK_AGAIN_MS: u64 = 4_000;
const LOOK_FOR_MS: u64 = 180_000;
/// An answer to Hello or List comes right after the message, or not at all.
const ANSWER_MS: u64 = 3_000;
/// AstroBox may ask the person first whether the plugin is allowed to send. That can take.
const CONSENT_MS: u64 = 300_000;
const TRIES: u32 = 3;
/// The speed is the average over this time.
const SPEED_MS: u64 = 8_000;
/// The player lets go of a song that plays within moments; ask again after this time, and
/// so often at most.
const LET_GO_MS: u64 = 300;
const LET_GO_TRIES: u32 = 40;
/// The pause after a message about deleting that did not get through.
const PAUSE_MS: u64 = 1_500;
/// One step of the volume, as on the band.
const VOLUME_STEP: u8 = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub address: String,
}

/// Something for the plugin to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Do {
    /// Ask AstroBox to pass on what the player says; then [`App::listening`].
    Listen { address: String },
    /// Send this to the player; then [`App::sent`].
    Send {
        address: String,
        bytes: Vec<u8>,
        token: Token,
    },
    /// Make a song of this file; then [`App::prepared`].
    Prepare { id: u32, file: String, name: String },
    /// Nobody needs this file any more.
    Remove { file: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    /// A question of the app itself, with its number.
    Question(u8),
    /// A message of this song's upload.
    Song(u32, Ticket),
    /// A message about deleting songs, with its number.
    Delete(u8),
    /// A question about settings, playlists or headphones, with its number.
    Desk(u8),
}

/// What is known about the player on the band.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Player {
    Looking,
    Missing(Missing),
    /// It speaks another version of the protocol.
    Different {
        version: String,
    },
    Here {
        version: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Talk {
    /// Listen first, then ask.
    Listen,
    /// AstroBox is registering the listener.
    Listening,
    Hello,
    List {
        from: u16,
    },
    /// Everything is known.
    Idle,
    /// Try again at this time.
    Later {
        at: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnBand {
    /// By this the band knows which song to delete.
    pub mark: u32,
    /// By this it is in playlists.
    pub key: u64,
    pub title: String,
    pub artist: String,
    pub length_ms: u32,
    pub bytes: u32,
    /// Sent by this plugin, as opposed to a song from a pack.
    pub own: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Waiting,
    /// The file is being read.
    Reading,
    Sending,
    Done,
    AlreadyThere,
    Unusable(Unusable),
    Failed(Problem),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: u32,
    pub title: String,
    pub artist: String,
    /// The size of the file.
    pub bytes: u64,
    pub state: State,
    file: String,
    name: String,
}

struct Running {
    id: u32,
    upload: Upload,
    /// When how many bytes had arrived.
    marks: VecDeque<(u64, u32)>,
}

/// Songs that are being deleted on the band.
struct Deletion {
    /// The marks of those that are still to go. The first [`MOST_MARKS`] are asked for now,
    /// until the band says that none of them is `left`.
    marks: Vec<u32>,
    left: usize,
    gone: usize,
    step: Turn,
    number: u8,
    /// Messages in a row that did not get through, and answers in a row that a song still
    /// plays.
    lost: u32,
    waited: u32,
}

impl Deletion {
    /// How many are asked for now.
    fn now(&self) -> usize {
        self.marks.len().min(MOST_MARKS)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Turn {
    /// Ask at this time.
    Ask { at: u64 },
    /// Asked at this time; the message was acknowledged at the second one.
    Asked { at: u64, since: Option<u64> },
}

/// What the page says about deleting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deleting {
    /// Nothing is going on.
    No,
    /// The person was asked whether they are sure.
    Sure,
    /// So many of so many are gone.
    Now {
        gone: usize,
        all: usize,
    },
    /// So many were deleted last.
    Done(usize),
    Failed(Problem),
}

/// The question that waits for its answer.
struct Question {
    number: u8,
    asked_at: u64,
    /// The message was acknowledged at this time.
    since: Option<u64>,
}

pub struct App {
    pub chinese: bool,
    tab: Tab,
    desk: Desk,
    /// What else than songs the player understands.
    extras: u8,
    /// The list that is open: 0 is the library, and the playlists come after it.
    list: u8,
    /// Songs are being chosen for it.
    choosing: bool,
    /// The person was asked whether these headphones should really be forgotten.
    unpair: Option<Address>,
    devices: Vec<Device>,
    chosen: Option<String>,
    player: Player,
    talk: Talk,
    listening: bool,
    question: Option<Question>,
    number: u8,
    tries: u32,
    look_until: u64,
    songs: Vec<OnBand>,
    /// The marks of the songs that are ticked, and what comes of them.
    ticked: BTreeSet<u32>,
    deleting: Deleting,
    deletion: Option<Deletion>,
    /// The list while it is being read.
    reading: Vec<OnBand>,
    count: u16,
    free_kib: u32,
    items: Vec<Item>,
    last_id: u32,
    running: Option<Running>,
    prepared: Option<(u32, Song)>,
    leftovers: Vec<String>,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

/// How the running upload is getting on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    pub have: u32,
    pub all: u32,
    /// Bytes a second, once that can be told.
    pub speed: Option<f64>,
    pub missing: Option<Missing>,
    pub slow: bool,
}

impl App {
    pub fn new() -> Self {
        Self {
            chinese: false,
            tab: Tab::Songs,
            desk: Desk::default(),
            extras: 0,
            list: 1,
            choosing: false,
            unpair: None,
            devices: Vec::new(),
            chosen: None,
            player: Player::Looking,
            talk: Talk::Listen,
            listening: false,
            question: None,
            number: 0,
            tries: 0,
            look_until: 0,
            songs: Vec::new(),
            ticked: BTreeSet::new(),
            deleting: Deleting::No,
            deletion: None,
            reading: Vec::new(),
            count: 0,
            free_kib: 0,
            items: Vec::new(),
            last_id: 0,
            running: None,
            prepared: None,
            leftovers: Vec::new(),
        }
    }

    // ---- what the page shows ----

    pub fn devices(&self) -> &[Device] {
        &self.devices
    }

    pub fn device(&self) -> Option<&Device> {
        let chosen = self.chosen.as_ref()?;
        self.devices.iter().find(|device| device.address == *chosen)
    }

    pub fn player(&self) -> &Player {
        &self.player
    }

    /// Whether the plugin still looks for the player by itself.
    pub fn looking(&self) -> bool {
        self.talk != Talk::Idle
    }

    pub fn songs(&self) -> &[OnBand] {
        &self.songs
    }

    pub fn count(&self) -> u16 {
        self.count
    }

    /// The songs that are ticked: how many, and their size.
    pub fn ticked(&self) -> (usize, u64) {
        let ticked = self.songs.iter().filter(|song| self.is_ticked(song));
        let size = ticked.map(|song| u64::from(song.bytes)).sum();
        (self.ticked.len(), size)
    }

    pub fn is_ticked(&self, song: &OnBand) -> bool {
        self.ticked.contains(&song.mark)
    }

    pub fn deleting(&self) -> Deleting {
        match &self.deletion {
            Some(deletion) => Deleting::Now {
                gone: deletion.gone + deletion.now() - deletion.left,
                all: deletion.gone + deletion.marks.len(),
            },
            None => self.deleting,
        }
    }

    /// Whether songs can be ticked now.
    pub fn can_tick(&self) -> bool {
        self.deletion.is_none() && self.device().is_some()
    }

    /// Bytes that songs may still take on the band.
    pub fn free(&self) -> u64 {
        u64::from(self.free_kib) << 10
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn tab(&self) -> Tab {
        self.tab
    }

    pub fn desk(&self) -> &Desk {
        &self.desk
    }

    /// Whether the player lets the phone see and change more than its songs.
    pub fn has_extras(&self) -> bool {
        self.extras >= 1
    }

    pub fn open_list(&self) -> u8 {
        self.list
    }

    pub fn choosing(&self) -> bool {
        self.choosing
    }

    pub fn unpairing(&self) -> Option<Address> {
        self.unpair
    }

    pub fn progress(&self) -> Option<(u32, Progress)> {
        let running = self.running.as_ref()?;
        let (have, all) = running.upload.progress();
        let speed = match (running.marks.front(), running.marks.back()) {
            (Some((from, before)), Some((to, now))) if to - from >= 1_500 => {
                Some(f64::from(now.saturating_sub(*before)) * 1000.0 / (to - from) as f64)
            }
            _ => None,
        };
        let (missing, slow) = (running.upload.missing(), running.upload.slow());
        Some((
            running.id,
            Progress {
                have,
                all,
                speed,
                missing,
                slow,
            },
        ))
    }

    /// Whether [`App::next`] wants to be asked again soon, even if nothing happens.
    pub fn busy(&self, now: u64) -> bool {
        self.running.is_some()
            || self.can_ask() && self.desk.busy(self.tab, now)
            || self.deletion.is_some()
            || self.question.is_some()
            || self.device().is_some() && self.talk != Talk::Idle
            || self
                .items
                .iter()
                .any(|item| matches!(item.state, State::Waiting | State::Reading))
    }

    // ---- what happens ----

    /// The bands that are connected to AstroBox now.
    pub fn set_devices(&mut self, devices: Vec<Device>, now: u64) {
        self.devices = devices;
        if self.device().is_none() {
            // A running upload waits for its own band and does not go on to another one.
            if self.running.is_none() || self.chosen.is_none() {
                self.chosen = self.devices.first().map(|device| device.address.clone());
            }
            self.forget();
        }
        self.look(now);
    }

    pub fn choose(&mut self, address: &str, now: u64) {
        if self.running.is_none() && self.chosen.as_deref() != Some(address) {
            self.chosen = Some(address.to_owned());
            self.forget();
            self.look(now);
        }
    }

    fn forget(&mut self) {
        (self.player, self.listening) = (Player::Looking, false);
        (self.talk, self.question) = (Talk::Listen, None);
        (self.desk, self.extras, self.unpair) = (Desk::default(), 0, None);
        self.songs.clear();
        self.ticked.clear();
        self.deleting = match self.deletion.take() {
            Some(_) => Deleting::Failed(Problem::Lost(Missing::Connection)),
            None => Deleting::No,
        };
        (self.count, self.free_kib) = (0, 0);
    }

    /// Looks for the player now, and for some time again and again.
    pub fn look(&mut self, now: u64) {
        self.look_until = now + LOOK_FOR_MS;
        if self.running.is_none() && self.question.is_none() && self.talk != Talk::Listening {
            self.talk = if self.listening {
                Talk::Hello
            } else {
                Talk::Listen
            };
            self.tries = 0;
        }
    }

    /// A click on the page, or a change with what AstroBox says about it. `id` is what the page
    /// called it. Only what the plugin has to do itself does nothing here.
    pub fn click(&mut self, id: &str, change: Option<&str>, now: u64) {
        let (name, what) = id.split_once(':').unwrap_or((id, ""));
        let number = || what.parse::<u8>().ok();
        let key = || u64::from_str_radix(what, 16).ok();
        let address = || click::address(what);
        let on = change.and_then(page::checked);
        match name {
            click::TICK_ALL => self.tick_all(true),
            click::TICK_NONE => self.tick_all(false),
            click::DELETE => self.ask_whether_sure(true),
            click::KEEP => self.ask_whether_sure(false),
            click::DELETE_NOW => self.delete(now),
            click::STOP => self.stop(),
            click::CLEAR => self.clear(),
            click::TICK => {
                if let Ok(mark) = u32::from_str_radix(what, 16) {
                    self.tick(mark, on);
                }
            }
            click::REMOVE => {
                if let Ok(id) = what.parse() {
                    self.remove(id);
                }
            }
            click::DEVICE => self.choose(what, now),

            click::TAB => {
                self.tab = match what {
                    "playlists" => Tab::Playlists,
                    "sound" => Tab::Sound,
                    "headphones" => Tab::Headphones,
                    _ => Tab::Songs,
                };
                (self.choosing, self.unpair) = (false, None);
                self.desk.wake(now);
            }
            click::AGAIN => self.desk.wake(now),
            click::OPEN => {
                if let Some(list) = number().filter(|list| usize::from(*list) <= PLAYLISTS) {
                    (self.list, self.choosing) = (list, false);
                    self.desk.wake(now);
                }
            }
            click::CHOOSE => {
                self.choosing = what == "on" && self.list != 0;
                self.desk.wake(now);
            }
            click::ORDER => {
                if let Some(order) = number() {
                    let list = self.list;
                    self.desk.change(Change::Order { list, order }, now);
                }
            }
            click::PUT => {
                if let Some(key) = key() {
                    self.put(key, on, now);
                }
            }
            click::TAKE => {
                if let Some(key) = key() {
                    self.put(key, Some(false), now);
                }
            }
            click::UP | click::DOWN => {
                if let Some(key) = key() {
                    self.shift(key, name == click::UP, now);
                }
            }

            click::QUALITY => {
                if let Some(quality) = number() {
                    self.desk.change(Change::Quality(quality), now);
                }
            }
            click::JOINT => {
                let now_on = self.settings(now).is_some_and(|settings| settings.joint);
                self.desk.change(Change::Joint(on.unwrap_or(!now_on)), now);
            }
            click::RESERVE => {
                if let Ok(reserve) = what.parse() {
                    self.desk.change(Change::Reserve(reserve), now);
                }
            }
            click::SLEEP => {
                if let Some(minutes) = number() {
                    self.desk.change(Change::Sleep(minutes), now);
                }
            }
            click::VOLUME => {
                let Some(volume) = self.settings(now).and_then(|settings| settings.volume) else {
                    return;
                };
                let volume = match what {
                    "down" => Some(volume.saturating_sub(VOLUME_STEP)),
                    "up" => Some(volume.saturating_add(VOLUME_STEP)),
                    _ => change
                        .and_then(page::value)
                        .map(|value| value.round().clamp(0.0, 127.0) as u8),
                };
                if let Some(volume) = volume {
                    self.desk.change(Change::Volume(volume.min(LOUDEST)), now);
                }
            }

            click::SEARCH => self.desk.wish(Wish::Search, now),
            click::STOP_SEARCH => self.desk.wish(Wish::StopSearch, now),
            click::DISCONNECT => self.desk.wish(Wish::Disconnect, now),
            click::PAIR_AGAIN => self.desk.wish(Wish::PairAgain, now),
            click::CONNECT => {
                if let Some(address) = address() {
                    self.desk.wish(Wish::Connect(address), now);
                }
            }
            click::UNPAIR => {
                self.unpair = address();
                self.desk.wake(now);
            }
            click::STAY_PAIRED => self.unpair = None,
            click::UNPAIR_NOW => {
                if let Some(address) = self.unpair.take() {
                    self.desk.wish(Wish::Forget(address), now);
                }
            }
            _ => {}
        }
    }

    /// How the player is set, with what the person has just clicked.
    pub fn settings(&self, now: u64) -> Option<Settings> {
        self.desk.settings(now)
    }

    /// The playlist that is open, and its songs: those on the band, and how many are not.
    pub fn listed(&self) -> Option<(Vec<&OnBand>, usize)> {
        let keys = self.desk.list(self.list.checked_sub(1)?)?;
        let songs = keys
            .iter()
            .filter_map(|key| self.songs.iter().find(|song| song.key == *key));
        let songs: Vec<_> = songs.collect();
        let missing = keys.len() - songs.len();
        Some((songs, missing))
    }

    /// Puts a song into the open playlist or takes it out. `on` is None for the other way round.
    fn put(&mut self, key: u64, on: Option<bool>, now: u64) {
        let Some(list) = self.list.checked_sub(1) else {
            return;
        };
        let Some(keys) = self.desk.list(list) else {
            return;
        };
        let there = keys.contains(&key);
        let on = on.unwrap_or(!there);
        if on == there {
            return;
        }
        let edit = if on {
            Edit::Add(vec![key])
        } else {
            Edit::Remove(vec![key])
        };
        self.desk.edit(list, edit, now);
    }

    /// The song changes places with the one above it or below it. Songs that are not on the band
    /// and cannot be seen do not count.
    fn shift(&mut self, key: u64, up: bool, now: u64) {
        let Some(list) = self.list.checked_sub(1) else {
            return;
        };
        let Some(keys) = self.desk.list(list) else {
            return;
        };
        let seen = |key: &u64| self.songs.iter().any(|song| song.key == *key);
        let Some(at) = keys.iter().position(|one| *one == key) else {
            return;
        };
        let to = if up {
            keys[..at].iter().rposition(seen)
        } else {
            let below = keys[at + 1..].iter().position(seen);
            below.map(|next| at + 1 + next)
        };
        if let Some(to) = to {
            let to = to as u16;
            self.desk.edit(list, Edit::Move { key, to }, now);
        }
    }

    /// Ticks a song on the band, or takes the tick away. `on` is None for the other way round.
    pub fn tick(&mut self, mark: u32, on: Option<bool>) {
        if !self.can_tick() || !self.songs.iter().any(|song| song.mark == mark) {
            return;
        }
        self.deleting = Deleting::No;
        if on.unwrap_or(!self.ticked.contains(&mark)) {
            self.ticked.insert(mark);
        } else {
            self.ticked.remove(&mark);
        }
    }

    pub fn tick_all(&mut self, on: bool) {
        if self.can_tick() {
            self.deleting = Deleting::No;
            self.ticked.clear();
            if on {
                self.ticked = self.songs.iter().map(|song| song.mark).collect();
            }
        }
    }

    /// The first click on Delete only asks.
    pub fn ask_whether_sure(&mut self, ask: bool) {
        if self.can_tick() {
            self.deleting = if ask && !self.ticked.is_empty() {
                Deleting::Sure
            } else {
                Deleting::No
            };
        }
    }

    /// Yes, they are sure.
    pub fn delete(&mut self, now: u64) {
        if self.deleting == Deleting::Sure && self.can_tick() {
            // In the order of the list, so that the page can be followed.
            let marks = self.songs.iter().map(|song| song.mark);
            let marks: Vec<_> = marks.filter(|mark| self.ticked.contains(mark)).collect();
            self.deletion = Some(Deletion {
                left: marks.len().min(MOST_MARKS),
                marks,
                gone: 0,
                step: Turn::Ask { at: now },
                number: 0,
                lost: 0,
                waited: 0,
            });
            self.ticked.clear();
        }
    }

    /// A file was picked. `file` is where it lies now, `name` what it was called.
    pub fn add(&mut self, id: u32, file: String, name: String, bytes: u64) {
        let title = readable(&name);
        let title = title
            .rsplit_once('.')
            .map_or(title.as_str(), |(stem, _)| stem)
            .to_owned();
        let state = State::Waiting;
        self.items.push(Item {
            id,
            title,
            artist: String::new(),
            bytes,
            state,
            file,
            name,
        });
    }

    /// The number for the next file.
    pub fn new_id(&mut self) -> u32 {
        self.last_id += 1;
        self.last_id
    }

    /// Takes a song out of the list, or stops it if it is on its way.
    pub fn remove(&mut self, id: u32) {
        if let Some(running) = &mut self.running
            && running.id == id
        {
            running.upload.stop();
            return;
        }
        if self
            .prepared
            .as_ref()
            .is_some_and(|(prepared, _)| *prepared == id)
        {
            self.prepared = None;
        }
        if let Some(at) = self.items.iter().position(|item| item.id == id) {
            let item = self.items.remove(at);
            self.drop_file(item.file);
        }
    }

    /// Stops the running song and lets none of the others start.
    pub fn stop(&mut self) {
        if let Some(running) = &mut self.running {
            running.upload.stop();
        }
        self.prepared = None;
        let mut files = Vec::new();
        for item in &mut self.items {
            if matches!(item.state, State::Waiting | State::Reading) {
                item.state = State::Failed(Problem::Stopped);
                files.push(std::mem::take(&mut item.file));
            }
        }
        files.into_iter().for_each(|file| self.drop_file(file));
    }

    /// Takes everything out of the list that is over.
    pub fn clear(&mut self) {
        self.items
            .retain(|item| matches!(item.state, State::Waiting | State::Reading | State::Sending));
    }

    fn drop_file(&mut self, file: String) {
        if !file.is_empty() {
            self.leftovers.push(file);
        }
    }

    fn finish_item(&mut self, id: u32, state: State) {
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
            item.state = state;
            let file = std::mem::take(&mut item.file);
            self.drop_file(file);
        }
    }

    pub fn prepared(&mut self, id: u32, song: Result<Song, Unusable>) {
        let Some(item) = self.items.iter_mut().find(|item| item.id == id) else {
            return; // Taken out of the list meanwhile.
        };
        if item.state != State::Reading {
            return;
        }
        match song {
            Err(why) => self.finish_item(id, State::Unusable(why)),
            Ok(song) => {
                (item.title, item.artist) = (song.title.clone(), song.artist.clone());
                self.prepared = Some((id, song));
            }
        }
    }

    pub fn listening(&mut self, result: Result<(), String>, now: u64) {
        if self.talk != Talk::Listening {
            return;
        }
        match result {
            Ok(()) => (self.listening, self.talk) = (true, Talk::Hello),
            Err(text) => self.give_up(Missing::from_text(&text), now),
        }
    }

    fn give_up(&mut self, missing: Missing, now: u64) {
        self.player = Player::Missing(missing);
        (self.question, self.reading) = (None, Vec::new());
        (self.desk, self.unpair) = (Desk::default(), None);
        self.songs.clear();
        self.talk = match missing {
            // Whoever said no is not asked again before they click.
            Missing::Permission => Talk::Idle,
            _ => Talk::Later {
                at: now + LOOK_AGAIN_MS,
            },
        };
    }

    /// What became of a message.
    pub fn sent(&mut self, token: Token, result: Result<(), String>, now: u64) {
        match token {
            Token::Song(id, ticket) => {
                if let Some(running) = &mut self.running
                    && running.id == id
                {
                    running.upload.sent(ticket, result, now);
                }
            }
            Token::Delete(number) => {
                let Some(deletion) = &mut self.deletion else {
                    return;
                };
                let Turn::Asked { at, since: None } = deletion.step else {
                    return;
                };
                if deletion.number != number {
                    return;
                }
                match result {
                    Ok(()) => {
                        deletion.step = Turn::Asked {
                            at,
                            since: Some(now),
                        };
                    }
                    Err(text) => self.message_was_lost(Missing::from_text(&text), now),
                }
            }
            Token::Desk(number) => {
                let result = result.map_err(|text| Missing::from_text(&text));
                self.desk.sent(number, result, now);
            }
            Token::Question(number) => {
                let Some(question) = &mut self.question else {
                    return;
                };
                if question.number != number {
                    return;
                }
                match result {
                    Ok(()) => question.since = Some(now),
                    Err(text) => self.give_up(Missing::from_text(&text), now),
                }
            }
        }
    }

    /// Something the player said.
    pub fn heard(&mut self, address: &str, bytes: &[u8], now: u64) {
        if self.chosen.as_deref() != Some(address) {
            return;
        }
        let Some(news) = wire::read_news(bytes) else {
            return;
        };
        if let Some(running) = &mut self.running {
            running.upload.heard(&news, now);
        }
        let News::Answer { number, answer, .. } = news else {
            return;
        };
        // The song that is being sent has numbers of its own, so the kind matters, too.
        match answer {
            Answer::Delete { outcome, free } => {
                self.heard_about_deleting(number, outcome, free, now);
                return;
            }
            Answer::Settings(_)
            | Answer::Headphones(_)
            | Answer::Playlist(_)
            | Answer::Refused(_) => {
                self.desk.heard(number, &answer, now);
                return;
            }
            Answer::Hello(_) | Answer::List(_) | Answer::Transfer { .. } => {}
        }
        if self
            .question
            .as_ref()
            .is_none_or(|question| question.number != number)
        {
            return;
        }
        (self.question, self.tries) = (None, 0);
        match answer {
            Answer::Hello(hello) => {
                let version = hello.player.to_owned();
                (self.count, self.free_kib) = (hello.songs, hello.free);
                self.extras = hello.extras;
                self.reading.clear();
                if hello.version == wire::VERSION {
                    self.player = Player::Here { version };
                    self.talk = Talk::List { from: 0 };
                } else {
                    self.player = Player::Different { version };
                    self.talk = Talk::Idle;
                }
            }
            Answer::List(list) => {
                self.reading.extend(list.iter().map(|entry| OnBand {
                    mark: entry.mark,
                    key: wire::key(&entry),
                    title: entry.title.to_owned(),
                    artist: entry.artist.to_owned(),
                    length_ms: entry.length_ms,
                    bytes: entry.bytes,
                    own: entry.own,
                }));
                let from = list.first + u16::from(list.count);
                if list.count == 0 || from >= list.songs {
                    self.songs = std::mem::take(&mut self.reading);
                    self.count = list.songs;
                    self.talk = Talk::Idle;
                    let there: BTreeSet<_> = self.songs.iter().map(|song| song.mark).collect();
                    self.ticked.retain(|mark| there.contains(mark));
                } else {
                    self.talk = Talk::List { from };
                }
            }
            // It could not tell. The songs may still work.
            Answer::Transfer { .. } => self.talk = Talk::Idle,
            _ => {}
        }
    }

    fn can_ask(&self) -> bool {
        self.has_extras() && matches!(self.player, Player::Here { .. }) && self.device().is_some()
    }

    /// The next question about settings, playlists or headphones, whatever else is going on.
    fn go_on_asking(&mut self, now: u64) -> Option<Do> {
        if !self.can_ask() {
            return None;
        }
        let address = self.device()?.address.clone();
        let number = self.number.wrapping_add(1);
        let message = self.desk.next(self.tab, number, now)?;
        self.number = number;
        Some(Do::Send {
            address,
            bytes: message.as_bytes().to_vec(),
            token: Token::Desk(number),
        })
    }

    /// What is to be done now. Ask until there is nothing more, and again after everything
    /// that happens, and once a second while [`App::busy`].
    pub fn next(&mut self, now: u64) -> Option<Do> {
        if let Some(file) = self.leftovers.pop() {
            return Some(Do::Remove { file });
        }
        if let Some(action) = self.go_on_asking(now) {
            return Some(action);
        }
        if let Some(action) = self.go_on_deleting(now) {
            return Some(action);
        }
        if let Some(action) = self.go_on_sending(now) {
            return Some(action);
        }
        // Not while songs are deleted: the rest of the list moves up then, and it is not certain
        // which songs are there and how much room there is.
        if self.running.is_none() && self.deletion.is_none() {
            if let Some(action) = self.go_on_talking(now) {
                return Some(action);
            }
            self.start_next(now);
            if self.running.is_some() {
                return self.go_on_sending(now);
            }
        }
        self.read_next()
    }

    fn go_on_deleting(&mut self, now: u64) -> Option<Do> {
        let address = self.device()?.address.clone();
        let step = self.deletion.as_ref()?.step;
        match step {
            Turn::Ask { at } if now < at => return None,
            Turn::Ask { .. } => {}
            Turn::Asked { at, since } => {
                let late = match since {
                    Some(since) => now >= since + ANSWER_MS,
                    None => now >= at + CONSENT_MS,
                };
                if late {
                    self.message_was_lost(Missing::Player, now);
                }
                return None;
            }
        }
        self.number = self.number.wrapping_add(1);
        let number = self.number;
        let deletion = self.deletion.as_mut()?;
        deletion.number = number;
        deletion.step = Turn::Asked {
            at: now,
            since: None,
        };
        let marks = deletion.marks.iter().copied();
        Some(Do::Send {
            address,
            bytes: wire::delete(number, marks).as_bytes().to_vec(),
            token: Token::Delete(number),
        })
    }

    /// Asking again is harmless, but not without end.
    fn message_was_lost(&mut self, missing: Missing, now: u64) {
        let Some(deletion) = &mut self.deletion else {
            return;
        };
        deletion.lost += 1;
        deletion.step = Turn::Ask { at: now + PAUSE_MS };
        // Whoever said no is not asked again.
        if missing == Missing::Permission || deletion.lost >= TRIES {
            self.stop_deleting(Deleting::Failed(Problem::Lost(missing)), now);
        }
    }

    fn heard_about_deleting(&mut self, number: u8, outcome: Outcome, free: u32, now: u64) {
        let Some(deletion) = &mut self.deletion else {
            return;
        };
        if deletion.number != number || !matches!(deletion.step, Turn::Asked { .. }) {
            return;
        }
        deletion.lost = 0;
        match outcome {
            Outcome {
                status: Status::Done,
                value: 0,
            } => {
                deletion.waited = 0;
                let count = deletion.now();
                let gone: BTreeSet<_> = deletion.marks.drain(..count).collect();
                deletion.gone += count;
                deletion.left = deletion.now();
                deletion.step = Turn::Ask { at: now };
                let all = (deletion.gone, deletion.marks.is_empty());
                let before = self.songs.len();
                self.songs.retain(|song| !gone.contains(&song.mark));
                let fewer = (before - self.songs.len()) as u16;
                (self.count, self.free_kib) = (self.count.saturating_sub(fewer), free);
                if let (count, true) = all {
                    self.stop_deleting(Deleting::Done(count), now);
                }
            }
            // It deletes for a moment at a time. The way to the band and back leaves it
            // enough time for its page and for the music.
            Outcome {
                status: Status::Done,
                value,
            } if (value as usize) < deletion.left => {
                (deletion.left, deletion.waited) = (value as usize, 0);
                deletion.step = Turn::Ask { at: now };
            }
            Outcome {
                status: Status::Done,
                ..
            } if deletion.waited < LET_GO_TRIES => {
                deletion.waited += 1;
                deletion.step = Turn::Ask {
                    at: now + LET_GO_MS,
                };
            }
            _ => self.stop_deleting(Deleting::Failed(Problem::Refused(outcome)), now),
        }
    }

    fn stop_deleting(&mut self, end: Deleting, now: u64) {
        (self.deletion, self.deleting) = (None, end);
        // Whatever was read of the list before does not fit to the rest of it any more.
        self.question = None;
        if end == Deleting::Failed(Problem::Lost(Missing::Permission)) {
            // Whoever said no is not asked again before they click.
            self.talk = Talk::Idle;
        } else {
            // What is really there now. After a song that is being sent this comes by itself.
            self.look(now);
        }
    }

    fn go_on_sending(&mut self, now: u64) -> Option<Do> {
        let running = self.running.as_mut()?;
        if running.upload.missing().is_some() {
            // Neither the speed from before nor the break says how long the rest takes.
            running.marks.clear();
        }
        let (have, _) = running.upload.progress();
        let due = running.marks.back().is_none_or(|(at, _)| now >= at + 250);
        // The first mark is the first piece, so that the start does not count.
        if due && have != 0 {
            running.marks.push_back((now, have));
            while running.marks.len() > 2 && running.marks[1].0 + SPEED_MS < now {
                running.marks.pop_front();
            }
        }
        match running.upload.step(now) {
            Step::Wait(_) => None,
            Step::Send(message, ticket) => {
                let address = self.chosen.clone()?;
                let token = Token::Song(running.id, ticket);
                Some(Do::Send {
                    address,
                    bytes: message.as_bytes().to_vec(),
                    token,
                })
            }
            Step::Over(result) => {
                let id = running.id;
                self.running = None;
                let state = match result {
                    Ok(_) => State::Done,
                    Err(problem) => State::Failed(problem),
                };
                self.finish_item(id, state);
                if result == Err(Problem::Lost(Missing::Permission)) {
                    self.give_up(Missing::Permission, now);
                } else {
                    // How much storage is left, and what is there now.
                    self.look(now);
                }
                None
            }
        }
    }

    fn go_on_talking(&mut self, now: u64) -> Option<Do> {
        let address = self.device()?.address.clone();
        if let Some(question) = &self.question {
            let late = match question.since {
                Some(since) => now >= since + ANSWER_MS,
                // AstroBox always says what became of a message, so this is only a safeguard.
                None => now >= question.asked_at + CONSENT_MS,
            };
            if !late {
                return None;
            }
            self.question = None;
            self.tries += 1;
            if self.tries >= TRIES {
                self.give_up(Missing::Player, now);
            }
        }
        if let Talk::Later { at } = self.talk {
            if now < at || now >= self.look_until {
                return None;
            }
            self.talk = if self.listening {
                Talk::Hello
            } else {
                Talk::Listen
            };
            self.tries = 0;
        }
        let request = match self.talk {
            Talk::Listen => {
                self.talk = Talk::Listening;
                return Some(Do::Listen { address });
            }
            Talk::Hello => Request::Hello {
                version: wire::VERSION,
            },
            Talk::List { from } => Request::List { from },
            Talk::Listening | Talk::Idle | Talk::Later { .. } => return None,
        };
        self.number = self.number.wrapping_add(1);
        let number = self.number;
        self.question = Some(Question {
            number,
            asked_at: now,
            since: None,
        });
        let bytes = wire::request(number, &request).as_bytes().to_vec();
        Some(Do::Send {
            address,
            bytes,
            token: Token::Question(number),
        })
    }

    /// Starts the song that is ready, unless the band has it already.
    fn start_next(&mut self, now: u64) {
        let ready = matches!(self.player, Player::Here { .. }) && self.talk == Talk::Idle;
        if !ready || self.device().is_none() {
            return;
        }
        let Some((id, song)) = self.prepared.take() else {
            return;
        };
        // The band shortens long names, so compare what it would make of them.
        let record = &song.stream[..wire::RECORD];
        let field = |at: usize| {
            let text = record[at..at + 96]
                .split(|byte| *byte == 0)
                .next()
                .unwrap_or_default();
            String::from_utf8_lossy(text).into_owned()
        };
        let (title, artist) = (field(32), field(128));
        let same = |there: &OnBand| {
            there.bytes == song.plan.music && there.title == title && there.artist == artist
        };
        if self.songs.iter().any(same) {
            self.finish_item(id, State::AlreadyThere);
            return;
        }
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
            item.state = State::Sending;
        }
        let upload = Upload::new(song.stream, song.plan, now);
        self.running = Some(Running {
            id,
            upload,
            marks: VecDeque::new(),
        });
    }

    /// Reads the next file. One at a time, and at most one ahead: they are big.
    fn read_next(&mut self) -> Option<Do> {
        let reading = self.items.iter().any(|item| item.state == State::Reading);
        if reading || self.prepared.is_some() {
            return None;
        }
        let item = self
            .items
            .iter_mut()
            .find(|item| item.state == State::Waiting)?;
        item.state = State::Reading;
        Some(Do::Prepare {
            id: item.id,
            file: item.file.clone(),
            name: readable(&item.name),
        })
    }
}

/// iPads hand over names as in a web address: `My%20Song.mp3`.
fn readable(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%')
            .then(|| name.get(at + 1..at + 3))
            .flatten()
            .filter(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    // Android's names can hold a path.
    let name = String::from_utf8(out).unwrap_or_else(|_| name.to_owned());
    name.rsplit(['/', '\\', ':'])
        .next()
        .unwrap_or(&name)
        .to_owned()
}

/// What the player's module is called; for the plugin's calls.
pub const PLAYER: &str = MODULE;

/// Whether trying again could help.
pub fn worth_another_try(problem: &Problem) -> bool {
    match problem {
        Problem::Stopped | Problem::Lost(_) => true,
        Problem::Refused(outcome) => {
            matches!(
                outcome.status,
                Status::Full | Status::Storage | Status::Damaged
            )
        }
    }
}
