//! The player's rules one by one, then a second, slow and simple version of
//! them that has to agree with the player after every random call.

use band_player_core::player::{Do, MAX_SONGS, Order, Player, SAVED, State};

const MINUTE: u32 = 60_000;
const ORDERS: [Order; 4] = [
    Order::InOrder,
    Order::RepeatAll,
    Order::RepeatOne,
    Order::Shuffle,
];
/// Among them the seed that would leave the shuffle's generator at zero.
const SEEDS: [u32; 6] = [0, 1, 2, 0x5bd1_e995, 0x8000_0000, u32::MAX];

/// SplitMix64.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, limit: u32) -> u32 {
        (self.next() % u64::from(limit)) as u32
    }

    fn one_of<T: Copy>(&mut self, choices: &[T]) -> T {
        choices[self.below(choices.len() as u32) as usize]
    }
}

fn start(song: u16, at_ms: u32) -> Do {
    Do::Start { song, at_ms }
}

fn song(answer: Do) -> u16 {
    match answer {
        Do::Start { song, .. } => song,
        other => panic!("{other:?} instead of a song"),
    }
}

fn set_order(player: &mut Player, order: Order) {
    while player.order() != order {
        player.next_order();
    }
}

/// Stopped, with so many songs.
fn player(count: u16, order: Order, seed: u32) -> Player {
    let mut player = Player::new();
    assert_eq!(player.library(count, None, seed), Do::Nothing);
    set_order(&mut player, order);
    player
}

/// Plays this song.
fn playing(count: u16, order: Order, song: u16) -> Player {
    playing_with(count, order, song, 1)
}

fn playing_with(count: u16, order: Order, song: u16, seed: u32) -> Player {
    let mut player = player(count, order, seed);
    assert_eq!(player.play(song), start(song, 0));
    player
}

fn check(player: &Player, state: State, current: Option<u16>, place_ms: u32) {
    let now = (player.state(), player.current(), player.place_ms());
    assert_eq!(now, (state, current, place_ms));
}

#[test]
fn without_songs_nothing_starts() {
    for order in ORDERS {
        let mut player = player(0, order, 1);
        for answer in [
            player.toggle(5),
            player.play(0),
            player.next(),
            player.previous(0),
            player.previous(9_000),
            player.skip(1_000, 0, 9_000),
            player.ended(),
            player.failed(),
            player.lost(7),
            player.tick(1, 2),
            player.library(0, Some(0), 3),
        ] {
            assert_eq!(answer, Do::Nothing);
        }
        assert_eq!(player.stop(), Do::Stop);
        check(&player, State::Stopped, None, 0);
    }
}

#[test]
fn play_and_pause_go_on_from_the_same_place() {
    let mut player = player(3, Order::InOrder, 1);
    check(&player, State::Stopped, Some(0), 0);
    assert_eq!(player.toggle(77), start(0, 0));
    assert_eq!(player.toggle(41_500), Do::Pause);
    check(&player, State::Paused, Some(0), 41_500);
    // The caller's position means nothing while no sound plays.
    assert_eq!(player.toggle(9), start(0, 41_500));
    check(&player, State::Playing, Some(0), 41_500);
}

#[test]
fn a_picked_song_plays_from_its_start() {
    let mut player = player(5, Order::InOrder, 1);
    assert_eq!(player.play(5), Do::Nothing);
    check(&player, State::Stopped, Some(0), 0);
    assert_eq!(player.play(4), start(4, 0));
    assert_eq!(player.play(u16::MAX), Do::Nothing);
    check(&player, State::Playing, Some(4), 0);
    assert_eq!(player.play(4), start(4, 0));
    assert_eq!(player.toggle(8_000), Do::Pause);
    assert_eq!(player.play(4), start(4, 0));
}

#[test]
fn a_song_that_ends_is_followed_by_the_right_one() {
    let mut in_order = playing(3, Order::InOrder, 0);
    assert_eq!(in_order.ended(), start(1, 0));
    assert_eq!(in_order.ended(), start(2, 0));
    assert_eq!(in_order.ended(), Do::Stop);
    check(&in_order, State::Stopped, Some(0), 0);
    assert_eq!(in_order.toggle(0), start(0, 0));

    let mut all = playing(3, Order::RepeatAll, 1);
    assert_eq!(all.ended(), start(2, 0));
    assert_eq!(all.ended(), start(0, 0));

    let mut one = playing(3, Order::RepeatOne, 1);
    assert_eq!(one.skip(50_000, 0, 60_000), start(1, 50_000));
    assert_eq!(one.ended(), start(1, 0));
    assert_eq!(one.ended(), start(1, 0));
}

#[test]
fn the_player_knows_what_comes_next() {
    for (order, song, coming) in [
        (Order::InOrder, 0, Some(1)),
        (Order::InOrder, 2, None),
        (Order::RepeatAll, 2, Some(0)),
        (Order::RepeatOne, 1, Some(1)),
    ] {
        let mut player = playing(3, order, song);
        assert_eq!(player.coming(), coming);
        // Looking changes nothing, and a silent player has nothing to come.
        assert_eq!(player.coming(), coming);
        player.toggle(1_000);
        assert_eq!(player.coming(), None);
    }
    assert_eq!(playing(1, Order::Shuffle, 0).coming(), Some(0));
    assert_eq!(Player::new().coming(), None);
}

#[test]
fn while_the_last_song_is_still_heard_the_rules_go_back_to_it() {
    for order in ORDERS {
        for seed in SEEDS {
            let mut player = playing_with(5, order, 1, seed);
            let next = player.ended();
            // Pause: Play goes on in the old song, and then the same one follows as before.
            player.back_to(1);
            assert_eq!(player.toggle(179_300), Do::Pause);
            check(&player, State::Paused, Some(1), 179_300);
            assert_eq!(player.toggle(0), start(1, 179_300));
            assert_eq!(player.ended(), next, "{order:?} {seed}");
            // Next: the song that would have come by itself, and not the one after it.
            player.back_to(1);
            if order == Order::RepeatOne {
                assert_eq!(player.next(), start(2, 0));
            } else {
                assert_eq!(player.next(), next, "{order:?} {seed}");
            }
            // Nothing comes of it: on as if nobody had tapped.
            let mut player = playing_with(5, order, 1, seed);
            let next = player.ended();
            player.back_to(1);
            assert_eq!(player.tick(0, 179_300), Do::Nothing);
            assert_eq!(player.ended(), next);
        }
    }
    // The end of the last song has stopped the music already.
    let mut player = playing(3, Order::InOrder, 2);
    assert_eq!(player.ended(), Do::Stop);
    player.back_to(2);
    assert_eq!(player.skip(-10_000, 180_000, 181_000), start(2, 170_000));
    assert_eq!(player.ended(), Do::Stop);
    // Another order was chosen since. The path begins anew at the old song.
    let mut player = playing(5, Order::RepeatAll, 1);
    assert_eq!(player.ended(), start(2, 0));
    set_order(&mut player, Order::Shuffle);
    player.back_to(1);
    let mut round = vec![1];
    for _ in 0..4 {
        round.push(song(player.ended()));
    }
    round.sort_unstable();
    assert_eq!(round, [0, 1, 2, 3, 4]);
    // A song that is not there any more changes nothing.
    player.library(1, Some(0), 7);
    let state = player.state();
    player.back_to(3);
    assert_eq!((player.current(), player.state()), (Some(0), state));
}

#[test]
fn headphones_that_lost_the_music_get_it_again() {
    let mut player = playing(3, Order::InOrder, 1);
    assert_eq!(player.again(41_000), start(1, 41_000));
    check(&player, State::Playing, Some(1), 41_000);
    assert_eq!(player.toggle(42_000), Do::Pause);
    assert_eq!(player.again(43_000), Do::Nothing);
    check(&player, State::Paused, Some(1), 42_000);
    // That proves nothing about a song that cannot be read.
    let mut player = playing(2, Order::RepeatAll, 0);
    assert_eq!(player.failed(), start(1, 0));
    assert_eq!(player.again(0), start(1, 0));
    assert_eq!(player.failed(), Do::Stop);
}

#[test]
fn next_and_previous_by_hand_always_move_on_and_wrap() {
    for order in [Order::InOrder, Order::RepeatAll, Order::RepeatOne] {
        let mut player = playing(3, order, 1);
        assert_eq!(player.next(), start(2, 0));
        assert_eq!(player.next(), start(0, 0));
        assert_eq!(player.previous(0), start(2, 0));
        assert_eq!(player.previous(3_000), start(1, 0));
        assert_eq!(player.previous(3_001), start(1, 0));
    }
    for order in ORDERS {
        let mut only = playing(1, order, 0);
        assert_eq!(only.next(), start(0, 0));
        assert_eq!(only.previous(0), start(0, 0));
    }
}

#[test]
fn next_and_previous_start_a_silent_player() {
    let mut player = player(4, Order::InOrder, 1);
    assert_eq!(player.next(), start(1, 0));
    player.stop();
    assert_eq!(player.previous(60_000), start(0, 0));
    assert_eq!(player.toggle(3_001), Do::Pause);
    // The place counts, not what the caller says about a silent song.
    assert_eq!(player.previous(0), start(0, 0));
    assert_eq!(player.toggle(3_000), Do::Pause);
    assert_eq!(player.previous(60_000), start(3, 0));
    assert_eq!(player.toggle(5_000), Do::Pause);
    assert_eq!(player.next(), start(0, 0));
}

#[test]
fn skipping_while_playing_starts_at_the_new_place() {
    let mut player = playing(3, Order::RepeatOne, 1);
    assert_eq!(player.skip(10_000, 5_000, 60_000), start(1, 15_000));
    assert_eq!(player.skip(-10_000, 15_500, 60_000), start(1, 5_500));
    assert_eq!(player.skip(-10_000, 5_500, 60_000), start(1, 0));
    assert_eq!(player.skip(10_000, 49_999, 60_000), start(1, 59_999));
    assert_eq!(player.skip(10_000, 50_000, 60_000), start(2, 0));
    assert_eq!(player.skip(10_000, 90_000, 60_000), start(0, 0));
    // Without a length there is no end to look out for.
    assert_eq!(player.skip(10_000, 90_000, 0), start(0, 100_000));
    assert_eq!(player.skip(i32::MAX, u32::MAX - 5, 0), start(0, u32::MAX));
    assert_eq!(player.skip(i32::MIN, 5, 0), start(0, 0));
    assert_eq!(player.skip(i32::MAX, u32::MAX, u32::MAX), start(1, 0));
}

#[test]
fn skipping_while_paused_only_moves_the_place() {
    let mut player = playing(3, Order::InOrder, 1);
    assert_eq!(player.toggle(30_000), Do::Pause);
    for (by_ms, length_ms, place_ms) in [
        (10_000, 60_000, 40_000),
        (10_000, 60_000, 50_000),
        (9_999, 60_000, 59_999),
        (1, 60_000, 59_000),
        (10_000, 60_000, 59_000),
        (-60_000, 60_000, 0),
        (500, 500, 0),
        (i32::MAX, 0, i32::MAX as u32),
        (i32::MAX, 0, u32::MAX - 1),
        (i32::MAX, 0, u32::MAX),
        (i32::MIN, 0, i32::MAX as u32),
        (i32::MIN, 0, 0),
        (12_345, 0, 12_345),
    ] {
        assert_eq!(player.skip(by_ms, 777, length_ms), Do::Nothing);
        check(&player, State::Paused, Some(1), place_ms);
    }
    assert_eq!(player.toggle(0), start(1, 12_345));
    player.stop();
    assert_eq!(player.skip(10_000, 5_000, 60_000), Do::Nothing);
    check(&player, State::Stopped, Some(1), 0);
}

#[test]
fn unreadable_songs_are_passed_over_but_not_forever() {
    for order in ORDERS {
        for count in [1, 2, 3, 4, 5, 6, 40, MAX_SONGS] {
            let mut player = playing(count, order, 0);
            // More than once: giving up starts a new count.
            for series in 0..3 {
                let mut tried = vec![player.current().unwrap()];
                while let Do::Start { song, at_ms: 0 } = player.failed() {
                    tried.push(song);
                    assert!(tried.len() <= 5, "goes on forever");
                }
                assert_eq!(player.state(), State::Stopped);
                let last = *tried.last().unwrap();
                let ended = order == Order::InOrder && last == count - 1;
                assert_eq!(player.current(), Some(if ended { 0 } else { last }));
                if !ended {
                    assert_eq!(tried.len(), usize::from(count.min(5)));
                }
                // Later series may reach the shuffle's next round.
                if series == 0 || order != Order::Shuffle {
                    let mut different = sorted(&tried);
                    different.dedup();
                    assert_eq!(different.len(), tried.len(), "tried twice");
                }
                player.toggle(0);
            }
        }
    }
}

#[test]
fn a_song_that_works_clears_the_failures() {
    let works: [fn(&mut Player) -> Do; 6] = [
        |player| player.ended(),
        |player| {
            player.toggle(1);
            player.toggle(1)
        },
        |player| {
            player.lost(1);
            player.toggle(1)
        },
        |player| player.play(3),
        |player| player.next(),
        |player| {
            player.stop();
            player.toggle(1)
        },
    ];
    for work in works {
        let mut player = playing(9, Order::RepeatAll, 0);
        for _ in 0..3 {
            for _ in 0..4 {
                song(player.failed());
            }
            song(work(&mut player));
        }
        for _ in 0..4 {
            song(player.failed());
        }
        assert_eq!(player.failed(), Do::Stop);
    }
    // News of the library and the clock do not.
    let mut player = playing(9, Order::RepeatAll, 0);
    for _ in 0..4 {
        song(player.failed());
        assert_eq!(player.library(9, player.current(), 5), Do::Nothing);
        assert_eq!(player.tick(1, 1), Do::Nothing);
    }
    assert_eq!(player.failed(), Do::Stop);
}

#[test]
fn late_reports_about_a_silent_song_start_nothing() {
    for order in ORDERS {
        let mut player = playing(3, order, 1);
        assert_eq!(player.lost(2_000), Do::Pause);
        for answer in [player.ended(), player.failed(), player.lost(9)] {
            assert_eq!(answer, Do::Nothing);
        }
        check(&player, State::Paused, Some(1), 2_000);
        assert_eq!(player.toggle(0), start(1, 2_000));
        assert_eq!(player.stop(), Do::Stop);
        for answer in [player.ended(), player.failed(), player.lost(9)] {
            assert_eq!(answer, Do::Nothing);
        }
        check(&player, State::Stopped, Some(1), 0);
        assert_eq!(player.toggle(0), start(1, 0));
    }
}

#[test]
fn a_new_library_does_not_disturb_a_song_that_only_moved() {
    for order in ORDERS {
        let mut player = playing(5, order, 2);
        assert_eq!(player.library(9, Some(7), 1), Do::Nothing);
        check(&player, State::Playing, Some(7), 0);
        assert_eq!(player.toggle(20_000), Do::Pause);
        assert_eq!(player.library(3, Some(0), 2), Do::Nothing);
        check(&player, State::Paused, Some(0), 20_000);
        assert_eq!(player.toggle(0), start(0, 20_000));
    }
}

#[test]
fn a_song_that_is_gone_stops() {
    for (count, current) in [(9, None), (9, Some(9)), (0, None), (0, Some(0))] {
        let first = (count > 0).then_some(0);
        let mut player = playing(5, Order::RepeatAll, 2);
        assert_eq!(player.library(count, current, 1), Do::Stop);
        check(&player, State::Stopped, first, 0);
        assert_eq!(player.library(count, current, 1), Do::Nothing);

        let mut player = playing(5, Order::RepeatAll, 2);
        assert_eq!(player.toggle(20_000), Do::Pause);
        assert_eq!(player.library(count, current, 1), Do::Stop);
        check(&player, State::Stopped, first, 0);
        assert_eq!(player.next() == Do::Nothing, count == 0);
    }
}

#[test]
fn more_songs_than_fit_are_left_out() {
    let mut player = player(u16::MAX, Order::InOrder, 1);
    assert_eq!(player.play(MAX_SONGS), Do::Nothing);
    assert_eq!(player.play(MAX_SONGS - 1), start(MAX_SONGS - 1, 0));
    assert_eq!(player.next(), start(0, 0));
    assert_eq!(player.library(600, Some(MAX_SONGS), 1), Do::Stop);
}

#[test]
fn the_sleep_timer_steps_through_its_times() {
    // Also over the clock's end.
    for now in [0, 5, u32::MAX - 20 * MINUTE, u32::MAX] {
        let mut player = Player::new();
        for minutes in [None, Some(15), Some(30), Some(60), Some(90), None] {
            assert_eq!(player.sleep_minutes(now), minutes);
            player.next_sleep(now);
        }
        // The step after the last setting, whatever is left of it.
        player.next_sleep(now);
        let later = now.wrapping_add(29 * MINUTE);
        assert_eq!(player.sleep_minutes(later), Some(1));
        player.next_sleep(later);
        assert_eq!(player.sleep_minutes(later), Some(60));
        // Up to its last millisecond; one that ran out counts as off.
        let later = later.wrapping_add(60 * MINUTE - 1);
        assert_eq!(player.sleep_minutes(later), Some(1));
        player.next_sleep(later);
        assert_eq!(player.sleep_minutes(later), Some(90));
        let later = later.wrapping_add(90 * MINUTE);
        assert_eq!(player.sleep_minutes(later), None);
        player.next_sleep(later);
        assert_eq!(player.sleep_minutes(later), Some(15));
    }
}

#[test]
fn the_sleep_timer_can_be_set_at_once() {
    for now in [0, u32::MAX - 20 * MINUTE] {
        let mut player = playing(3, Order::RepeatAll, 1);
        player.set_sleep(60, now);
        assert_eq!(player.sleep_minutes(now), Some(60));
        // It begins anew with every setting, and never lasts longer than 90 minutes.
        player.set_sleep(200, now.wrapping_add(MINUTE));
        assert_eq!(player.sleep_minutes(now.wrapping_add(MINUTE)), Some(90));
        player.set_sleep(0, now);
        assert_eq!(player.sleep_minutes(now), None);
        assert_eq!(player.tick(now.wrapping_add(99 * MINUTE), 5), Do::Nothing);
        // A tap goes on from there.
        player.next_sleep(now);
        assert_eq!(player.sleep_minutes(now), Some(15));
        player.set_sleep(30, now);
        let later = now.wrapping_add(30 * MINUTE);
        assert_eq!(player.tick(later, 5), Do::Pause);
    }
}

#[test]
fn the_sleep_timer_pauses_the_music() {
    for now in [0, u32::MAX - 15 * MINUTE + 1, u32::MAX - 7 * MINUTE] {
        let at = |ms: u32| now.wrapping_add(ms);
        let mut player = playing(3, Order::RepeatAll, 1);
        assert_eq!(player.tick(at(0), 1), Do::Nothing);
        player.next_sleep(at(0));
        for (ms, minutes) in [(0, 15), (1, 15), (MINUTE, 14), (15 * MINUTE - 1, 1)] {
            assert_eq!(player.tick(at(ms), 1), Do::Nothing);
            assert_eq!(player.sleep_minutes(at(ms)), Some(minutes));
        }
        assert_eq!(player.tick(at(15 * MINUTE), 6_543), Do::Pause);
        check(&player, State::Paused, Some(1), 6_543);
        assert_eq!(player.sleep_minutes(at(15 * MINUTE)), None);
        assert_eq!(player.toggle(0), start(1, 6_543));
        assert_eq!(player.tick(at(16 * MINUTE), 9), Do::Nothing);

        // Late is fine, and so is a song change on the way.
        player.next_sleep(at(20 * MINUTE));
        song(player.ended());
        assert_eq!(player.tick(at(99 * MINUTE), 5), Do::Pause);
    }
}

#[test]
fn a_sleep_timer_that_runs_out_in_silence_does_not_pause_later_music() {
    let mut player = playing(3, Order::RepeatAll, 1);
    player.next_sleep(0);
    assert_eq!(player.tick(1_000, 1_000), Do::Nothing);
    assert_eq!(player.toggle(1_500), Do::Pause);
    assert_eq!(player.sleep_minutes(20 * MINUTE), None);
    song(player.toggle(0));
    assert_eq!(player.tick(20 * MINUTE, 2_500), Do::Nothing);
    assert_eq!(player.tick(40 * MINUTE, 9_500), Do::Nothing);

    // Still running when the music goes on: it does its work.
    player.next_sleep(40 * MINUTE);
    assert_eq!(player.toggle(9_600), Do::Pause);
    song(player.toggle(0));
    assert_eq!(player.tick(50 * MINUTE, 1), Do::Nothing);
    assert_eq!(player.tick(55 * MINUTE, 2), Do::Pause);

    // Ticks without music only switch it off.
    player.next_sleep(60 * MINUTE);
    assert_eq!(player.tick(75 * MINUTE, 3), Do::Nothing);
    check(&player, State::Paused, Some(1), 2);
    song(player.toggle(0));
    assert_eq!(player.tick(76 * MINUTE, 4), Do::Nothing);
}

#[test]
fn a_clock_that_was_read_early_does_not_end_the_sleep_timer() {
    let mut player = playing(3, Order::RepeatAll, 1);
    player.next_sleep(5);
    assert_eq!(player.sleep_minutes(u32::MAX), Some(15));
    assert_eq!(player.tick(u32::MAX, 1), Do::Nothing);
    assert_eq!(player.sleep_minutes(6), Some(15));
    for minutes in [30, 60, 90] {
        player.next_sleep(5);
        assert_eq!(
            player.sleep_minutes(0_u32.wrapping_sub(5_000)),
            Some(minutes)
        );
    }
}

#[test]
fn saved_songs_come_back_stopped_with_their_place() {
    for order in ORDERS {
        let mut player = playing(20, order, 7);
        // While it plays, while it is paused, and after a stop.
        let saves = [player.save(61_234), {
            assert_eq!(player.toggle(71_234), Do::Pause);
            player.save(5)
        }];
        player.stop();
        let stopped = player.save(5);
        for (saved, place_ms) in [(saves[0], 61_234), (saves[1], 71_234), (stopped, 0)] {
            // With the library already there.
            let mut player = Player::new();
            player.library(20, None, 9);
            player.restore(&saved);
            check(&player, State::Stopped, Some(7), place_ms);
            assert_eq!(player.save(1), saved);
            assert_eq!(player.toggle(3), start(7, place_ms));
            assert_eq!(player.order(), order);

            // Before the library, which may know better where the song is now.
            for (current, song) in [(None, 7), (Some(7), 7), (Some(11), 11), (Some(0), 0)] {
                let mut player = Player::new();
                player.restore(&saved);
                for _ in 0..2 {
                    check(&player, State::Stopped, None, place_ms);
                    assert_eq!(player.toggle(3), Do::Nothing);
                    assert_eq!(player.save(1), saved);
                    // No songs yet: it goes on waiting.
                    assert_eq!(player.library(0, None, 9), Do::Nothing);
                }
                assert_eq!(player.library(20, current, 9), Do::Nothing);
                check(&player, State::Stopped, Some(song), place_ms);
                assert_eq!(player.toggle(3), start(song, place_ms));
                assert_eq!(player.order(), order);
            }
        }
    }
}

#[test]
fn of_a_restored_song_that_is_not_there_only_the_order_stays() {
    let saved = playing(20, Order::RepeatAll, 17).save(61_234);
    let mut early = player(17, Order::InOrder, 1);
    early.restore(&saved);
    let mut late = Player::new();
    late.restore(&saved);
    assert_eq!(late.library(17, None, 1), Do::Nothing);
    let mut wrong = Player::new();
    wrong.restore(&saved);
    assert_eq!(wrong.library(17, Some(17), 1), Do::Nothing);
    for mut player in [early, late, wrong] {
        assert_eq!(player.order(), Order::RepeatAll);
        check(&player, State::Stopped, Some(0), 0);
        // Its place does not turn up again with any other song.
        assert_eq!(player.library(20, Some(4), 1), Do::Nothing);
        check(&player, State::Stopped, Some(4), 0);
    }

    // Once there was a library, a song that is gone is gone.
    let mut player = player(20, Order::InOrder, 1);
    player.restore(&saved);
    assert_eq!(player.library(20, None, 1), Do::Nothing);
    check(&player, State::Stopped, Some(0), 0);
    player.restore(&saved);
    assert_eq!(player.library(0, None, 1), Do::Nothing);
    assert_eq!(player.library(20, None, 1), Do::Nothing);
    check(&player, State::Stopped, Some(0), 0);
}

#[test]
fn a_restored_place_works_like_the_place_of_a_paused_song() {
    let saved = playing(5, Order::InOrder, 3).save(61_234);
    let mut player = player(5, Order::InOrder, 1);
    player.restore(&saved);
    assert_eq!(player.previous(0), start(3, 0));
    player.restore(&saved);
    assert_eq!(player.next(), start(4, 0));
    player.restore(&saved);
    assert_eq!(player.skip(5_000, 0, 90_000), Do::Nothing);
    assert_eq!(player.stop(), Do::Stop);
    check(&player, State::Stopped, Some(3), 0);
}

#[test]
fn the_saved_format_does_not_change_by_accident() {
    let mut player = playing(400, Order::Shuffle, 0x123);
    player.next_sleep(5);
    let saved = [
        b'B', b'P', b'S', b'1', 3, 0, 0x23, 0x01, 0x78, 0x56, 0x34, 0x12, 0x2c, 0xa0, 0x69, 0x40,
    ];
    assert_eq!(player.save(0x1234_5678), saved);
    let mut other = Player::new();
    other.restore(&saved);
    assert_eq!(other.save(0), saved);
    assert_eq!(other.sleep_minutes(5), None);
}

/// Repairs the checksum, so that only the changed value can be refused.
fn with_checksum(mut saved: [u8; SAVED]) -> [u8; SAVED] {
    let sum = saved[..12].iter().fold(0x811c_9dc5_u32, |sum, byte| {
        (sum ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
    });
    saved[12..].copy_from_slice(&sum.to_le_bytes());
    saved
}

#[test]
fn damaged_saves_are_ignored() {
    let good = playing(20, Order::RepeatOne, 7).save(61_234);
    assert_eq!(with_checksum(good), good);
    let refused = |saved: &[u8]| {
        let mut player = playing(5, Order::RepeatAll, 2);
        // It never leaves the player playing, not even now.
        player.restore(saved);
        check(&player, State::Paused, Some(2), 0);
        assert_eq!(player.order(), Order::RepeatAll);
        player.stop();
        player.restore(saved);
        check(&player, State::Stopped, Some(2), 0);
    };
    for bit in 0..SAVED * 8 {
        let mut bad = good;
        bad[bit / 8] ^= 1 << (bit % 8);
        refused(&bad);
    }
    for len in 0..SAVED {
        refused(&good[..len]);
    }
    refused(&[&good[..], &[0]].concat());
    refused(&[0; SAVED]);
    refused(&[0xff; SAVED]);
    let with = |at: usize, two: [u8; 2]| {
        let mut other = good;
        other[at..at + 2].copy_from_slice(&two);
        with_checksum(other)
    };
    // Another name, version or order; a byte that should be zero; song 512.
    for (at, two) in [
        (0, *b"bP"),
        (2, *b"S2"),
        (4, [4, 0]),
        (4, [255, 0]),
        (4, [1, 1]),
        (6, [0, 2]),
        (6, [255, 255]),
    ] {
        refused(&with(at, two));
    }
    let mut player = playing(MAX_SONGS, Order::RepeatAll, 2);
    player.restore(&with(6, [255, 1]));
    check(&player, State::Stopped, Some(511), 61_234);
    player.restore(&good);
    check(&player, State::Stopped, Some(7), 61_234);
}

/// So many songs as the player goes through them by itself.
fn listen(player: &mut Player, songs: u16) -> Vec<u16> {
    (0..songs).map(|_| song(player.ended())).collect()
}

fn sorted(songs: &[u16]) -> Vec<u16> {
    let mut songs = songs.to_vec();
    songs.sort();
    songs
}

#[test]
fn shuffle_plays_every_song_once_a_round() {
    for count in [1, 2, 3, 4, 5, 17, 100, MAX_SONGS] {
        let all: Vec<u16> = (0..count).collect();
        for seed in SEEDS {
            let begins: [fn(&mut Player, u16) -> Do; 5] = [
                |player, _| player.toggle(0),
                |player, _| player.play(0),
                |player, count| player.play(count / 2),
                |player, _| player.next(),
                |player, _| {
                    // Shuffle switched on while a song plays: it begins with it.
                    set_order(player, Order::InOrder);
                    let answer = player.next();
                    set_order(player, Order::Shuffle);
                    answer
                },
            ];
            for begin in begins {
                let mut player = player(count, Order::Shuffle, seed);
                let mut last = song(begin(&mut player, count));
                let mut round = vec![last];
                round.extend(listen(&mut player, count - 1));
                assert_eq!(sorted(&round), all, "seed {seed}");
                for _ in 0..4 {
                    last = *round.last().unwrap();
                    round = listen(&mut player, count);
                    assert_eq!(sorted(&round), all, "seed {seed}");
                    assert!(round[0] != last || count == 1, "the same song twice");
                }
                assert!(count < 17 || round != all, "not shuffled");
            }
        }
    }
}

#[test]
fn shuffle_goes_back_and_forth_on_the_same_path() {
    for seed in 0..200 {
        let mut player = player(12, Order::Shuffle, seed);
        let mut path = vec![song(player.toggle(0))];
        path.extend(listen(&mut player, 7));
        for back in path.iter().rev().skip(1) {
            assert_eq!(player.previous(3_000), start(*back, 0));
            assert_eq!(player.previous(3_001), start(*back, 0));
        }
        for forth in &path[1..4] {
            assert_eq!(player.next(), start(*forth, 0));
        }
        for forth in &path[4..] {
            assert_eq!(player.ended(), start(*forth, 0));
        }
        // The round goes on as if nobody had gone back.
        path.extend(listen(&mut player, 4));
        assert_eq!(sorted(&path), (0..12).collect::<Vec<_>>());

        // Back over the start of the next round to what played before it.
        let first = song(player.ended());
        assert_eq!(player.previous(0), start(path[11], 0));
        assert_eq!(player.next(), start(first, 0));
        let mut round = vec![path[11], first];
        round.extend(listen(&mut player, 10));
        assert_eq!(sorted(&round), sorted(&path));

        // Back from the first song of a finished round: to its last one.
        for _ in 0..11 {
            player.previous(0);
        }
        assert_eq!(player.previous(0), start(round[11], 0));
        assert_eq!(player.next(), start(round[0], 0));
    }
}

#[test]
fn a_picked_song_does_not_bring_back_what_the_shuffle_has_played() {
    for seed in 0..200 {
        let mut player = player(10, Order::Shuffle, seed);
        let mut heard = vec![song(player.toggle(0))];
        heard.extend(listen(&mut player, 3));
        let picked = (0..10).find(|song| !heard.contains(song)).unwrap();
        assert_eq!(player.play(picked), start(picked, 0));
        assert_eq!(player.previous(0), start(heard[3], 0));
        assert_eq!(player.next(), start(picked, 0));
        heard.push(picked);
        // Once more, by hand: the others are not repeated because of that.
        assert_eq!(player.play(heard[1]), start(heard[1], 0));
        assert_eq!(player.previous(0), start(picked, 0));
        assert_eq!(player.next(), start(heard[1], 0));
        heard.extend(listen(&mut player, 5));
        assert_eq!(sorted(&heard), (0..10).collect::<Vec<_>>());
    }
}

#[test]
fn shuffle_starts_again_with_a_new_library_and_when_it_is_switched_on() {
    let all: Vec<u16> = (0..9).collect();
    for seed in 0..100 {
        let mut player = player(20, Order::Shuffle, seed);
        player.toggle(0);
        listen(&mut player, 5);
        assert_eq!(player.library(9, Some(6), seed), Do::Nothing);
        let mut round = vec![6];
        round.extend(listen(&mut player, 8));
        assert_eq!(sorted(&round), all);

        listen(&mut player, 4);
        for _ in ORDERS {
            player.next_order();
        }
        let mut round = vec![player.current().unwrap()];
        round.extend(listen(&mut player, 8));
        assert_eq!(sorted(&round), all);
    }
}

/// The list as the songs' old numbers, None for a new one: where each old song is now.
fn moved(old: u16, list: &[Option<u16>]) -> Vec<Option<u16>> {
    let at = |song| list.iter().position(|other| *other == Some(song));
    (0..old).map(|song| at(song).map(|at| at as u16)).collect()
}

/// Gives the player this list in place of the one it has.
fn change(player: &mut Player, old: u16, list: &[Option<u16>]) -> Do {
    let now = moved(old, list);
    player.list_changed(list.len() as u16, |song| now[usize::from(song)])
}

#[test]
fn a_song_plays_on_while_its_list_is_changed() {
    // Songs around it are taken out, others come in, and all of them are sorted.
    let lists: [(&[Option<u16>], u16); 5] = [
        (&[Some(0), Some(2), Some(4)], 1),
        (&[Some(2)], 0),
        (&[Some(4), Some(3), Some(2), Some(1), Some(0)], 2),
        (&[None, Some(0), None, Some(4), Some(2), None], 4),
        (&[Some(0), Some(1), Some(2), Some(3), Some(4)], 2),
    ];
    for (list, at) in lists {
        for order in ORDERS {
            let mut player = playing(5, order, 2);
            assert_eq!(change(&mut player, 5, list), Do::Nothing);
            check(&player, State::Playing, Some(at), 0);
            let last = list.len() as u16 - 1;
            match order {
                Order::RepeatOne => assert_eq!(player.coming(), Some(at)),
                Order::InOrder if at == last => assert_eq!(player.coming(), None),
                Order::InOrder | Order::RepeatAll => {
                    assert_eq!(player.coming(), Some(if at == last { 0 } else { at + 1 }));
                }
                Order::Shuffle => assert!(player.coming() != Some(at) || last == 0),
            }
            // A paused one keeps its place.
            let mut player = playing(5, order, 2);
            player.toggle(61_000);
            assert_eq!(change(&mut player, 5, list), Do::Nothing);
            check(&player, State::Paused, Some(at), 61_000);
            assert_eq!(player.toggle(0), start(at, 61_000));
        }
    }
}

#[test]
fn the_next_song_takes_over_when_one_is_taken_out_of_its_list() {
    for order in [Order::InOrder, Order::RepeatAll, Order::RepeatOne] {
        for (song, list, next) in [
            (1, &[Some(0), Some(2), Some(3)][..], 1),
            // The one after it is gone as well.
            (1, &[Some(0), Some(3)], 1),
            // It was the last one.
            (3, &[Some(0), Some(1), Some(2)], 0),
            (2, &[Some(3), Some(0)], 0),
            // Others have come in its place.
            (0, &[None, None], 0),
        ] {
            let mut player = playing(4, order, song);
            assert_eq!(change(&mut player, 4, list), start(next, 0));
            check(&player, State::Playing, Some(next), 0);
            // Silence stays silence, and Play begins with that song.
            let mut player = playing(4, order, song);
            player.toggle(30_000);
            assert_eq!(change(&mut player, 4, list), Do::Stop);
            check(&player, State::Stopped, Some(next), 0);
            assert_eq!(player.toggle(0), start(next, 0));
            player.stop();
            let songs = list.len() as u16;
            let others: Vec<_> = (0..songs).filter(|song| *song != next).map(Some).collect();
            assert_eq!(change(&mut player, songs, &others), Do::Nothing);
            assert_eq!(player.state(), State::Stopped);
        }
    }
    // Nothing is left of the list.
    for order in ORDERS {
        let mut player = playing(3, order, 1);
        assert_eq!(player.list_changed(0, |_| None), Do::Stop);
        check(&player, State::Stopped, None, 0);
        assert_eq!(player.next(), Do::Nothing);
    }
}

#[test]
fn a_changed_list_does_not_bring_back_what_the_shuffle_has_played() {
    for seed in 0..500 {
        let mut random = Random(seed);
        let count = 2 + random.below(14) as u16;
        let mut player = player(count, Order::Shuffle, seed as u32);
        let mut heard = vec![song(player.toggle(0))];
        heard.extend(listen(&mut player, random.below(u32::from(count)) as u16));
        let current = *heard.last().unwrap();
        // Some leave, some come, and the others change their places.
        let mut list: Vec<_> = (0..count).map(Some).collect();
        list.retain(|_| random.below(3) != 0);
        list.extend((0..random.below(4)).map(|_| None));
        if list.is_empty() {
            list.push(Some(current));
        }
        for at in (1..list.len()).rev() {
            list.swap(at, random.below(at as u32 + 1) as usize);
        }
        let now = moved(count, &list);
        let answer = change(&mut player, count, &list);
        let mut round: Vec<_> = heard
            .iter()
            .filter_map(|song| now[usize::from(*song)])
            .collect();
        let songs = list.len() as u16;
        if let Some(at) = now[usize::from(current)] {
            assert_eq!(answer, Do::Nothing);
            assert_eq!(player.current(), Some(at));
        } else if round.len() < list.len() {
            round.push(song(answer));
        } else {
            round = vec![song(answer)];
        }
        // Back over what was heard of this round, and forth again.
        let path = round.clone();
        for back in path.iter().rev().skip(1) {
            assert_eq!(player.previous(0), start(*back, 0), "seed {seed}");
        }
        for forth in path.iter().skip(1) {
            assert_eq!(player.next(), start(*forth, 0), "seed {seed}");
        }
        // The round ends with the others, each once.
        round.extend(listen(&mut player, songs - round.len() as u16));
        assert_eq!(
            sorted(&round),
            (0..songs).collect::<Vec<_>>(),
            "seed {seed}"
        );
    }
}

#[test]
fn shuffled_orders_are_equally_likely() {
    // Neighbouring seeds, as a clock would give them.
    for (step, first) in [(1, 0), (1, 1_000_000), (1_000, 7)] {
        let mut seen = std::collections::BTreeMap::new();
        for index in 0..24_000 {
            let mut player = player(5, Order::Shuffle, first + step * index);
            player.toggle(0);
            *seen.entry(listen(&mut player, 4)).or_insert(0) += 1;
        }
        assert_eq!(seen.len(), 24);
        // 1000 each; the spread of a fair shuffle is about 31.
        for (order, times) in seen {
            assert!(
                (850..1_150).contains(&times),
                "{order:?} came {times} times"
            );
        }
    }
    // Going back from the first song of all is no less random.
    let mut seen = std::collections::BTreeMap::new();
    for seed in 0..12_000 {
        let mut player = player(5, Order::Shuffle, seed);
        player.toggle(0);
        let back = [song(player.previous(0)), song(player.previous(0))];
        *seen.entry(back).or_insert(0) += 1;
    }
    assert_eq!(seen.len(), 12);
    for (songs, times) in seen {
        assert!((850..1_150).contains(&times), "{songs:?}: {times}");
    }
    // Later rounds, too: which song follows which.
    let mut follows = [[0; 6]; 6];
    let mut player = player(6, Order::Shuffle, 3);
    let mut last = song(player.toggle(0));
    for _ in 0..30_000 {
        let next = song(player.ended());
        follows[usize::from(last)][usize::from(next)] += 1;
        last = next;
    }
    for (song, times) in follows.iter().enumerate() {
        for (next, times) in times.iter().enumerate() {
            let expected = if song == next { 0..1 } else { 850..1_150 };
            assert!(expected.contains(times), "{song} {next}: {times}");
        }
    }
}

/// The rules once more, with as little cleverness as possible. Every method
/// gets the player's answer, because only the player knows what the shuffle
/// draws; it checks the answer and takes over what it means.
#[derive(Default)]
struct Model {
    state: State,
    order: Order,
    count: u16,
    /// Also kept while there are no songs, for one that was restored.
    song: u16,
    place: u32,
    failures: u16,
    /// This round's songs on their path; empty until one was started.
    round: Vec<u16>,
    at: usize,
    /// What played right before this round.
    before: Option<u16>,
    /// The last setting in minutes, and the end on a clock that never wraps.
    sleep: Option<(u16, u64)>,
    /// There was a time without music since the last look at the clock.
    silence: bool,
}

impl Model {
    fn current(&self) -> Option<u16> {
        match self.count {
            0 => None,
            _ => Some(self.song),
        }
    }

    fn sleep_minutes(&self, time: u64) -> Option<u16> {
        let (_, end) = self.sleep.filter(|(_, end)| time < *end)?;
        Some((end - time).div_ceil(60_000) as u16)
    }

    fn new_round(&mut self) {
        self.round.clear();
        if self.state != State::Stopped {
            self.round.push(self.song);
        }
        self.at = 0;
        self.before = None;
    }

    fn started(&mut self, song: u16, place: u32) {
        self.state = State::Playing;
        (self.song, self.place) = (song, place);
        self.failures = 0;
        if self.round.is_empty() {
            self.round.push(song);
        }
    }

    fn paused(&mut self, place: u32) {
        self.state = State::Paused;
        self.place = place;
        self.failures = 0;
    }

    fn stopped(&mut self) {
        self.state = State::Stopped;
        self.place = 0;
        self.failures = 0;
    }

    fn library(&mut self, count: u16, current: Option<u16>, answer: Do) {
        let (old, silent) = (self.count, self.state == State::Stopped);
        self.count = count.min(512);
        match current {
            _ if old == 0 && count == 0 => {}
            Some(song) if song < self.count => self.song = song,
            // It came with the first songs, unnoticed.
            None if old == 0 && self.song < self.count => {}
            _ => {
                self.stopped();
                self.song = 0;
            }
        }
        self.new_round();
        let stops = self.state == State::Stopped && !silent;
        assert_eq!(answer, if stops { Do::Stop } else { Do::Nothing });
    }

    /// `after` is the player's current song after the change.
    fn list_changed(&mut self, list: &[Option<u16>], after: Option<u16>, answer: Do) {
        let (old, was) = (self.count, self.song);
        let now = |song: u16| {
            let at = list.iter().position(|other| *other == Some(song));
            at.filter(|_| song < old).map(|at| at as u16)
        };
        self.count = list.len() as u16;
        let shuffled = self.order == Order::Shuffle;
        if !shuffled {
            self.round.clear();
        }
        let before: Vec<_> = self.round.iter().take(self.at).copied().collect();
        let at = before.into_iter().filter_map(now).count();
        self.round = self.round.iter().copied().filter_map(now).collect();
        self.before = self.before.and_then(now).filter(|_| shuffled);
        self.at = at;
        if let Some(song) = now(was) {
            assert_eq!((answer, after), (Do::Nothing, Some(song)));
            self.song = song;
            return;
        }
        let silent = self.state == State::Stopped;
        let Some(next) = after else {
            assert_eq!(self.count, 0);
            assert_eq!(answer, if silent { Do::Nothing } else { Do::Stop });
            self.stopped();
            self.song = 0;
            return self.new_round();
        };
        if !shuffled {
            let follows = (was..old).find_map(now).unwrap_or(0);
            assert_eq!(next, follows);
        } else if at < self.round.len() {
            assert_eq!(next, self.round[at], "left the path");
        } else if at < usize::from(self.count) {
            assert!(!self.round.contains(&next), "repeated a song");
            self.round.push(next);
        } else {
            let last = self.round.last().copied();
            assert!(Some(next) != last || self.count == 1, "the same song twice");
            (self.round, self.at, self.before) = (vec![next], 0, last);
        }
        self.song = next;
        match self.state {
            State::Playing => {
                assert_eq!(answer, start(next, 0));
                self.started(next, 0);
            }
            _ => {
                assert_eq!(answer, if silent { Do::Nothing } else { Do::Stop });
                self.stopped();
            }
        }
    }

    fn play(&mut self, picked: u16, answer: Do) {
        if picked >= self.count {
            return assert_eq!(answer, Do::Nothing);
        }
        assert_eq!(answer, start(picked, 0));
        let current = self.current().unwrap();
        if self.order == Order::Shuffle && picked != current {
            if self.round.is_empty() {
                self.before = Some(current);
            } else {
                self.round.retain(|song| *song != picked);
                let at = self.round.iter().position(|song| *song == current);
                self.at = at.unwrap() + 1;
                self.round.insert(self.at, picked);
            }
        }
        self.started(picked, 0);
    }

    fn toggle(&mut self, position: u32, answer: Do) {
        if self.state == State::Playing {
            assert_eq!(answer, Do::Pause);
            self.paused(position);
        } else if let Some(song) = self.current() {
            assert_eq!(answer, start(song, self.place));
            self.started(song, self.place);
        } else {
            assert_eq!(answer, Do::Nothing);
        }
    }

    fn next(&mut self, answer: Do) {
        let Some(current) = self.current() else {
            return assert_eq!(answer, Do::Nothing);
        };
        let next = song(answer);
        assert_eq!(answer, start(next, 0));
        assert!(next < self.count);
        if self.order != Order::Shuffle {
            assert_eq!(next, (current + 1) % self.count);
        } else if self.at + 1 < self.round.len() {
            self.at += 1;
            assert_eq!(next, self.round[self.at], "left the path");
        } else if !self.round.is_empty() && self.round.len() < usize::from(self.count) {
            assert!(!self.round.contains(&next), "repeated a song");
            self.round.push(next);
            self.at += 1;
        } else {
            assert!(next != current || self.count == 1, "the same song twice");
            self.before = Some(current);
            self.round = vec![next];
            self.at = 0;
        }
        self.started(next, 0);
    }

    fn previous(&mut self, position: u32, answer: Do) {
        let Some(current) = self.current() else {
            return assert_eq!(answer, Do::Nothing);
        };
        let playing = self.state == State::Playing;
        if (if playing { position } else { self.place }) > 3_000 {
            assert_eq!(answer, start(current, 0));
            return self.started(current, 0);
        }
        let previous = song(answer);
        assert_eq!(answer, start(previous, 0));
        assert!(previous < self.count);
        if self.order != Order::Shuffle {
            assert_eq!(previous, (current + self.count - 1) % self.count);
        } else if self.at > 0 {
            self.at -= 1;
            assert_eq!(previous, self.round[self.at], "left the path");
        } else if self.round.len() == usize::from(self.count) {
            assert_eq!(Some(&previous), self.round.last(), "did not wrap");
            self.round.rotate_right(1);
        } else {
            if self.round.is_empty() && self.count > 1 {
                self.round.push(current);
            }
            assert!(!self.round.contains(&previous), "repeated a song");
            let before = self.before.take();
            if before.is_some_and(|song| !self.round.contains(&song)) {
                assert_eq!(Some(previous), before, "forgot the round before");
            }
            self.round.insert(0, previous);
        }
        self.started(previous, 0);
    }

    fn skip(&mut self, by: i32, position: u32, length: u32, answer: Do) {
        let from = match self.state {
            State::Stopped => return assert_eq!(answer, Do::Nothing),
            State::Playing => position,
            State::Paused => self.place,
        };
        let to = (i64::from(from) + i64::from(by)).clamp(0, i64::from(u32::MAX)) as u32;
        let past_end = length != 0 && to >= length;
        match self.state {
            State::Playing if past_end => self.next(answer),
            State::Playing => {
                assert_eq!(answer, start(self.song, to));
                self.started(self.song, to);
            }
            _ => {
                assert_eq!(answer, Do::Nothing);
                self.place = if past_end {
                    length.max(1_000) - 1_000
                } else {
                    to
                };
            }
        }
    }

    fn ended(&mut self, answer: Do) {
        if self.state != State::Playing {
            assert_eq!(answer, Do::Nothing);
        } else if self.order == Order::RepeatOne {
            assert_eq!(answer, start(self.song, 0));
            self.started(self.song, 0);
        } else if self.order == Order::InOrder && self.song == self.count - 1 {
            assert_eq!(answer, Do::Stop);
            self.stopped();
            self.song = 0;
        } else {
            self.next(answer);
        }
    }

    /// Right after `ended`, or a while later: that song is still being heard.
    fn back_to(&mut self, last: u16) {
        if last >= self.count {
            return;
        }
        if self.order == Order::Shuffle && last != self.song {
            if self.at > 0 && self.round[self.at - 1] == last {
                self.at -= 1;
            } else if self.at == 0 && self.before == Some(last) && !self.round.contains(&last) {
                self.before = None;
                self.round.insert(0, last);
            } else if self.at == 0
                && self.round.len() == usize::from(self.count)
                && self.round.last() == Some(&last)
            {
                self.round.rotate_right(1);
            } else {
                (self.round, self.at, self.before) = (vec![last], 0, None);
            }
        }
        self.song = last;
        self.state = State::Playing;
    }

    fn again(&mut self, position: u32, answer: Do) {
        if self.state == State::Playing {
            assert_eq!(answer, start(self.song, position));
            self.place = position;
        } else {
            assert_eq!(answer, Do::Nothing);
        }
    }

    fn failed(&mut self, answer: Do) {
        let failures = self.failures + 1;
        let last = self.order == Order::InOrder && self.song + 1 == self.count;
        if self.state != State::Playing || last {
            self.ended(answer);
        } else if failures == 5 || failures >= self.count {
            assert_eq!(answer, Do::Stop);
            self.stopped();
        } else {
            self.next(answer);
            self.failures = failures;
        }
    }

    fn lost(&mut self, position: u32, answer: Do) {
        if self.state == State::Playing {
            assert_eq!(answer, Do::Pause);
            self.paused(position);
        } else {
            assert_eq!(answer, Do::Nothing);
        }
    }

    fn next_sleep(&mut self, time: u64) {
        let set = self.sleep.filter(|(_, end)| time < *end);
        let minutes = match set.map(|(minutes, _)| minutes) {
            None => 15,
            Some(15) => 30,
            Some(30) => 60,
            Some(60) => 90,
            _ => 0,
        };
        let end = time + u64::from(minutes) * 60_000;
        self.sleep = (minutes > 0).then_some((minutes, end));
        self.silence = false;
    }

    fn tick(&mut self, time: u64, position: u32, answer: Do) {
        let ran_out = self.sleep.is_some_and(|(_, end)| time >= end);
        if ran_out {
            self.sleep = None;
        }
        let pauses = ran_out && self.state == State::Playing && !self.silence;
        assert_eq!(answer, if pauses { Do::Pause } else { Do::Nothing });
        if pauses {
            self.paused(position);
        }
        self.silence = false;
    }

    /// What `save` has to keep.
    fn kept(&self, position: u32) -> (Order, u16, u32) {
        let playing = self.state == State::Playing;
        let place = if playing { position } else { self.place };
        (self.order, self.song, place)
    }

    fn restore(&mut self, saved: Option<(Order, u16, u32)>) {
        if self.state == State::Playing {
            self.state = State::Paused;
        }
        let Some((order, song, place)) = saved else {
            return;
        };
        self.stopped();
        let there = self.count == 0 || song < self.count;
        (self.song, self.place) = if there { (song, place) } else { (0, 0) };
        self.order = order;
        self.new_round();
    }
}

fn random_library(random: &mut Random, old: Option<u16>) -> (u16, Option<u16>) {
    let count = match random.below(20) {
        0 => 0,
        1 => random.below(700) as u16,
        2..=5 => 1 + random.below(3) as u16,
        _ => 1 + random.below(12) as u16,
    };
    let current = match random.below(4) {
        0 => None,
        1 => old,
        _ => Some(random.below(u32::from(count) + 1) as u16),
    };
    (count, current)
}

/// A list of so many songs after some changes: the old numbers, None for new songs.
fn random_list(random: &mut Random, old: u16) -> Vec<Option<u16>> {
    let mut list: Vec<_> = (0..old.min(512)).map(Some).collect();
    let few = 1 + random.below(6);
    match random.below(5) {
        // One or a few are taken out, as with the heart or the ticks in the plugin.
        0 | 1 => {
            for _ in 0..few.min(list.len() as u32) {
                list.remove(random.below(list.len() as u32) as usize);
            }
        }
        2 => list.retain(|_| random.below(2) == 0),
        3 => {
            for _ in 0..few {
                let at = random.below(list.len() as u32 + 1) as usize;
                list.insert(at, None);
            }
        }
        _ => {
            for _ in 0..few.min(list.len() as u32) {
                let song = list.remove(random.below(list.len() as u32) as usize);
                list.insert(random.below(list.len() as u32 + 1) as usize, song);
            }
        }
    }
    list.truncate(512);
    list
}

#[test]
fn agrees_with_the_simple_rules_after_every_random_call() {
    const POSITIONS: [u32; 8] = [0, 1, 2_999, 3_000, 3_001, 59_999, 60_000, u32::MAX];
    const LENGTHS: [u32; 7] = [0, 1, 999, 1_001, 60_000, 200_000, u32::MAX];
    const SKIPS: [i32; 7] = [-10_000, 10_000, -1, 1, 0, i32::MIN, i32::MAX];
    let mut kinds = [0_u32; 4];
    for seed in 0..5_000 {
        let mut random = Random(seed);
        let mut player = Player::new();
        let mut model = Model::default();
        // A run takes about four hours; half of them cross the clock's end.
        let mut time = u64::from(u32::MAX) - random.next() % 30_000_000;
        let mut saves = vec![(model.kept(0), player.save(0))];
        for step in 0..200 {
            time += match random.below(8) {
                0 => u64::from(random.below(20 * MINUTE)),
                1 => u64::from(random.below(MINUTE)),
                _ => u64::from(random.below(1_200)),
            };
            let now = time as u32;
            let position = match random.below(3) {
                0 => random.below(300_000),
                _ => random.one_of(&POSITIONS),
            };
            let before = player.state();
            // Ends and failures come in runs, or five in a row would be rare.
            let call = if step % 40 > 30 {
                90
            } else {
                random.below(100)
            };
            let answer = match call {
                0..=3 => {
                    let (count, current) = random_library(&mut random, player.current());
                    let answer = player.library(count, current, random.next() as u32);
                    model.library(count, current, answer);
                    answer
                }
                4..=15 => {
                    let picked = random.below(u32::from(model.count) + 2) as u16;
                    let answer = player.play(picked);
                    model.play(picked, answer);
                    answer
                }
                16..=25 => {
                    let answer = player.toggle(position);
                    model.toggle(position, answer);
                    answer
                }
                26..=37 => {
                    let answer = player.next();
                    model.next(answer);
                    answer
                }
                38..=53 => {
                    let answer = player.previous(position);
                    model.previous(position, answer);
                    answer
                }
                54..=59 => {
                    let by = random.one_of(&SKIPS);
                    let length = random.one_of(&LENGTHS);
                    let answer = player.skip(by, position, length);
                    model.skip(by, position, length, answer);
                    answer
                }
                60 => {
                    let answer = player.stop();
                    assert_eq!(answer, Do::Stop);
                    model.stopped();
                    answer
                }
                61..=63 => {
                    player.next_order();
                    model.order = match model.order {
                        Order::InOrder => Order::RepeatAll,
                        Order::RepeatAll => Order::RepeatOne,
                        Order::RepeatOne => Order::Shuffle,
                        Order::Shuffle => Order::InOrder,
                    };
                    model.new_round();
                    Do::Nothing
                }
                64..=66 => {
                    player.next_sleep(now);
                    model.next_sleep(time);
                    Do::Nothing
                }
                67..=78 => {
                    let coming = player.coming();
                    let answer = player.ended();
                    let started = match answer {
                        Do::Start { song, at_ms: 0 } => Some(song),
                        _ => None,
                    };
                    assert_eq!(coming, started, "run {seed}, step {step}");
                    model.ended(answer);
                    answer
                }
                79 => {
                    let answer = player.lost(position);
                    model.lost(position, answer);
                    answer
                }
                80 => {
                    let answer = player.again(position);
                    model.again(position, answer);
                    answer
                }
                81 => {
                    // A song comes to its end, and somebody taps while it is still being heard.
                    let last = player.current();
                    let was = (player.state(), player.order(), player.coming());
                    let answer = player.ended();
                    model.ended(answer);
                    if was.0 == State::Playing
                        && let Some(last) = last
                    {
                        player.back_to(last);
                        model.back_to(last);
                        check(&player, State::Playing, Some(last), 0);
                        assert_eq!((player.state(), player.order(), player.coming()), was);
                    }
                    Do::Nothing
                }
                82..=84 => {
                    let list = random_list(&mut random, model.count);
                    let answer = change(&mut player, model.count, &list);
                    model.list_changed(&list, player.current(), answer);
                    answer
                }
                85..=87 => {
                    let answer = player.tick(now, position);
                    model.tick(time, position, answer);
                    answer
                }
                88 => {
                    if saves.len() == 8 {
                        saves.remove(0);
                    }
                    saves.push((model.kept(position), player.save(position)));
                    Do::Nothing
                }
                89 => {
                    let (kept, mut saved) = random.one_of(&saves);
                    let damage = random.below(3) == 0;
                    if damage {
                        saved[random.below(16) as usize] ^= 1 << random.below(8);
                    }
                    player.restore(&saved);
                    model.restore((!damage).then_some(kept));
                    assert_ne!(player.state(), State::Playing);
                    Do::Nothing
                }
                _ => {
                    let answer = player.failed();
                    model.failed(answer);
                    answer
                }
            };
            model.silence |= model.state != State::Playing;

            let place = format!("run {seed}, step {step}, call {call}: {answer:?}");
            assert_eq!(player.state(), model.state, "{place}");
            assert_eq!(player.current(), model.current(), "{place}");
            assert_eq!(player.place_ms(), model.place, "{place}");
            assert_eq!(player.order(), model.order, "{place}");
            assert_eq!(
                player.sleep_minutes(now),
                model.sleep_minutes(time),
                "{place}"
            );

            // What holds whatever the model says.
            let count = model.count;
            assert!(player.current().is_none_or(|song| song < count), "{place}");
            assert_eq!(player.current().is_none(), count == 0, "{place}");
            assert!(player.state() == State::Stopped || count > 0, "{place}");
            match answer {
                Do::Start { song, at_ms } => {
                    check(&player, State::Playing, Some(song), at_ms);
                }
                Do::Pause => check(&player, State::Paused, player.current(), position),
                Do::Stop => check(&player, State::Stopped, player.current(), 0),
                Do::Nothing if call != 89 => assert_eq!(player.state(), before, "{place}"),
                Do::Nothing => {}
            }
            kinds[match answer {
                Do::Nothing => 0,
                Do::Start { .. } => 1,
                Do::Pause => 2,
                Do::Stop => 3,
            }] += 1;
        }
    }
    // The calls above really reach every kind of answer.
    assert!(kinds.iter().all(|times| *times > 10_000), "{kinds:?}");
}

#[test]
fn a_restarted_player_goes_on_where_the_old_one_was() {
    let mut random = Random(77);
    for _ in 0..20_000 {
        let count = 1 + random.below(u32::from(MAX_SONGS)) as u16;
        let order = random.one_of(&ORDERS);
        let picked = random.below(u32::from(count)) as u16;
        let mut old = playing(count, order, picked);
        let position = random.next() as u32;
        match random.below(3) {
            0 => {}
            1 => assert_eq!(old.toggle(position), Do::Pause),
            _ => {
                old.next();
            }
        }
        let saved = old.save(position);
        let mut new = player(count, random.one_of(&ORDERS), random.next() as u32);
        new.restore(&saved);
        check(&new, State::Stopped, old.current(), position);
        assert_eq!(new.order(), order);
        assert_eq!(new.save(0), saved);
        assert_eq!(new.toggle(0), start(old.current().unwrap(), position));
    }
}

#[test]
fn random_bytes_are_no_saved_state() {
    let mut random = Random(5);
    let mut player = player(9, Order::RepeatAll, 1);
    for _ in 0..200_000 {
        let mut bytes = [0; 24];
        for eight in bytes.chunks_exact_mut(8) {
            eight.copy_from_slice(&random.next().to_le_bytes());
        }
        let len = if random.below(2) == 0 {
            SAVED
        } else {
            random.below(25) as usize
        };
        if random.below(2) == 0 {
            bytes[..4].copy_from_slice(b"BPS1");
            bytes[4] &= 3;
            bytes[5] = 0;
        }
        player.restore(&bytes[..len]);
        check(&player, State::Stopped, Some(0), 0);
        assert_eq!(player.order(), Order::RepeatAll);
    }
}
