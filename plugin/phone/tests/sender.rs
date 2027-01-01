//! Uploads over a connection that loses, delays and swaps messages and breaks off,
//! to a band that loses its power. The receiver is the real one.
#[path = "../../../crates/band-upload/tests/common/mod.rs"]
mod common;

use std::collections::BTreeMap;

use band_upload::receiver::Receiver;
use band_upload::wire::{self, Outcome, Status};
use common::*;
use phone::sender::{Missing, PATIENCE_MS, Problem, Step, Ticket, Upload};

enum Event {
    /// A message reaches the band. Then the phone learns of it, unless that gets lost.
    Arrives(Ticket, Vec<u8>, bool),
    Result(Ticket, Result<(), String>),
    News(Vec<u8>),
}

/// How bad the connection is; chances are one in so many, 0 is never.
#[derive(Clone, Copy, Default)]
struct Weather {
    lose_message: usize,
    lose_result: usize,
    lose_news: usize,
    /// Every so many milliseconds the connection breaks off for up to 20 seconds.
    breaks_every: usize,
    /// The band restarts instead, and the player has to be loaded again.
    restarts: bool,
}

struct World {
    band: FakeBand,
    receiver: Receiver<Handle>,
    upload: Upload,
    events: BTreeMap<(u64, u64), Event>,
    now: u64,
    count: u64,
    dice: Dice,
    weather: Weather,
    away_until: u64,
    next_break: u64,
    most_under_way: usize,
    under_way: usize,
    messages: usize,
}

impl World {
    fn new(band: FakeBand, song: &Song, weather: Weather, seed: u64) -> Self {
        let mut dice = Dice(seed | 1);
        let next_break = match weather.breaks_every {
            0 => u64::MAX,
            every => dice.below(2 * every) as u64,
        };
        Self {
            band,
            receiver: Receiver::new(),
            upload: Upload::new(song.stream(), song.plan(), 0),
            events: BTreeMap::new(),
            now: 0,
            count: 0,
            dice,
            weather,
            away_until: 0,
            next_break,
            most_under_way: 0,
            under_way: 0,
            messages: 0,
        }
    }

    fn at(&mut self, after: u64, event: Event) {
        self.count += 1;
        self.events.insert((self.now + after, self.count), event);
    }

    fn unlucky(&mut self, chance: usize) -> bool {
        chance != 0 && self.dice.below(chance) == 0
    }

    fn send(&mut self, message: Vec<u8>, ticket: Ticket) {
        self.messages += 1;
        self.under_way += 1;
        self.most_under_way = self.most_under_way.max(self.under_way);
        if self.now >= self.next_break {
            self.away_until = self.now + self.dice.below(20_000) as u64;
            self.next_break =
                self.away_until + 1 + self.dice.below(2 * self.weather.breaks_every) as u64;
            // What was under way is gone.
            let gone: Vec<_> = self
                .events
                .iter()
                .filter_map(|(key, event)| match event {
                    Event::Arrives(ticket, ..) => Some((*key, *ticket)),
                    _ => None,
                })
                .collect();
            for (key, ticket) in gone {
                self.events.remove(&key);
                self.at(
                    1,
                    Event::Result(ticket, Err("device_not_connected: gone".into())),
                );
            }
            if self.weather.restarts {
                self.band = self.band.restart(self.dice.below(2) == 0);
                self.receiver = Receiver::new();
                self.receiver.tidy(&mut self.band);
            }
        }
        if self.now < self.away_until {
            let word = if self.weather.restarts && self.dice.below(2) == 0 {
                "Canopus module 'bandtune' is not installed"
            } else {
                "device_not_connected: XiaomiDevice not found"
            };
            self.at(3, Event::Result(ticket, Err(word.into())));
        } else if self.unlucky(self.weather.lose_message) {
            self.at(
                5_000,
                Event::Result(ticket, Err("Canopus request timed out".into())),
            );
        } else {
            let lose_result = self.unlucky(self.weather.lose_result);
            // Neighbours can swap places.
            let after = 40 + self.dice.below(3) as u64;
            self.at(after, Event::Arrives(ticket, message, lose_result));
        }
    }

    /// Runs until the upload is over, or until `until`.
    fn run(&mut self, until: u64) -> Option<Result<u32, Problem>> {
        loop {
            match self.upload.step(self.now) {
                Step::Over(result) => return Some(result),
                Step::Send(message, ticket) => self.send(message.as_bytes().to_vec(), ticket),
                Step::Wait(time) => {
                    let event = self.events.first_key_value().map(|(key, _)| key.0);
                    // The owner looks in once a second, whatever happens.
                    let next = [Some(self.now + 1_000), time, event]
                        .into_iter()
                        .flatten()
                        .min();
                    self.now = self.now.max(next.unwrap());
                    if self.now >= until {
                        return None;
                    }
                    self.happen();
                }
            }
        }
    }

    fn happen(&mut self) {
        while let Some(entry) = self.events.first_entry()
            && entry.key().0 <= self.now
        {
            match entry.remove() {
                Event::Arrives(ticket, message, lose_result) => {
                    self.receiver.take(&mut self.band, &message);
                    let said = std::mem::take(&mut self.band.said);
                    for news in said {
                        if !self.unlucky(self.weather.lose_news) {
                            self.at(20, Event::News(news));
                        }
                    }
                    let (after, result) = if lose_result {
                        (5_000, Err("Canopus request timed out".into()))
                    } else {
                        (20, Ok(()))
                    };
                    self.at(after, Event::Result(ticket, result));
                }
                Event::Result(ticket, result) => {
                    self.under_way -= 1;
                    self.upload.sent(ticket, result, self.now);
                }
                Event::News(news) => {
                    self.upload
                        .heard(&wire::read_news(&news).unwrap(), self.now);
                }
            }
        }
    }
}

const HOUR: u64 = 3_600_000;

#[test]
fn a_good_connection_needs_no_second_try() {
    let song = Song::new(1, 700_000, 67_612);
    let mut world = World::new(FakeBand::default(), &song, Weather::default(), 1);
    assert_eq!(world.run(HOUR), Some(Ok(1)));
    assert_eq!(world.band.found(), [song.clone()]);
    assert_eq!(
        world.messages,
        song.plan().pieces() as usize + 2,
        "Begin, the pieces, Finish"
    );
    assert_eq!(world.most_under_way, 15);
    // 15 at a time, 62 ms there and back: the connection sets the speed, nothing else.
    assert!(
        world.now < 62 * (u64::from(song.plan().pieces()) / 15 + 8),
        "{} ms",
        world.now
    );
}

#[test]
fn songs_get_through_bad_connections_or_leave_nothing() {
    let song = Song::new(2, 150_000, 9_000);
    let before = {
        let mut world = World::new(
            FakeBand::default(),
            &Song::new(9, 5_000, 0),
            Weather::default(),
            1,
        );
        world.run(HOUR);
        world.band
    };
    let old = before.found();
    let weathers = [
        Weather {
            lose_message: 60,
            ..Weather::default()
        },
        Weather {
            lose_result: 60,
            ..Weather::default()
        },
        Weather {
            lose_news: 2,
            ..Weather::default()
        },
        Weather {
            breaks_every: 700,
            ..Weather::default()
        },
        Weather {
            breaks_every: 1_500,
            restarts: true,
            ..Weather::default()
        },
        Weather {
            lose_message: 100,
            lose_result: 100,
            lose_news: 5,
            breaks_every: 1_500,
            restarts: false,
        },
    ];
    let mut arrived = 0;
    for (number, weather) in weathers.iter().enumerate() {
        for seed in 1..=60 {
            let band = before.restart(true);
            let mut world = World::new(band, &song, *weather, seed * 7919);
            let result = world.run(4 * HOUR).expect("an end");
            let found = world.band.found();
            let place = format!("weather {number}, seed {seed}: {result:?}, {found:?}");
            match result {
                Ok(2) => {
                    assert_eq!(found, [old[0].clone(), song.clone()], "{place}");
                    arrived += 1;
                }
                // The band has the song, but every answer to Finish got lost.
                Err(Problem::Lost(_)) => assert_eq!(found[0], old[0], "{place}"),
                other => panic!("{other:?}: {place}"),
            }
            world.receiver.abandon(&mut world.band);
            world.receiver.tidy(&mut world.band);
            assert_eq!(world.band.open, 0);
            let extra = world
                .band
                .names()
                .iter()
                .filter(|name| name.contains("new"))
                .count();
            assert_eq!(extra, 0, "{place}");
        }
    }
    assert!(arrived > 340, "only {arrived} of 360 arrived");
}

#[test]
fn stopping_leaves_nothing() {
    let song = Song::new(3, 300_000, 9_000);
    for at in [0, 10, 70, 500, 1_000, 2_000] {
        let mut world = World::new(FakeBand::default(), &song, Weather::default(), 5);
        assert_eq!(world.run(at), None);
        world.upload.stop();
        assert_eq!(world.run(HOUR), Some(Err(Problem::Stopped)));
        assert!(world.now < at + 1_500, "it took {} ms", world.now - at);
        // Pieces that were still under way do no harm.
        world.now += 1_000;
        world.happen();
        assert!(world.band.files.is_empty(), "{:?}", world.band.names());
    }
}

#[test]
fn stopping_without_a_connection_does_not_take_forever() {
    let song = Song::new(4, 300_000, 0);
    let mut world = World::new(FakeBand::default(), &song, Weather::default(), 5);
    world.run(500);
    world.away_until = u64::MAX;
    world.upload.stop();
    assert_eq!(world.run(HOUR), Some(Err(Problem::Stopped)));
    assert!(world.now < 10_000, "{}", world.now);
}

#[test]
fn a_connection_that_stays_away_is_reported() {
    let song = Song::new(5, 300_000, 0);
    let mut world = World::new(FakeBand::default(), &song, Weather::default(), 5);
    world.run(500);
    world.away_until = u64::MAX;
    assert_eq!(world.run(30_000), None);
    assert_eq!(world.upload.missing(), Some(Missing::Connection));
    assert_eq!(
        world.run(HOUR),
        Some(Err(Problem::Lost(Missing::Connection)))
    );
    assert!(world.now < PATIENCE_MS + 3_000);
}

/// iPads put apps in the background to sleep, and the connection goes with it.
#[test]
fn time_asleep_does_not_count_as_waiting() {
    let song = Song::new(7, 100_000, 0);
    let mut upload = Upload::new(song.stream(), song.plan(), 0);
    let fail = |upload: &mut Upload, now: u64| match upload.step(now) {
        Step::Send(_, ticket) => {
            upload.sent(ticket, Err("device_not_connected".into()), now);
            false
        }
        Step::Wait(_) => false,
        Step::Over(result) => {
            assert_eq!(result, Err(Problem::Lost(Missing::Connection)));
            true
        }
    };
    for second in 0..60 {
        assert!(!fail(&mut upload, second * 1000));
    }
    // An hour later somebody opens AstroBox again. It still has a minute to connect.
    let later = 3_600_000;
    let over = (0..200).find(|second| fail(&mut upload, later + second * 1000));
    assert!(matches!(over, Some(59..=62)), "{over:?}");
}

#[test]
fn what_the_band_refuses_is_not_tried_again() {
    let song = Song::new(6, 3 << 20, 0);
    let mut band = FakeBand::default();
    band.free = 1 << 20;
    let mut world = World::new(band, &song, Weather::default(), 5);
    let full = Problem::Refused(Outcome::new(Status::Full, 0));
    assert_eq!(world.run(HOUR), Some(Err(full)));
    assert_eq!(world.messages, 1);
    assert!(world.band.files.is_empty());
}

#[test]
fn a_flash_error_ends_the_upload_soon() {
    let song = Song::new(7, 900_000, 0);
    let mut world = World::new(FakeBand::default(), &song, Weather::default(), 5);
    world.band.fail = Some(40);
    let broken = Problem::Refused(Outcome::new(Status::Storage, 5));
    assert_eq!(world.run(HOUR), Some(Err(broken)));
    assert!(
        world.messages < 500,
        "{} of {}",
        world.messages,
        song.plan().pieces()
    );
    assert!(world.band.files.is_empty(), "{:?}", world.band.names());
}

#[test]
fn the_band_can_slow_the_phone_down() {
    let song = Song::new(8, 400_000, 0);
    let mut world = World::new(FakeBand::default(), &song, Weather::default(), 5);
    world.run(1_000);
    assert!(!world.upload.slow());
    world.band.pace = 4;
    world.run(1_300);
    assert!(world.upload.slow());
    world.most_under_way = 0;
    world.run(2_300);
    assert_eq!(world.most_under_way, 4);
    world.band.pace = 15;
    assert_eq!(world.run(HOUR), Some(Ok(1)));
    assert_eq!(world.most_under_way, 15);
    assert_eq!(world.band.found(), [song]);
}
