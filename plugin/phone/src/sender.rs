//! Sends one song.
//!
//! [`Upload`] only decides what happens next. Its owner carries it out: it sends what
//! [`Upload::step`] hands out, says what became of it, and passes on what the band says.
//!
//! The order is Begin, Data, Finish. Whatever goes wrong in between, the way back is
//! always the same: wait until nothing is under way any more, then Begin again. The band
//! answers how much it has, and from there it goes on.

use std::collections::BTreeSet;

use band_upload::wire::{self, Answer, Message, News, Outcome, Plan, Request, Status};

/// AstroBox gives up on a message after 5 seconds. An answer comes right after it.
const ANSWER_MS: u64 = 3_000;
/// The pause before trying again.
const PAUSE_MS: u64 = 1_500;
/// So long nothing may get through before the upload is given up.
pub const PATIENCE_MS: u64 = 120_000;
/// The plugin asks every second. Such a gap means that AstroBox was asleep, as an iPad
/// does with apps in the background. That time does not count.
const ASLEEP_MS: u64 = 10_000;
/// How often a wish to stop is repeated. After that the band finds out by itself.
const STOP_TRIES: u32 = 3;

/// Goes with a message, and comes back with what became of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ticket {
    Request(u8),
    Piece(u32),
}

pub enum Step {
    /// Send this, then call [`Upload::sent`]. Others may be under way already.
    Send(Message, Ticket),
    /// Nothing to do before something happens, or before this time.
    Wait(Option<u64>),
    Over(Result<u32, Problem>),
}

/// Why a song did not get onto the band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Stopped,
    /// Nothing got through for too long. The word is what was missing last.
    Lost(Missing),
    /// The band said no.
    Refused(Outcome),
}

/// What stands between the phone and the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    Connection,
    /// Canopus runs on the band, but BandTune is not installed there.
    Player,
    /// BandTune is installed, but it does not run.
    Receiver,
    /// The person did not allow AstroBox to do it.
    Permission,
}

impl Missing {
    /// AstroBox explains itself in words only.
    pub fn from_text(text: &str) -> Self {
        let has = |word| text.contains(word);
        if has("permission denied") {
            Self::Permission
        } else if has("not listening") {
            Self::Receiver
        } else if has("not installed") || has("does not support") {
            Self::Player
        } else {
            Self::Connection
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Begin,
    Data,
    /// Something went wrong. Begins again once nothing is under way and it is time.
    Settle {
        until: u64,
    },
    Finish,
    Stop {
        tries: u32,
    },
    Over(Result<u32, Problem>),
}

/// The request that waits for its answer.
#[derive(Clone, Copy)]
struct Asked {
    number: u8,
    /// When it was acknowledged. None: it is still under way.
    since: Option<u64>,
}

pub struct Upload {
    stream: Vec<u8>,
    plan: Plan,
    sum: u32,
    /// Checksum of the record, for a band that may have the song already.
    song: u32,
    /// The band was asked to finish, and nobody knows what came of it.
    again: bool,
    state: State,
    asked: Option<Asked>,
    number: u8,
    /// How many Data messages the band wants to have under way.
    pace: u32,
    /// Every piece before this one has arrived.
    lowest: u32,
    /// These have arrived as well, ahead of others.
    early: BTreeSet<u32>,
    next: u32,
    under_way: u32,
    /// When something last got through, and what has been missing since then.
    alive: u64,
    missing: Option<Missing>,
    damaged: bool,
    /// When [`Upload::step`] was last called.
    awake: u64,
}

impl Upload {
    /// `stream` is the song as [`wire`] describes it, `plan` where its parts are.
    pub fn new(stream: Vec<u8>, plan: Plan, now: u64) -> Self {
        assert_eq!(stream.len(), plan.total() as usize);
        let sum = wire::Checksum::of(&stream);
        let song = wire::Checksum::of(&stream[..wire::RECORD]);
        Self {
            stream,
            plan,
            sum,
            song,
            again: false,
            state: State::Begin,
            asked: None,
            number: 0,
            pace: 1,
            lowest: 0,
            early: BTreeSet::new(),
            next: 0,
            under_way: 0,
            alive: now,
            missing: None,
            damaged: false,
            awake: now,
        }
    }

    /// Bytes that have arrived, and bytes in all.
    pub fn progress(&self) -> (u32, u32) {
        (self.plan.piece(self.lowest).0, self.plan.total())
    }

    /// Why nothing gets through right now. None while all is well.
    pub fn missing(&self) -> Option<Missing> {
        self.missing
    }

    /// The band wants it slowly, because music plays there or its screen is on.
    pub fn slow(&self) -> bool {
        self.state == State::Data && self.pace < 15
    }

    /// Ends the upload, and nothing of it stays on the band.
    pub fn stop(&mut self) {
        if !matches!(self.state, State::Over(_) | State::Stop { .. }) {
            self.state = State::Stop { tries: 0 };
            self.asked = None;
        }
    }

    pub fn step(&mut self, now: u64) -> Step {
        let gap = now.saturating_sub(self.awake);
        if gap >= ASLEEP_MS {
            self.alive += gap;
        }
        self.awake = now;
        loop {
            if !matches!(self.state, State::Over(_)) && now >= self.alive + PATIENCE_MS {
                let missing = self.missing.unwrap_or(Missing::Connection);
                self.state = State::Over(Err(Problem::Lost(missing)));
            }
            match self.state {
                State::Over(result) => return Step::Over(result),
                State::Data if self.lowest >= self.plan.pieces() => self.state = State::Finish,
                State::Data => {
                    let end = self.plan.pieces().min(self.lowest + self.pace);
                    if self.next >= end {
                        return Step::Wait(None);
                    }
                    let (piece, (at, len)) = (self.next, self.plan.piece(self.next));
                    self.next += 1;
                    self.under_way += 1;
                    let bytes = &self.stream[at as usize..at as usize + len];
                    let data = Request::Data { piece, bytes };
                    let message = wire::request(wire::tag(self.sum), &data);
                    return Step::Send(message, Ticket::Piece(piece));
                }
                State::Settle { .. } if self.under_way != 0 => return Step::Wait(None),
                State::Settle { until } if now < until => return Step::Wait(Some(until)),
                State::Settle { .. } => self.state = State::Begin,
                State::Begin | State::Finish | State::Stop { .. } => match self.asked {
                    None => return self.ask(),
                    Some(Asked { since: None, .. }) => return Step::Wait(None),
                    Some(Asked {
                        since: Some(since), ..
                    }) => {
                        if now < since + ANSWER_MS {
                            return Step::Wait(Some(since + ANSWER_MS));
                        }
                        self.asked = None;
                        self.try_stop();
                    }
                },
            }
        }
    }

    fn ask(&mut self) -> Step {
        let sum = self.sum;
        let request = match self.state {
            State::Finish => {
                self.again = true;
                Request::Finish { sum }
            }
            State::Stop { .. } => Request::Cancel { sum },
            _ => {
                let (plan, song, again) = (self.plan, self.song, self.again);
                Request::Begin {
                    sum,
                    plan,
                    song,
                    again,
                }
            }
        };
        self.number = self.number.wrapping_add(1);
        self.asked = Some(Asked {
            number: self.number,
            since: None,
        });
        Step::Send(
            wire::request(self.number, &request),
            Ticket::Request(self.number),
        )
    }

    /// Counts the tries to stop. The band forgets an unfinished song by itself, too.
    fn try_stop(&mut self) {
        if let State::Stop { tries } = &mut self.state {
            *tries += 1;
            if *tries >= STOP_TRIES {
                self.state = State::Over(Err(Problem::Stopped));
            }
        }
    }

    fn settle(&mut self, now: u64) {
        self.state = State::Settle {
            until: now + PAUSE_MS,
        };
        self.asked = None;
    }

    /// What became of a message: AstroBox's own words if it did not arrive.
    pub fn sent(&mut self, ticket: Ticket, result: Result<(), String>, now: u64) {
        if let Ticket::Piece(_) = ticket {
            self.under_way -= 1;
        }
        match (ticket, result) {
            (ticket, Err(text)) => {
                let missing = Missing::from_text(&text);
                self.missing = Some(missing);
                if missing == Missing::Permission {
                    // Another try would only ask the person again who has just said no.
                    self.state = match self.state {
                        State::Over(result) => State::Over(result),
                        State::Stop { .. } => State::Over(Err(Problem::Stopped)),
                        _ => State::Over(Err(Problem::Lost(missing))),
                    };
                    return;
                }
                match (ticket, self.state) {
                    (Ticket::Piece(_), State::Data) => self.settle(now),
                    (Ticket::Request(number), _) if self.waits_for(number) => {
                        if matches!(self.state, State::Stop { .. }) {
                            self.asked = None;
                            self.try_stop();
                        } else {
                            self.settle(now);
                        }
                    }
                    _ => {}
                }
            }
            (Ticket::Piece(piece), Ok(())) => {
                (self.alive, self.missing) = (now, None);
                // Results from before a new Begin do not count: `lowest` is what the band said.
                if self.state == State::Data && piece >= self.lowest {
                    self.early.insert(piece);
                    while self.early.remove(&self.lowest) {
                        self.lowest += 1;
                    }
                }
            }
            (Ticket::Request(number), Ok(())) => {
                if self.waits_for(number) {
                    self.asked = Some(Asked {
                        number,
                        since: Some(now),
                    });
                }
            }
        }
    }

    fn waits_for(&self, number: u8) -> bool {
        self.asked.is_some_and(|asked| asked.number == number)
    }

    /// Something the band said. Fine to call with anything.
    pub fn heard(&mut self, news: &News, now: u64) {
        match *news {
            News::Pace { tag, pace } if tag == wire::tag(self.sum) => self.set_pace(pace),
            News::Trouble { tag, pace, outcome } if tag == wire::tag(self.sum) => {
                self.set_pace(pace);
                if self.state == State::Data {
                    self.outcome(outcome, now);
                }
            }
            News::Answer {
                number,
                pace,
                answer: Answer::Transfer { outcome, .. },
            } if self.waits_for(number) => {
                (self.alive, self.missing, self.asked) = (now, None, None);
                self.set_pace(pace);
                match (self.state, outcome.status) {
                    (State::Stop { .. }, _) => {
                        self.state = State::Over(Err(Problem::Stopped));
                    }
                    (State::Begin, Status::Done) => self.go_on(outcome.value),
                    (State::Finish, Status::Done) => {
                        self.state = State::Over(Ok(outcome.value));
                    }
                    (State::Finish, Status::Incomplete) => {
                        self.again = false;
                        self.go_on(outcome.value);
                    }
                    _ => self.outcome(outcome, now),
                }
            }
            _ => {}
        }
    }

    fn set_pace(&mut self, pace: u8) {
        self.pace = u32::from(pace.max(1));
    }

    fn go_on(&mut self, piece: u32) {
        let piece = piece.min(self.plan.pieces());
        (self.lowest, self.next) = (piece, piece);
        self.early.clear();
        self.state = State::Data;
    }

    /// Something is not as it should be. Some of it can be helped by beginning again.
    fn outcome(&mut self, outcome: Outcome, now: u64) {
        match outcome.status {
            Status::Incomplete | Status::Unknown => self.settle(now),
            // Bluetooth has checksums of its own, so this should not happen even once.
            Status::Damaged if !self.damaged => {
                self.damaged = true;
                self.settle(now);
            }
            _ => self.state = State::Over(Err(Problem::Refused(outcome))),
        }
    }
}
