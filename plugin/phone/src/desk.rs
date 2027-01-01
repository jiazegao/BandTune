//! The player's settings, playlists and headphones on the phone.
//!
//! [`Desk`] keeps what the band said last and what the person wants to have different. The page
//! shows both together, so a click can be seen at once. One question is under way at a time,
//! beside a song that may be on its way: [`Desk::next`] hands them out.

use std::collections::VecDeque;

use band_upload::wire::{
    self, Address, Answer, Change, Connection, Link, MOST_KEYS, Message, Outcome, PLAYLISTS,
    Request, Settings, Status, Trouble, Wish,
};

use crate::sender::{Missing, Problem};

/// The page follows the band for so long after the last click. Every question wakes the band,
/// and a page that somebody left open must not empty its battery.
const AWAKE_MS: u64 = 60_000;
const LOOK_EVERY_MS: u64 = 5_000;
/// While headphones are being called or searched for.
const WATCH_EVERY_MS: u64 = 1_000;
/// The answer comes right after the message, or not at all.
const ANSWER_MS: u64 = 3_000;
/// AstroBox may ask the person first whether the plugin is allowed to send.
const CONSENT_MS: u64 = 300_000;
/// The pause after a message that did not get through, or while the player is busy.
const PAUSE_MS: u64 = 700;
const TRIES: u32 = 4;
/// The headphones take a moment to change their volume. The band tells the old one until then.
const VOLUME_MS: u64 = 1_500;
/// Others have to hang up first before headphones can be called.
const HANG_UP_MS: u64 = 15_000;

/// What the person looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Songs,
    Playlists,
    Sound,
    Headphones,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Headphones {
    pub address: Address,
    pub name: String,
    pub paired: bool,
    /// Play calls these.
    pub last: bool,
    /// Connected, or being called.
    pub active: bool,
    /// In dBm, if a search has found them. 0: not known.
    pub signal: i8,
}

/// Something that the person wants.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Todo {
    Change(Change),
    Edit(u8, Edit),
    Wish(Wish),
}

/// A change of a playlist, with the keys of the songs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    Add(Vec<u64>),
    Remove(Vec<u64>),
    Move { key: u64, to: u16 },
}

impl Edit {
    /// What the band makes of it.
    fn carry_out(&self, keys: &mut Vec<u64>) {
        match self {
            Self::Add(new) => {
                for key in new {
                    if !keys.contains(key) {
                        keys.push(*key);
                    }
                }
            }
            Self::Remove(gone) => keys.retain(|key| !gone.contains(key)),
            Self::Move { key, to } => {
                if let Some(at) = keys.iter().position(|one| one == key) {
                    keys.remove(at);
                    keys.insert(keys.len().min((*to).into()), *key);
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Ask {
    Settings,
    Headphones,
    Playlist { list: u8, from: u16 },
    Do(Todo),
}

/// The question that waits for its answer.
struct Asked {
    number: u8,
    ask: Ask,
    at: u64,
    /// The message was acknowledged at this time.
    since: Option<u64>,
}

#[derive(Default)]
pub struct Desk {
    settings: Option<Settings>,
    headphones: Option<(Link, Vec<Headphones>)>,
    lists: [Option<Vec<u64>>; PLAYLISTS],
    /// Lists that have to be read again.
    stale: [bool; PLAYLISTS],
    /// The list of which only the first part was read.
    reading: Option<(u8, Vec<u64>)>,
    todo: VecDeque<Todo>,
    asked: Option<Asked>,
    /// The same question in a row, because it got no answer or the player was busy.
    tries: u32,
    /// The volume that was asked for last, until this time.
    volume: Option<(u8, u64)>,
    /// How long headphones may still take to hang up before others are called.
    hang_up_until: Option<u64>,
    problem: Option<Problem>,
    awake_until: u64,
    look_at: u64,
    pause_until: u64,
}

impl Desk {
    // ---- what the page shows ----

    /// How the player is set, with everything in it that is still to be done.
    pub fn settings(&self, now: u64) -> Option<Settings> {
        let mut shown = self.settings?;
        if let Some((volume, until)) = self.volume
            && now < until
            && shown.volume.is_some()
        {
            shown.volume = Some(volume);
        }
        for todo in self.wanted() {
            let Todo::Change(change) = todo else {
                continue;
            };
            match *change {
                Change::Volume(volume) => shown.volume = shown.volume.and(Some(volume)),
                Change::Quality(quality) => shown.quality = quality,
                Change::Joint(on) => shown.joint = on,
                Change::Reserve(reserve) => shown.reserve = reserve,
                Change::Order { list, order } => shown.orders[usize::from(list)] = order,
                Change::Sleep(minutes) => shown.sleep = minutes,
            }
        }
        Some(shown)
    }

    /// The keys of a playlist's songs, in its order. None: not read yet.
    pub fn list(&self, list: u8) -> Option<Vec<u64>> {
        let mut keys = self.lists.get(usize::from(list))?.clone()?;
        for todo in self.wanted() {
            if let Todo::Edit(which, edit) = todo
                && *which == list
            {
                edit.carry_out(&mut keys);
            }
        }
        Some(keys)
    }

    /// The headphones that the band knows or has found, and the connection.
    pub fn headphones(&self) -> Option<(Link, &[Headphones])> {
        let (link, headphones) = self.headphones.as_ref()?;
        Some((*link, headphones))
    }

    /// Headphones that are to be called or that are hanging up because the person wants that.
    pub fn is_wanted(&self, address: Address) -> bool {
        self.wanted()
            .any(|todo| *todo == Todo::Wish(Wish::Connect(address)))
    }

    pub fn problem(&self) -> Option<Problem> {
        self.problem
    }

    fn wanted(&self) -> impl Iterator<Item = &Todo> {
        let now = self.asked.iter().filter_map(|asked| match &asked.ask {
            Ask::Do(todo) => Some(todo),
            _ => None,
        });
        now.chain(&self.todo)
    }

    /// Whether [`Desk::next`] has to be asked again soon, even if nothing happens.
    pub fn busy(&self, tab: Tab, now: u64) -> bool {
        self.asked.is_some()
            || !self.todo.is_empty()
            || tab != Tab::Songs && self.problem.is_none() && now < self.awake_until
    }

    // ---- what the person does ----

    /// Somebody is there. The page is kept up to date for a while, beginning now.
    pub fn wake(&mut self, now: u64) {
        (self.awake_until, self.look_at) = (now + AWAKE_MS, now);
        if self.problem.take().is_some() {
            (self.tries, self.pause_until) = (0, now);
        }
    }

    /// Everything is read again: songs or playlists may have changed.
    pub fn read_again(&mut self) {
        self.stale = [true; PLAYLISTS];
    }

    pub fn change(&mut self, change: Change, now: u64) {
        self.wake(now);
        // Only the last value of a setting counts.
        let same = |todo: &Todo| match (todo, change) {
            (Todo::Change(Change::Order { list, .. }), Change::Order { list: other, .. }) => {
                *list == other
            }
            (Todo::Change(old), new) => std::mem::discriminant(old) == std::mem::discriminant(&new),
            _ => false,
        };
        self.todo.retain(|todo| !same(todo));
        self.todo.push_back(Todo::Change(change));
    }

    pub fn edit(&mut self, list: u8, edit: Edit, now: u64) {
        self.wake(now);
        // Several ticks in a row become one message.
        match (self.todo.back_mut(), edit) {
            (Some(Todo::Edit(last, Edit::Add(old))), Edit::Add(new)) if *last == list => {
                old.extend(new);
            }
            (Some(Todo::Edit(last, Edit::Remove(old))), Edit::Remove(new)) if *last == list => {
                old.extend(new);
            }
            (_, edit) => self.todo.push_back(Todo::Edit(list, edit)),
        }
    }

    pub fn wish(&mut self, wish: Wish, now: u64) {
        self.wake(now);
        // A new one takes the place of those that have not begun.
        self.todo.retain(|todo| !matches!(todo, Todo::Wish(_)));
        if let Wish::Connect(address) = wish
            && self.others_are_active(address)
        {
            self.todo.push_back(Todo::Wish(Wish::Disconnect));
        }
        self.hang_up_until = None;
        self.todo.push_back(Todo::Wish(wish));
    }

    /// Nobody can be called before the others have hung up.
    fn others_are_active(&self, address: Address) -> bool {
        let Some((link, headphones)) = &self.headphones else {
            return false;
        };
        [Connection::Connected, Connection::Connecting].contains(&link.connection)
            && !headphones
                .iter()
                .any(|one| one.active && one.address == address)
    }

    // ---- what happens ----

    /// The next question, with this number, if there is one now.
    pub fn next(&mut self, tab: Tab, number: u8, now: u64) -> Option<Message> {
        if let Some(asked) = &self.asked {
            let late = match asked.since {
                Some(since) => now >= since + ANSWER_MS,
                None => now >= asked.at + CONSENT_MS,
            };
            if late {
                self.lost(Missing::Player, now);
            }
            return None;
        }
        if now < self.pause_until || self.problem.is_some() {
            return None;
        }
        let ask = self.to_do(now).or_else(|| self.to_look_at(tab, now))?;
        let message = match &ask {
            Ask::Settings => wire::request(number, &Request::Settings),
            Ask::Headphones => wire::request(number, &Request::Headphones),
            Ask::Playlist { list, from } => {
                let (list, from) = (*list, *from);
                wire::request(number, &Request::Playlist { list, from })
            }
            Ask::Do(Todo::Change(change)) => wire::request(number, &Request::Change(*change)),
            Ask::Do(Todo::Wish(wish)) => wire::request(number, &Request::Wish(*wish)),
            Ask::Do(Todo::Edit(list, edit)) => match edit {
                Edit::Add(keys) => wire::edit_list(number, *list, true, keys.iter().copied()),
                Edit::Remove(keys) => wire::edit_list(number, *list, false, keys.iter().copied()),
                Edit::Move { key, to } => {
                    let edit = wire::Edit::Move { key: *key, to: *to };
                    wire::request(number, &Request::Edit { list: *list, edit })
                }
            },
        };
        self.asked = Some(Asked {
            number,
            ask,
            at: now,
            since: None,
        });
        Some(message)
    }

    fn to_do(&mut self, now: u64) -> Option<Ask> {
        if let Some(Todo::Wish(Wish::Connect(address))) = self.todo.front()
            && self.others_are_active(*address)
        {
            let until = *self.hang_up_until.get_or_insert(now + HANG_UP_MS);
            if now >= until {
                self.todo.pop_front();
                self.problem = Some(Problem::Refused(Trouble::Busy.into()));
                return None;
            }
            self.pause_until = now + WATCH_EVERY_MS;
            return Some(Ask::Headphones);
        }
        let mut todo = self.todo.pop_front()?;
        // What does not fit into one message goes into the next one.
        if let Todo::Edit(list, Edit::Add(keys) | Edit::Remove(keys)) = &mut todo
            && keys.len() > MOST_KEYS
        {
            let (list, rest) = (*list, keys.split_off(MOST_KEYS));
            let rest = match &todo {
                Todo::Edit(_, Edit::Add(_)) => Edit::Add(rest),
                _ => Edit::Remove(rest),
            };
            self.todo.push_front(Todo::Edit(list, rest));
        }
        Some(Ask::Do(todo))
    }

    fn to_look_at(&mut self, tab: Tab, now: u64) -> Option<Ask> {
        if tab == Tab::Songs || now >= self.awake_until {
            return None;
        }
        if tab == Tab::Playlists && self.settings.is_some() {
            if let Some((list, keys)) = &self.reading {
                let (list, from) = (*list, keys.len() as u16);
                return Some(Ask::Playlist { list, from });
            }
            let mut lists = (0..).zip(&self.stale);
            if let Some((list, _)) = lists.find(|(_, stale)| **stale) {
                return Some(Ask::Playlist { list, from: 0 });
            }
        }
        if now < self.look_at {
            return None;
        }
        Some(if tab == Tab::Headphones {
            Ask::Headphones
        } else {
            Ask::Settings
        })
    }

    /// What became of the message with this number.
    pub fn sent(&mut self, number: u8, result: Result<(), Missing>, now: u64) {
        let Some(asked) = self.asked.as_mut().filter(|asked| asked.number == number) else {
            return;
        };
        match result {
            Ok(()) => asked.since = Some(now),
            Err(missing) => self.lost(missing, now),
        }
    }

    /// Asking again is harmless, but not without end.
    fn lost(&mut self, missing: Missing, now: u64) {
        // Whoever said no is not asked again before they click.
        let last = missing == Missing::Permission;
        self.again(Problem::Lost(missing), last, now);
    }

    /// The same question once more after a pause, or an end with this problem.
    fn again(&mut self, problem: Problem, last: bool, now: u64) {
        let Some(asked) = self.asked.take() else {
            return;
        };
        self.tries += 1;
        if last || self.tries >= TRIES {
            return self.give_up(problem);
        }
        if let Ask::Do(todo) = asked.ask {
            self.todo.push_front(todo);
        } else {
            self.look_at = now;
        }
        self.pause_until = now + PAUSE_MS;
    }

    /// Nothing more is done until the person clicks.
    fn give_up(&mut self, problem: Problem) {
        (self.asked, self.tries) = (None, 0);
        self.todo.clear();
        (self.volume, self.hang_up_until, self.reading) = (None, None, None);
        self.problem = Some(problem);
    }

    /// An answer. Nothing happens if it belongs to another question.
    pub fn heard(&mut self, number: u8, answer: &Answer, now: u64) {
        let fits = |asked: &Asked| {
            asked.number == number
                && match answer {
                    Answer::Settings(_) => {
                        matches!(asked.ask, Ask::Settings | Ask::Do(Todo::Change(_)))
                    }
                    Answer::Headphones(_) => {
                        matches!(asked.ask, Ask::Headphones | Ask::Do(Todo::Wish(_)))
                    }
                    Answer::Playlist(part) => match &asked.ask {
                        Ask::Playlist { list, .. } | Ask::Do(Todo::Edit(list, _)) => {
                            *list == part.list
                        }
                        _ => false,
                    },
                    Answer::Refused(_) => true,
                    Answer::Hello(_)
                    | Answer::List(_)
                    | Answer::Transfer { .. }
                    | Answer::Delete { .. } => false,
                }
        };
        if let Answer::Refused(outcome) = answer {
            if self.asked.as_ref().is_some_and(fits) {
                self.refused(*outcome, now);
            }
            return;
        }
        let Some(asked) = self.asked.take_if(|asked| fits(asked)) else {
            return;
        };
        self.tries = 0;
        match answer {
            Answer::Settings(settings) => {
                self.look_at = now + LOOK_EVERY_MS;
                if let Ask::Do(Todo::Change(Change::Volume(volume))) = asked.ask {
                    // Then the band knows what the headphones made of it.
                    self.look_at = now + VOLUME_MS;
                    self.volume = Some((volume, self.look_at));
                }
                if self
                    .settings
                    .is_none_or(|old| old.edition != settings.edition)
                {
                    self.read_again();
                }
                if let Some((link, _)) = &mut self.headphones {
                    *link = settings.link;
                }
                self.settings = Some(*settings);
            }
            Answer::Headphones(headphones) => {
                let all = headphones.iter().map(|one| Headphones {
                    address: one.address,
                    name: one.name.to_owned(),
                    paired: one.paired,
                    last: one.last,
                    active: one.active,
                    signal: one.signal,
                });
                self.headphones = Some((headphones.link, all.collect()));
                // Nothing that somebody wishes is over at once.
                let link = headphones.link;
                let moves = link.searching || link.connection == Connection::Connecting;
                let every = if moves || matches!(asked.ask, Ask::Do(_)) {
                    WATCH_EVERY_MS
                } else {
                    LOOK_EVERY_MS
                };
                self.look_at = now + every;
                if let Some(settings) = &mut self.settings {
                    settings.link = headphones.link;
                }
            }
            Answer::Playlist(part) => {
                let before = self.reading.take();
                let mut keys = match before {
                    Some((list, keys))
                        if list == part.list && keys.len() == usize::from(part.first) =>
                    {
                        keys
                    }
                    _ if part.first == 0 => Vec::new(),
                    _ => return, // It is still stale, and read from its beginning.
                };
                keys.extend(part.keys.iter());
                let list = usize::from(part.list);
                let whole = keys.len() >= part.songs.into() || part.keys.iter().len() == 0;
                self.stale[list] = !whole;
                if whole {
                    self.lists[list] = Some(keys);
                } else {
                    self.reading = Some((part.list, keys));
                }
            }
            _ => {}
        }
    }

    fn refused(&mut self, outcome: Outcome, now: u64) {
        let problem = Problem::Refused(outcome);
        if outcome == Trouble::Busy.into() {
            return self.again(problem, false, now);
        }
        // A full list has taken what it could.
        if outcome.status == Status::Full {
            self.read_again();
        }
        self.give_up(problem);
    }
}
