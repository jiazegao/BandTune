//! The player's rules: which song is next, where a paused song goes on, when
//! the sleep timer ends. It holds no sound and no files; every call answers
//! what the caller has to do.
//!
//! Songs are numbers from 0 to `count - 1`. Times are milliseconds. `now_ms`
//! is a clock that wraps around after 49 days.

pub const MAX_SONGS: u16 = 512;
/// Bytes of [`Player::save`].
pub const SAVED: usize = 16;

/// After this, `previous` goes to the start of the song, not to the one before.
const RESTART_AFTER_MS: u32 = 3_000;
/// Skipping past the end of a paused song stops this long before the end.
const BEFORE_END_MS: u32 = 1_000;
/// So many songs in a row that cannot be read end the music.
const MAX_FAILURES: u16 = 5;
const MINUTE_MS: u32 = 60_000;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Order {
    /// Stops after the last song.
    #[default]
    InOrder,
    RepeatAll,
    RepeatOne,
    Shuffle,
}

impl Order {
    /// In order, repeat all, repeat one, shuffle, and round again.
    pub fn next(self) -> Self {
        match self {
            Self::InOrder => Self::RepeatAll,
            Self::RepeatAll => Self::RepeatOne,
            Self::RepeatOne => Self::Shuffle,
            Self::Shuffle => Self::InOrder,
        }
    }

    pub fn from_number(number: u8) -> Option<Self> {
        Some(match number {
            0 => Self::InOrder,
            1 => Self::RepeatAll,
            2 => Self::RepeatOne,
            3 => Self::Shuffle,
            _ => return None,
        })
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Stopped,
    Playing,
    Paused,
}

/// What the caller has to do now.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Do {
    Nothing,
    /// Play this song from this position, in place of whatever plays now.
    Start {
        song: u16,
        at_ms: u32,
    },
    /// Silence now. [`Player::toggle`] goes on from the same place.
    Pause,
    /// Silence now, and nothing to go on with.
    Stop,
}

pub struct Player {
    state: State,
    order: Order,
    count: u16,
    /// The current song, below `count`. While there are no songs, one that was
    /// restored waits here for them.
    song: u16,
    place_ms: u32,
    /// Songs in a row that could not be read.
    failures: u16,
    /// What the sleep timer was last set to, in minutes. 0: off.
    sleep: u8,
    sleep_end_ms: u32,
    /// The music began since `tick` or `next_sleep` last saw the clock.
    resumed: bool,
    shuffle: Shuffle,
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    // All zero, so that a static player takes no room in the module's file.
    pub const fn new() -> Self {
        Self {
            state: State::Stopped,
            order: Order::InOrder,
            count: 0,
            song: 0,
            place_ms: 0,
            failures: 0,
            sleep: 0,
            sleep_end_ms: 0,
            resumed: false,
            shuffle: Shuffle::new(),
        }
    }

    /// The library was read again. `current` is where the current song is now,
    /// or None if it is gone. `seed` feeds the shuffle.
    pub fn library(&mut self, count: u16, current: Option<u16>, seed: u32) -> Do {
        let count = count.min(MAX_SONGS);
        if self.count == 0 && count == 0 {
            // Still no songs: a restored one goes on waiting for them.
            return Do::Nothing;
        }
        let current = match current {
            // The caller could not know of a song that was restored before
            // there was a library. So it is not gone: it counts.
            None if self.count == 0 => Some(self.song),
            current => current,
        };
        let found = current.filter(|song| *song < count);
        self.count = count;
        self.song = found.unwrap_or(0);
        let answer = if found.is_some() {
            Do::Nothing
        } else if self.state == State::Stopped {
            // A restored place belonged to the song that is gone.
            self.place_ms = 0;
            Do::Nothing
        } else {
            // A paused song, too: its file may still be open.
            self.stop()
        };
        self.shuffle.mix(self.count, seed);
        self.new_round();
        answer
    }

    /// The list that plays was changed. `now` tells where a song is in it now, or None if it was
    /// taken out. What is still in the list goes on as if nothing had happened. If the current song
    /// was taken out, the one after it takes over, as with Next; but silence stays silence.
    pub fn list_changed(&mut self, count: u16, now: impl Fn(u16) -> Option<u16>) -> Do {
        let (old, was) = (self.count, self.song);
        let count = count.min(MAX_SONGS);
        let now = |song: u16| now(song).filter(|song| *song < count);
        self.count = count;
        self.shuffle.follow(count, now);
        if was < old
            && let Some(song) = now(was)
        {
            self.song = song;
            return Do::Nothing;
        }
        self.song = if count != 0 && self.order == Order::Shuffle {
            self.shuffle.forward()
        } else {
            (was.saturating_add(1)..old).find_map(now).unwrap_or(0)
        };
        match self.state {
            State::Playing if count != 0 => self.start(self.song, 0),
            State::Stopped => {
                self.place_ms = 0;
                Do::Nothing
            }
            // A paused song, too: its file may still be open.
            _ => self.stop(),
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// The song that plays, is paused, or would start with Play.
    pub fn current(&self) -> Option<u16> {
        (self.count > 0).then_some(self.song)
    }

    /// Where a paused song goes on.
    pub fn place_ms(&self) -> u32 {
        self.place_ms
    }

    pub fn order(&self) -> Order {
        self.order
    }

    /// Whole minutes until the sleep timer pauses the music, at least 1.
    pub fn sleep_minutes(&self, now_ms: u32) -> Option<u16> {
        let left_ms = self.sleep_left(now_ms);
        // Rounded up: a timer that was just set shows what it was set to.
        let minutes = left_ms.div_ceil(MINUTE_MS) as u16;
        (left_ms > 0).then_some(minutes.min(u16::from(self.sleep)))
    }

    /// A song was picked from the list.
    pub fn play(&mut self, song: u16) -> Do {
        if song >= self.count {
            return Do::Nothing;
        }
        if self.order == Order::Shuffle {
            self.shuffle.pick(song);
        }
        self.start(song, 0)
    }

    /// The play/pause button. Starts the current song, or the first one.
    pub fn toggle(&mut self, position_ms: u32) -> Do {
        if self.count == 0 {
            return Do::Nothing;
        }
        if self.state == State::Playing {
            return self.pause(position_ms);
        }
        self.start(self.song, self.place_ms)
    }

    /// The next song by hand: never stops at the end, never repeats one song.
    pub fn next(&mut self) -> Do {
        if self.count == 0 {
            return Do::Nothing;
        }
        let song = if self.order == Order::Shuffle {
            self.shuffle.forward()
        } else {
            let next = self.song + 1;
            if next < self.count { next } else { 0 }
        };
        self.start(song, 0)
    }

    /// Back to the start of the song, or to the one before within 3 seconds.
    pub fn previous(&mut self, position_ms: u32) -> Do {
        if self.count == 0 {
            return Do::Nothing;
        }
        let position_ms = if self.state == State::Playing {
            position_ms
        } else {
            self.place_ms
        };
        let song = if position_ms > RESTART_AFTER_MS {
            self.song
        } else if self.order == Order::Shuffle {
            self.shuffle.back()
        } else if self.song > 0 {
            self.song - 1
        } else {
            self.count - 1
        };
        self.start(song, 0)
    }

    /// Jumps inside the song; past its end is the next song. Works while paused.
    pub fn skip(&mut self, by_ms: i32, position_ms: u32, length_ms: u32) -> Do {
        let from_ms = match self.state {
            State::Stopped => return Do::Nothing,
            State::Playing => position_ms,
            State::Paused => self.place_ms,
        };
        let to_ms = from_ms.saturating_add_signed(by_ms);
        // A length of 0 is unknown.
        let past_end = length_ms > 0 && to_ms >= length_ms;
        if self.state == State::Playing {
            return if past_end {
                self.next()
            } else {
                self.start(self.song, to_ms)
            };
        }
        self.place_ms = if past_end {
            length_ms.saturating_sub(BEFORE_END_MS)
        } else {
            to_ms
        };
        Do::Nothing
    }

    pub fn stop(&mut self) -> Do {
        self.state = State::Stopped;
        self.place_ms = 0;
        Do::Stop
    }

    /// In order, repeat all, repeat one, shuffle, and round again.
    pub fn next_order(&mut self) {
        self.set_order(self.order.next());
    }

    /// Every list has an order of its own; this is the one of the list that
    /// plays now.
    pub fn set_order(&mut self, order: Order) {
        if order != self.order {
            self.order = order;
            self.new_round();
        }
    }

    /// Off, 15, 30, 60, 90 minutes, and round again.
    pub fn next_sleep(&mut self, now_ms: u32) {
        let running = self.sleep_left(now_ms) > 0;
        let next = match self.sleep {
            15 if running => 30,
            30 if running => 60,
            60 if running => 90,
            90 if running => 0,
            _ => 15,
        };
        self.set_sleep(next, now_ms);
    }

    /// The sleep timer starts now, with at most 90 minutes. 0 switches it off.
    pub fn set_sleep(&mut self, minutes: u8, now_ms: u32) {
        self.sleep = minutes.min(90);
        self.sleep_end_ms = now_ms.wrapping_add(u32::from(self.sleep) * MINUTE_MS);
        self.resumed = false;
    }

    /// The song came to its end by itself.
    pub fn ended(&mut self) -> Do {
        if self.state == State::Playing && self.order == Order::RepeatOne {
            return self.start(self.song, 0);
        }
        self.follow(0)
    }

    /// The song that [`Player::ended`] would start now.
    pub fn coming(&self) -> Option<u16> {
        if self.state != State::Playing || self.count == 0 {
            return None;
        }
        let next = self.song + 1;
        match self.order {
            Order::RepeatOne => Some(self.song),
            Order::Shuffle => Some(self.shuffle.coming()),
            _ if next < self.count => Some(next),
            Order::InOrder => None,
            Order::RepeatAll => Some(0),
        }
    }

    /// The listener still hears the end of the song that [`Player::ended`] was about, and wants
    /// something now. That is meant for this song, so the rules go back to it. If nothing comes
    /// of it, `ended` has to be asked once more.
    pub fn back_to(&mut self, song: u16) {
        if song >= self.count {
            return;
        }
        if self.order == Order::Shuffle && song != self.song {
            // One step back on the path, unless that has become another one since.
            if self.shuffle.back() != song {
                self.shuffle.begin(song, true);
            }
            self.shuffle.played = self.shuffle.played.max(1);
        }
        self.song = song;
        self.state = State::Playing;
    }

    /// The headphones have lost what they held: the song goes on from where the listener was.
    pub fn again(&mut self, position_ms: u32) -> Do {
        if self.state != State::Playing || self.count == 0 {
            return Do::Nothing;
        }
        self.place_ms = position_ms;
        Do::Start {
            song: self.song,
            at_ms: position_ms,
        }
    }

    /// The song could not be read: tries the next one, but not forever.
    pub fn failed(&mut self) -> Do {
        self.follow(self.failures + 1)
    }

    /// The headphones are gone: keep the place, so that Play goes on there.
    pub fn lost(&mut self, position_ms: u32) -> Do {
        self.pause(position_ms)
    }

    /// Call about once a second while music plays; ends the sleep timer.
    pub fn tick(&mut self, now_ms: u32, position_ms: u32) -> Do {
        let resumed = core::mem::take(&mut self.resumed);
        if self.sleep == 0 || self.sleep_left(now_ms) > 0 {
            return Do::Nothing;
        }
        self.sleep = 0;
        if resumed {
            // It ran out in silence. Whoever pressed Play since then wants to
            // hear music, not a pause after one second.
            return Do::Nothing;
        }
        self.pause(position_ms)
    }

    /// Order, song and place, to go on after a restart. The sleep timer is not kept.
    pub fn save(&self, position_ms: u32) -> [u8; SAVED] {
        let place_ms = if self.state == State::Playing {
            position_ms
        } else {
            self.place_ms
        };
        to_bytes(self.order, self.song, place_ms)
    }

    /// Takes back what [`Player::save`] gave; ignores anything else. Always
    /// leaves the player stopped or paused, never playing.
    pub fn restore(&mut self, saved: &[u8]) {
        if self.state == State::Playing {
            self.state = State::Paused;
        }
        let &[_, _, _, _, order, _, s0, s1, p0, p1, p2, p3, _, _, _, _] = saved else {
            return;
        };
        let Some(order) = Order::from_number(order) else {
            return;
        };
        let song = u16::from_le_bytes([s0, s1]);
        let place_ms = u32::from_le_bytes([p0, p1, p2, p3]);
        // Version, checksum and all the rest have to be what `save` writes.
        if song >= MAX_SONGS || *saved != to_bytes(order, song, place_ms) {
            return;
        }
        self.stop();
        self.order = order;
        self.song = 0;
        // A song that is not in the library cannot come back, only the order.
        if song < self.count || self.count == 0 {
            self.song = song;
            self.place_ms = place_ms;
        }
        self.new_round();
    }

    fn start(&mut self, song: u16, at_ms: u32) -> Do {
        self.resumed |= self.state != State::Playing;
        self.state = State::Playing;
        self.song = song;
        self.place_ms = at_ms;
        // `follow` goes on counting; after a pause or a button it starts anew.
        self.failures = 0;
        // Now at the latest the current song counts as played in its round.
        self.shuffle.played = self.shuffle.played.max(1);
        Do::Start { song, at_ms }
    }

    fn pause(&mut self, position_ms: u32) -> Do {
        if self.state != State::Playing {
            return Do::Nothing;
        }
        self.state = State::Paused;
        self.place_ms = position_ms;
        Do::Pause
    }

    /// What comes by itself after a song, except with repeat one. `failures`
    /// counts the songs in a row that could not be read, this one included.
    fn follow(&mut self, failures: u16) -> Do {
        // A late report about a song that was paused or stopped starts nothing.
        if self.state != State::Playing {
            return Do::Nothing;
        }
        if self.order == Order::InOrder && self.song + 1 >= self.count {
            self.song = 0;
            return self.stop();
        }
        if failures >= self.count.min(MAX_FAILURES) {
            return self.stop();
        }
        let answer = self.next();
        self.failures = failures;
        answer
    }

    /// The shuffle starts again with the current song.
    fn new_round(&mut self) {
        let started = self.state != State::Stopped;
        self.shuffle.begin(self.song, started);
    }

    /// Milliseconds until the sleep timer ends; 0 if it is off or has ended.
    fn sleep_left(&self, now_ms: u32) -> u32 {
        let left_ms = self.sleep_end_ms.wrapping_sub(now_ms);
        // After the end this wraps around to far more than was ever set. The
        // spare minute is for a clock that was read just before the timer was
        // set, but arrives here after it.
        if self.sleep == 0 || left_ms > 91 * MINUTE_MS {
            0
        } else {
            left_ms
        }
    }
}

/// What [`Player::save`] gives; little endian.
///
/// | Bytes | |
/// |---|---|
/// | 0, 4 bytes | `BPS1`, the digit is the version |
/// | 4, u8 | order, as in [`Order`] from 0 |
/// | 5, u8 | zero |
/// | 6, u16 | current song |
/// | 8, u32 | its place in milliseconds |
/// | 12, u32 | FNV-1a checksum of the bytes before it |
fn to_bytes(order: Order, song: u16, place_ms: u32) -> [u8; SAVED] {
    let mut saved = [0; SAVED];
    saved[..4].copy_from_slice(b"BPS1");
    saved[4] = order as u8;
    saved[6..8].copy_from_slice(&song.to_le_bytes());
    saved[8..12].copy_from_slice(&place_ms.to_le_bytes());
    let sum = saved[..12].iter().fold(0x811c_9dc5_u32, |sum, byte| {
        (sum ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
    });
    saved[12..].copy_from_slice(&sum.to_le_bytes());
    saved
}

/// The path through the shuffled songs: a ring that holds every song once.
///
/// The songs of the running round lie side by side in it: `played` songs up to
/// the current one, and `ahead` songs after it if the listener went back. The
/// next one is drawn from all the others when it is needed. So a new round
/// takes no time, and what played before it is still there to go back to.
///
/// With an empty library only `mix`, `follow` and `begin` may be called.
struct Shuffle {
    ring: [u16; MAX_SONGS as usize],
    count: u16,
    /// Where the current song is in the ring.
    at: u16,
    /// 0: even the current song has not been started yet.
    played: u16,
    ahead: u16,
    random: u32,
}

impl Shuffle {
    const fn new() -> Self {
        Self {
            ring: [0; MAX_SONGS as usize],
            count: 0,
            at: 0,
            played: 0,
            ahead: 0,
            random: 0,
        }
    }

    /// Puts all songs into a new random order.
    fn mix(&mut self, count: u16, seed: u32) {
        self.count = count;
        // Similar seeds have to give different orders, and a generator that
        // is zero stays zero.
        self.random = (seed ^ 0x5bd1_e995).wrapping_mul(0x9e37_79b1).max(1);
        for (place, song) in self.ring.iter_mut().zip(0..count) {
            *place = song;
        }
        self.begin(0, true);
        for _ in 1..count {
            self.forward();
        }
    }

    /// The songs have other numbers now: `now` tells them, or None for those that are gone.
    /// Numbers that none of them has belong to new songs. The round goes on: what it has played
    /// stays played, and the new songs are still to come. If the current song is gone, the path
    /// ends with the one before it, and [`Shuffle::forward`] has to be next.
    fn follow(&mut self, count: u16, now: impl Fn(u16) -> Option<u16>) {
        let old = usize::from(self.count).min(self.ring.len());
        if old != 0 {
            // From the song after the current one once around: those that the listener went back
            // over, those still to come, those played before, and at last the current one.
            self.ring[..old].rotate_left((usize::from(self.at) + 1) % old);
        }
        let (ahead, current) = (usize::from(self.ahead), old.saturating_sub(1));
        let path = current - usize::from(self.played.saturating_sub(1)).min(current);
        let mut there = [0_u32; MAX_SONGS as usize / 32];
        // How many songs are left: of all, of those to go over again, of those played before.
        let (mut kept, mut again, mut before, mut stays) = (0, 0, 0, false);
        for step in 0..old {
            let Some(song) = now(self.ring[step]).filter(|song| *song < count) else {
                continue;
            };
            let (word, bit) = (usize::from(song / 32), 1 << (song % 32));
            if there[word] & bit != 0 {
                continue; // Every song is in the ring once, whatever `now` says.
            }
            there[word] |= bit;
            self.ring[kept] = song;
            kept += 1;
            again += usize::from(step < ahead);
            before += u16::from((path..current).contains(&step));
            stays = step == current;
        }
        // The new ones go to the front of those to come: the last of these is what played right
        // before this round.
        self.ring
            .copy_within(again..kept, again + usize::from(count) - kept);
        let new = (0..count).filter(|song| there[usize::from(song / 32)] & 1 << (song % 32) == 0);
        for (place, song) in self.ring[again..].iter_mut().zip(new) {
            *place = song;
        }
        self.count = count;
        self.at = count.saturating_sub(1);
        self.ahead = (again as u16).min(self.at);
        self.played = before + u16::from(stays && self.played != 0);
    }

    /// A new round that starts with this song.
    fn begin(&mut self, song: u16, started: bool) {
        self.at = self.find(song);
        self.played = u16::from(started);
        self.ahead = 0;
    }

    /// The next song of the round. After the last one a new round starts, with
    /// any song but the current one.
    fn forward(&mut self) -> u16 {
        if self.ahead > 0 {
            self.ahead -= 1;
        } else {
            let drawn;
            (drawn, self.played, self.random) = self.draw();
            self.swap(1, drawn);
        }
        self.played += 1;
        self.at = self.place(1);
        self.song(self.at)
    }

    /// The song that [`Shuffle::forward`] would go to now.
    fn coming(&self) -> u16 {
        let steps = if self.ahead > 0 { 1 } else { self.draw().0 };
        self.song(self.place(steps))
    }

    /// Draws one of the songs that this round, or else a new one, has not played
    /// yet: how many steps ahead it is, the songs played before it, and the state
    /// of the generator after that.
    fn draw(&self) -> (u16, u16, u32) {
        let (mut played, mut left) = (self.played, self.count - self.played);
        if left == 0 || played == 0 {
            (played, left) = (0, self.count - 1);
        }
        // Xorshift, by George Marsaglia.
        let mut random = self.random;
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        // From 0 to below `left`; 0 if there is none.
        let drawn = ((u64::from(random) * u64::from(left)) >> 32) as u16;
        (1 + drawn, played, random)
    }

    /// The song before. In front of a round's first song that is the last one
    /// of the round before, or at first any song; it then belongs to this round.
    fn back(&mut self) -> u16 {
        self.played = self.played.saturating_sub(1);
        self.ahead = (self.ahead + 1).min(self.count - 1);
        self.at = self.place(self.count - 1);
        self.song(self.at)
    }

    /// Goes to a song that was picked by hand. It moves to the place after the
    /// current one, and the round goes on from there.
    fn pick(&mut self, song: u16) {
        let place = self.find(song);
        // From 1 to `count`: the current song itself is a whole turn away.
        let steps = if place > self.at {
            place - self.at
        } else {
            place + self.count - self.at
        };
        if steps <= self.count - self.played {
            for step in (1..steps).rev() {
                self.swap(step, step + 1);
            }
            if steps <= self.ahead {
                self.ahead -= 1;
            }
            self.played += 1;
            self.at = self.place(1);
        } else {
            // This round has played it before: it only changes its place there.
            for step in steps..self.count {
                self.swap(step, step + 1);
            }
        }
    }

    fn find(&self, song: u16) -> u16 {
        let place = self.ring.iter().position(|other| *other == song);
        place.unwrap_or(0) as u16
    }

    /// The place this many steps after the current song, at most `count`.
    fn place(&self, steps: u16) -> u16 {
        let place = self.at + steps;
        if place < self.count {
            place
        } else {
            place - self.count
        }
    }

    fn song(&self, place: u16) -> u16 {
        self.ring[usize::from(place) % self.ring.len()]
    }

    /// Swaps the songs that are so many steps after the current one.
    fn swap(&mut self, a: u16, b: u16) {
        let size = self.ring.len();
        let (a, b) = (usize::from(self.place(a)), usize::from(self.place(b)));
        self.ring.swap(a % size, b % size);
    }
}
