mod common;

use band_upload::receiver::{Band, FULL_PACE, Receiver};
use band_upload::wire::{self, News, Outcome, PIECE, Request, Status};
use common::*;

type Phone = Receiver<Handle>;

fn ask(receiver: &mut Phone, band: &mut FakeBand, number: u8, request: &Request) -> Vec<u8> {
    band.said.clear();
    receiver.take(band, wire::request(number, request).as_bytes());
    band.heard().unwrap_or_default()
}

fn begin(receiver: &mut Phone, band: &mut FakeBand, song: &Song) -> Outcome {
    outcome(&ask(
        receiver,
        band,
        7,
        &begins(&song.stream(), song, false),
    ))
}

fn begins(stream: &[u8], song: &Song, again: bool) -> Request<'static> {
    Request::Begin {
        sum: sum(stream),
        plan: song.plan(),
        song: sum(&song.record()),
        again,
    }
}

fn finish(receiver: &mut Phone, band: &mut FakeBand, song: &Song) -> Outcome {
    outcome(&ask(
        receiver,
        band,
        8,
        &Request::Finish {
            sum: sum(&song.stream()),
        },
    ))
}

/// A whole upload without any trouble. Answers what the band said last.
fn upload(receiver: &mut Phone, band: &mut FakeBand, song: &Song) -> Outcome {
    let begun = begin(receiver, band, song);
    if begun != Outcome::new(Status::Done, 0) {
        return begun;
    }
    for piece in pieces(&song.stream()) {
        receiver.take(band, &piece);
    }
    finish(receiver, band, song)
}

fn uploaded(songs: &[Song]) -> FakeBand {
    let (mut band, mut receiver) = (FakeBand::default(), Phone::new());
    for (index, song) in songs.iter().enumerate() {
        let number = index as u32 + 1;
        assert_eq!(
            upload(&mut receiver, &mut band, song),
            Outcome::new(Status::Done, number)
        );
    }
    band
}

/// Nothing is open, no memory is out, and only files of songs are left.
fn clean(band: &FakeBand) {
    assert_eq!((band.open, band.windows), (0, 0));
    let songs = band.found();
    let covers = songs.iter().filter(|song| song.cover.is_some()).count();
    let list = usize::from(band.files.contains_key("songs.bin"));
    assert_eq!(
        band.files.len(),
        songs.len() + covers + list,
        "{:?}",
        band.names()
    );
}

#[test]
fn songs_arrive_byte_for_byte() {
    let sizes = [
        (104, 0),
        (4096, 4096),
        (4097, 4095),
        (PIECE * 9, 1),
        (PIECE * 9 + 1, 67_612),
        (100_000, 67_612),
        (12_288, 0),
    ];
    let songs: Vec<_> = sizes
        .iter()
        .zip(1..)
        .map(|((music, cover), seed)| Song::new(seed, *music, *cover))
        .collect();
    let band = uploaded(&songs);
    assert_eq!(band.found(), songs);
    clean(&band);
}

/// The Band 9 Pro has an older drawing library, whose pictures begin with other bytes.
#[test]
fn a_band_can_have_its_own_kind_of_covers() {
    const HEAD: [u8; 4] = *b"HEAD";
    for size in [13, 4096, 67_612] {
        let song = Song::new(7, 9000, size);
        let (mut band, mut receiver) = (FakeBand::default(), Phone::new());
        band.cover_head = Some(HEAD);
        let done = upload(&mut receiver, &mut band, &song);
        assert_eq!(done, Outcome::new(Status::Done, 1));
        let found = band.found().remove(0);
        let (head, pixels) = (HEAD, &song.cover.as_ref().unwrap()[12..]);
        assert_eq!(found.cover.unwrap(), [&head, pixels].concat());
        assert_eq!(found.music, song.music);
        // The phone may send it again: it is known.
        let all = Outcome::new(Status::Done, song.plan().pieces());
        let again = begins(&song.stream(), &song, true);
        assert_eq!(outcome(&ask(&mut receiver, &mut band, 1, &again)), all);
    }
}

#[test]
fn pieces_may_overtake_each_other() {
    let song = Song::new(3, 200_000, 67_612);
    for seed in 1..40 {
        let (mut band, mut receiver, mut dice) = (FakeBand::default(), Phone::new(), Dice(seed));
        begin(&mut receiver, &mut band, &song);
        let pieces = pieces(&song.stream());
        // Up to 15 are under way, never further ahead of the oldest one, and any of them
        // may be the next to arrive.
        let (mut next, mut under_way) = (0, Vec::new());
        loop {
            let oldest = under_way.iter().min().copied().unwrap_or(next);
            while next < pieces.len().min(oldest + usize::from(FULL_PACE)) {
                under_way.push(next);
                next += 1;
            }
            if under_way.is_empty() {
                break;
            }
            let piece = under_way.swap_remove(dice.below(under_way.len()));
            receiver.take(&mut band, &pieces[piece]);
        }
        assert!(band.said.is_empty(), "{:?}", band.said);
        assert_eq!(
            finish(&mut receiver, &mut band, &song).status,
            Status::Done,
            "seed {seed}"
        );
        assert_eq!(band.found(), [song.clone()]);
        clean(&band);
    }
}

#[test]
fn pieces_that_come_twice_change_nothing() {
    let song = Song::new(4, 60_000, 5_000);
    let (mut band, mut receiver) = (FakeBand::default(), Phone::new());
    begin(&mut receiver, &mut band, &song);
    let pieces = pieces(&song.stream());
    for (index, piece) in pieces.iter().enumerate() {
        receiver.take(&mut band, piece);
        receiver.take(&mut band, piece);
        receiver.take(&mut band, &pieces[index.saturating_sub(5)]);
    }
    assert!(band.said.is_empty());
    assert_eq!(finish(&mut receiver, &mut band, &song).status, Status::Done);
    assert_eq!(band.found(), [song]);
}

#[test]
fn a_lost_piece_is_noticed_and_can_be_sent_again() {
    let song = Song::new(5, 90_000, 0);
    let (mut band, mut receiver) = (FakeBand::default(), Phone::new());
    begin(&mut receiver, &mut band, &song);
    let pieces = pieces(&song.stream());
    band.said.clear();
    for (index, piece) in pieces.iter().enumerate() {
        if index != 20 {
            receiver.take(&mut band, piece);
        }
    }
    let missing = Outcome::new(Status::Incomplete, 20);
    assert_eq!(band.said.len(), 1, "it says so once");
    assert_eq!(outcome(&band.said[0]), missing);
    assert_eq!(finish(&mut receiver, &mut band, &song), missing);
    assert_eq!(
        begin(&mut receiver, &mut band, &song),
        Outcome::new(Status::Done, 20)
    );
    for piece in &pieces[20..] {
        receiver.take(&mut band, piece);
    }
    assert_eq!(finish(&mut receiver, &mut band, &song).status, Status::Done);
    assert_eq!(band.found(), [song]);
    clean(&band);
}

#[test]
fn an_interrupted_song_goes_on_where_it_stopped() {
    let (song, other) = (Song::new(6, 70_000, 9_000), Song::new(7, 10_000, 0));
    let (mut band, mut receiver) = (FakeBand::default(), Phone::new());
    let pieces = pieces(&song.stream());
    begin(&mut receiver, &mut band, &song);
    pieces[..50]
        .iter()
        .for_each(|piece| receiver.take(&mut band, piece));
    assert_eq!(
        receiver.progress(),
        Some((50 * PIECE as u32, song.plan().total()))
    );
    // Saying hello again, as a new session does, leaves it alone.
    ask(&mut receiver, &mut band, 1, &Request::Hello { version: 1 });
    assert_eq!(
        begin(&mut receiver, &mut band, &song),
        Outcome::new(Status::Done, 50)
    );
    // Another song takes its place, and the storage is free again.
    assert_eq!(
        upload(&mut receiver, &mut band, &other).status,
        Status::Done
    );
    assert_eq!(band.found(), [other]);
    clean(&band);
    assert_eq!(
        finish(&mut receiver, &mut band, &song).status,
        Status::Unknown
    );
}

#[test]
fn cancel_gives_everything_back() {
    let song = Song::new(8, 70_000, 9_000);
    let (mut band, mut receiver) = (FakeBand::default(), Phone::new());
    begin(&mut receiver, &mut band, &song);
    let pieces = pieces(&song.stream());
    pieces[..70]
        .iter()
        .for_each(|piece| receiver.take(&mut band, piece));
    let cancel = Request::Cancel {
        sum: sum(&song.stream()),
    };
    assert_eq!(
        outcome(&ask(&mut receiver, &mut band, 9, &cancel)).status,
        Status::Done
    );
    assert!(band.files.is_empty(), "{:?}", band.names());
    clean(&band);
    // What was still under way is not mistaken for a new song.
    receiver.take(&mut band, &pieces[70]);
    receiver.take(&mut band, &pieces[71]);
    assert_eq!(band.said.len(), 1, "it says so once");
    assert_eq!(outcome(&band.said[0]).status, Status::Unknown);
    assert!(band.files.is_empty());
    assert_eq!(
        outcome(&ask(&mut receiver, &mut band, 9, &cancel)).status,
        Status::Done
    );
}

#[test]
fn asking_again_for_a_lost_answer_is_harmless() {
    let song = Song::new(9, 30_000, 0);
    let (mut band, mut receiver) = (FakeBand::default(), Phone::new());
    band.deaf = true;
    let request = begins(&song.stream(), &song, false);
    receiver.take(&mut band, wire::request(1, &request).as_bytes());
    band.deaf = false;
    begin(&mut receiver, &mut band, &song);
    pieces(&song.stream())
        .iter()
        .for_each(|piece| receiver.take(&mut band, piece));
    for _ in 0..3 {
        assert_eq!(
            finish(&mut receiver, &mut band, &song),
            Outcome::new(Status::Done, 1)
        );
    }
    assert_eq!(band.found(), [song.clone()]);
    // Sending the same song once more on purpose works, too.
    assert_eq!(
        upload(&mut receiver, &mut band, &song),
        Outcome::new(Status::Done, 2)
    );
    assert_eq!(band.found(), [song.clone(), song]);
}

/// The answer to Finish got lost, and maybe the band's power, too.
#[test]
fn a_song_that_is_there_already_is_recognized() {
    let songs: Vec<_> = (15..18).map(|seed| Song::new(seed, 9_000, 300)).collect();
    let mut band = uploaded(&songs);
    let mut receiver = Phone::new();
    for (index, song) in songs.iter().enumerate() {
        let all = Outcome::new(Status::Done, song.plan().pieces());
        let again = begins(&song.stream(), song, true);
        assert_eq!(outcome(&ask(&mut receiver, &mut band, 1, &again)), all);
        let number = index as u32 + 1;
        assert_eq!(
            finish(&mut receiver, &mut band, song),
            Outcome::new(Status::Done, number)
        );
    }
    assert_eq!(band.found(), songs);
    // One that is not there, or not any more, is sent.
    delete(&mut band, 1);
    for song in [&songs[1], &Song::new(19, 9_000, 300)] {
        let again = begins(&song.stream(), song, true);
        let start = Outcome::new(Status::Done, 0);
        assert_eq!(outcome(&ask(&mut receiver, &mut band, 1, &again)), start);
        assert_eq!(upload(&mut receiver, &mut band, song).status, Status::Done);
    }
    assert_eq!(band.found()[1], songs[1]);
    clean(&band);
}

/// The power goes before every single step. Bytes without a sync are lost, are kept, or half of
/// the last write is there. The player's folder is empty, has songs, or has a gap.
#[test]
fn a_power_cut_at_any_moment_leaves_whole_songs_only() {
    let new = Song::new(20, 9_000, 5_000);
    let olds = [
        vec![],
        vec![Song::new(21, 5_000, 0), Song::new(22, 5_000, 300)],
        vec![
            Song::new(23, 5_000, 200),
            Song::new(24, 5_000, 300),
            Song::new(25, 700, 0),
        ],
    ];
    let mut cuts = 0;
    for (case, old) in olds.iter().enumerate() {
        let start = || {
            let mut band = uploaded(old);
            if case == 2 {
                delete(&mut band, 1); // deleted on the band, its files are gone
            }
            let before = band.found();
            band.steps = 0;
            (band, before)
        };
        let (mut band, before) = start();
        upload(&mut Phone::new(), &mut band, &new);
        let steps = band.steps;
        let mut after = before.clone();
        after.insert(if case == 2 { 1 } else { before.len() }, new.clone());
        assert_eq!(band.found(), after);
        for cut in 0..=steps {
            for (keep, torn) in [(false, false), (true, false), (true, true)] {
                let (mut band, _) = start();
                (band.cut, band.torn) = (Some(cut), torn);
                upload(&mut Phone::new(), &mut band, &new);
                let mut band = band.restart(keep);
                let found = band.found();
                assert!(
                    found == before || found == after,
                    "case {case}, cut {cut}: {found:?}"
                );
                // The next start cleans up, and the song can be sent.
                let mut receiver = Phone::new();
                receiver.tidy(&mut band);
                assert_eq!(band.found(), found, "tidying touched a song");
                clean(&band);
                if found == before {
                    assert_eq!(upload(&mut receiver, &mut band, &new).status, Status::Done);
                    assert_eq!(band.found(), after);
                    clean(&band);
                }
                cuts += 1;
            }
        }
    }
    assert_eq!(cuts, 159);
}

fn delete(band: &mut FakeBand, index: usize) {
    let mut list = band.get("songs.bin").unwrap();
    list[64 + 512 * index..][..4].fill(0);
    band.put("songs.bin", &list);
    band.files.remove(&format!("s{:03}.bin", index + 1));
    band.files.remove(&format!("c{:03}.bin", index + 1));
}

#[test]
fn an_error_at_any_moment_leaves_whole_songs_only() {
    let (old, new) = (Song::new(30, 5_000, 300), Song::new(31, 9_000, 5_000));
    for (case, before) in [vec![], vec![old.clone()]].into_iter().enumerate() {
        let steps = {
            let mut band = uploaded(&before);
            band.steps = 0;
            upload(&mut Phone::new(), &mut band, &new);
            band.steps
        };
        for fail in 1..=steps {
            for fail_late in [false, true] {
                let (mut band, mut receiver) = (uploaded(&before), Phone::new());
                (band.steps, band.fail, band.fail_late) = (0, Some(fail), fail_late);
                let said = upload(&mut receiver, &mut band, &new);
                let found = band.found();
                let mut after = before.clone();
                after.push(new.clone());
                let place = format!("case {case}, step {fail}, late {fail_late}: {said:?}");
                if said.status == Status::Done {
                    assert_eq!(found, after, "{place}");
                } else {
                    assert_eq!(said, Outcome::new(Status::Storage, 5), "{place}");
                    assert_eq!(found, before, "{place}");
                }
                assert_eq!((band.open, band.windows), (0, 0), "{place}");
                // The next try works.
                receiver.tidy(&mut band);
                clean(&band);
                if found == before {
                    assert_eq!(upload(&mut receiver, &mut band, &new).status, Status::Done);
                }
                assert_eq!(band.found(), after, "{place}");
                clean(&band);
            }
        }
    }
}

#[test]
fn a_full_band_refuses_before_anything_is_sent() {
    let song = Song::new(40, 500_000, 0);
    let (mut band, mut receiver) = (FakeBand::default(), Phone::new());
    band.free = 500_000;
    assert_eq!(begin(&mut receiver, &mut band, &song).status, Status::Full);
    assert!(band.files.is_empty());
    clean(&band);
}

#[test]
fn storage_that_runs_out_during_a_transfer_is_given_back() {
    let song = Song::new(41, 5 << 20, 67_612);
    let (mut band, mut receiver) = (FakeBand::default(), Phone::new());
    band.free = 6 << 20;
    begin(&mut receiver, &mut band, &song);
    band.said.clear();
    for (index, piece) in pieces(&song.stream()).iter().enumerate() {
        if index == 3_000 {
            band.free -= 2 << 20; // something else on the band takes it
        }
        receiver.take(&mut band, piece);
    }
    assert_eq!(band.said.len(), 1);
    assert_eq!(outcome(&band.said[0]).status, Status::Full);
    assert!(band.files.is_empty());
    assert_eq!(finish(&mut receiver, &mut band, &song).status, Status::Full);
    clean(&band);
}

#[test]
fn a_wrong_checksum_or_a_useless_song_is_not_taken() {
    let song = Song::new(42, 20_000, 700);
    let (mut band, mut receiver) = (FakeBand::default(), Phone::new());
    begin(&mut receiver, &mut band, &song);
    let mut pieces = pieces(&song.stream());
    pieces[30][100] ^= 1;
    pieces
        .iter()
        .for_each(|piece| receiver.take(&mut band, piece));
    assert_eq!(
        finish(&mut receiver, &mut band, &song).status,
        Status::Damaged
    );
    assert!(band.files.is_empty());

    let mut lies = song.stream();
    for (at, value) in [(0, 1), (10, 0), (4, 0)] {
        let original = lies[at];
        lies[at..at + 1].fill(value);
        if at == 4 {
            lies[4..8].fill(0); // a song without a length
        }
        let pieces = common::pieces(&lies);
        let request = begins(&lies, &song, false);
        ask(&mut receiver, &mut band, 1, &request);
        pieces
            .iter()
            .for_each(|piece| receiver.take(&mut band, piece));
        assert_eq!(
            outcome(&band.said[0]).status,
            Status::NotPlayable,
            "byte {at}"
        );
        assert!(band.files.is_empty());
        lies[at] = original;
    }
}

#[test]
fn places_of_deleted_songs_are_used_again() {
    let songs: Vec<_> = (50..54).map(|seed| Song::new(seed, 5_000, 300)).collect();
    let mut band = uploaded(&songs);
    delete(&mut band, 1);
    delete(&mut band, 2);
    let mut receiver = Phone::new();
    let new: Vec<_> = (60..63).map(|seed| Song::new(seed, 6_000, 0)).collect();
    for (song, number) in new.iter().zip([2, 3, 5]) {
        assert_eq!(
            upload(&mut receiver, &mut band, song),
            Outcome::new(Status::Done, number)
        );
    }
    let want = [&songs[0], &new[0], &new[1], &songs[3], &new[2]].map(Clone::clone);
    assert_eq!(band.found(), want);
    clean(&band);
}

/// The same song was sent directly and is in a pack as well, with the same number in it.
#[test]
fn two_copies_of_a_song_are_told_apart() {
    let song = Song::new(80, 5_000, 300);
    let marks = |band: &mut FakeBand| {
        let mut marks = Vec::new();
        band.each_song(&mut |entry, record, folder| {
            marks.push((entry.own, wire::mark(record, folder)));
        });
        marks
    };
    for own_goes in [true, false] {
        let mut band = uploaded(std::slice::from_ref(&song));
        band.packs = vec![song.clone()];
        let [(true, own), (false, pack)] = marks(&mut band)[..] else {
            panic!("two copies");
        };
        assert_ne!(own, pack);
        let mut receiver = Phone::new();
        let gone = if own_goes { own } else { pack };
        receiver.take(&mut band, wire::delete(1, [gone].into_iter()).as_bytes());
        let left = if own_goes { pack } else { own };
        assert_eq!(marks(&mut band), [(!own_goes, left)]);
        clean(&band);
    }
}

#[test]
fn a_list_with_999_songs_is_full() {
    let mut band = uploaded(&[Song::new(70, 200, 0)]);
    let mut list = band.get("songs.bin").unwrap();
    let record = list[64..].to_vec();
    (1..999).for_each(|_| list.extend(&record));
    list[4..6].copy_from_slice(&999u16.to_le_bytes());
    band.put("songs.bin", &list);
    let (mut receiver, song) = (Phone::new(), Song::new(71, 300, 0));
    let before = band.files.len();
    assert_eq!(
        begin(&mut receiver, &mut band, &song).status,
        Status::TooMany
    );
    assert_eq!(band.files.len(), before);
    list[64 + 512 * 998..][..4].fill(0);
    band.put("songs.bin", &list);
    assert_eq!(
        upload(&mut receiver, &mut band, &song),
        Outcome::new(Status::Done, 999)
    );
    assert!(band.files.contains_key("s999.bin"));
}

#[test]
fn a_list_that_cannot_be_read_is_left_alone() {
    let good = uploaded(&[Song::new(72, 300, 100)]);
    let list = good.get("songs.bin").unwrap();
    let mut wrong_version = list.clone();
    wrong_version[3] = b'2';
    let mut too_long = list.clone();
    too_long[4] = 5;
    for bad in [vec![], list[..30].to_vec(), wrong_version, too_long] {
        let mut band = good.restart(true);
        band.put("songs.bin", &bad);
        let names = band.files.len();
        let mut receiver = Phone::new();
        receiver.tidy(&mut band);
        let said = begin(&mut receiver, &mut band, &Song::new(73, 300, 0));
        assert_eq!(said.status, Status::ListUnreadable);
        assert_eq!(
            (band.files.len(), band.get("songs.bin")),
            (names, Some(bad))
        );
        assert_eq!((band.open, band.windows), (0, 0));
    }
}

#[test]
fn the_phone_learns_what_is_there() {
    let songs: Vec<_> = (80..83).map(|seed| Song::new(seed, 5_000, 0)).collect();
    let mut band = uploaded(&songs);
    band.packs = (0..40)
        .map(|n| Song {
            title: "ü".repeat(47),
            artist: format!("{n:095}"),
            ..Song::new(n + 1, 300, 0)
        })
        .collect();
    band.put("music.new", b"left behind by a cut");
    band.free = 50 << 20;
    let mut receiver = Phone::new();
    let hello = ask(
        &mut receiver,
        &mut band,
        200,
        &Request::Hello { version: 1 },
    );
    let Some(News::Answer {
        number: 200,
        pace: 15,
        answer: wire::Answer::Hello(hello),
    }) = wire::read_news(&hello)
    else {
        panic!("{hello:?}")
    };
    assert_eq!((hello.version, hello.songs, hello.player), (1, 43, "1.0.0"));
    assert_eq!(hello.extras, wire::EXTRAS);
    assert_eq!(
        u64::from(hello.free),
        ((50 << 20)
            - band
                .files
                .values()
                .map(|f| f.borrow().now.len() as u64)
                .sum::<u64>())
            >> 10
    );
    assert!(!band.files.contains_key("music.new"));

    let (mut from, mut found, mut messages) = (0, Vec::new(), 0);
    while from < 43 {
        let page = ask(&mut receiver, &mut band, 5, &Request::List { from });
        let Some(News::Answer {
            number: 5,
            answer: wire::Answer::List(page),
            ..
        }) = wire::read_news(&page)
        else {
            panic!("{page:?}")
        };
        assert_eq!((page.songs, page.first), (43, from));
        assert_ne!(page.count, 0);
        found.extend(page.iter().map(|e| {
            (
                e.title.to_owned(),
                e.artist.to_owned(),
                e.bytes,
                e.length_ms,
                e.own,
            )
        }));
        from += u16::from(page.count);
        messages += 1;
    }
    let want: Vec<_> = songs
        .iter()
        .map(|song| (song, true))
        .chain(band.packs.iter().map(|song| (song, false)))
        .map(|(s, own)| {
            (
                s.title.clone(),
                s.artist.clone(),
                s.music.len() as u32,
                s.length_ms,
                own,
            )
        })
        .collect();
    assert_eq!(found, want);
    assert!(messages <= 21, "{messages}");
    // Asking behind the end is no trouble either.
    for from in [43, 44, u16::MAX] {
        let page = ask(&mut receiver, &mut band, 5, &Request::List { from });
        assert!(matches!(
            wire::read_news(&page),
            Some(News::Answer { answer: wire::Answer::List(page), .. }) if page.count == 0
        ));
    }
}

/// Every song with its mark, as the phone gets them.
fn marked(receiver: &mut Phone, band: &mut FakeBand) -> Vec<(u32, String)> {
    let (mut found, mut songs) = (Vec::new(), 1);
    while found.len() < songs {
        let from = found.len() as u16;
        let page = ask(receiver, band, 6, &Request::List { from });
        let Some(News::Answer {
            number: 6,
            answer: wire::Answer::List(page),
            ..
        }) = wire::read_news(&page)
        else {
            panic!("{page:?}")
        };
        songs = page.songs.into();
        assert!(page.first == from && (page.count != 0 || songs == 0));
        found.extend(page.iter().map(|e| (e.mark, e.title.to_owned())));
    }
    found
}

/// How many are left, and the status.
fn deletes(receiver: &mut Phone, band: &mut FakeBand, marks: &[u32]) -> (Status, u32) {
    band.said.clear();
    receiver.take(band, wire::delete(9, marks.iter().copied()).as_bytes());
    let said = band.heard().unwrap_or_default();
    let Some(News::Answer {
        number: 9,
        answer: wire::Answer::Delete { outcome, .. },
        ..
    }) = wire::read_news(&said)
    else {
        panic!("{said:?}")
    };
    (outcome.status, outcome.value)
}

#[test]
fn the_phone_can_delete_what_it_was_shown() {
    let mut songs: Vec<_> = (300..340).map(|seed| Song::new(seed, 900, 100)).collect();
    // Two copies are two songs.
    songs[7] = songs[6].clone();
    let mut band = uploaded(&songs);
    band.packs = (1..4).map(|seed| Song::new(seed, 500, 0)).collect();
    let mut receiver = Phone::new();
    let shown = marked(&mut receiver, &mut band);
    assert_eq!(shown.len(), 43);
    let different: std::collections::BTreeSet<_> = shown.iter().map(|(mark, _)| mark).collect();
    assert_eq!(different.len(), 43);
    for (at, song) in songs.iter().chain(&band.packs).enumerate() {
        assert_eq!(shown[at].1, song.title);
    }

    // One of the copies, some others, one from a pack, and one that was never there.
    let marks: Vec<_> = [0, 7, 12, 39, 41].map(|at: usize| shown[at].0).to_vec();
    let asked = [&marks[..], &[0xDEAD_BEEF]].concat();
    assert_eq!(deletes(&mut receiver, &mut band, &asked), (Status::Done, 0));
    let mut left = songs.clone();
    for at in [39, 12, 7, 0] {
        left.remove(at);
    }
    assert_eq!(band.found(), left);
    assert_eq!(band.packs.len(), 2);
    clean(&band);
    // Asking again changes nothing, and neither does asking for nothing.
    assert_eq!(deletes(&mut receiver, &mut band, &asked), (Status::Done, 0));
    assert_eq!(deletes(&mut receiver, &mut band, &[]), (Status::Done, 0));
    let after = marked(&mut receiver, &mut band);
    let expected: Vec<_> = shown
        .into_iter()
        .filter(|(mark, _)| !marks.contains(mark))
        .collect();
    assert_eq!(after, expected);
}

#[test]
fn a_song_that_plays_takes_a_second_wish() {
    let songs: Vec<_> = (350..354).map(|seed| Song::new(seed, 900, 0)).collect();
    let mut band = uploaded(&songs);
    let mut receiver = Phone::new();
    let shown = marked(&mut receiver, &mut band);
    let marks = [shown[1].0, shown[2].0];
    band.playing.push(marks[0]);
    assert_eq!(deletes(&mut receiver, &mut band, &marks), (Status::Done, 1));
    assert_eq!(band.found().len(), 3);
    assert_eq!(deletes(&mut receiver, &mut band, &marks), (Status::Done, 0));
    assert_eq!(band.found(), [songs[0].clone(), songs[3].clone()]);
    clean(&band);
}

#[test]
fn deleting_does_not_disturb_an_upload() {
    let songs: Vec<_> = (360..364).map(|seed| Song::new(seed, 900, 200)).collect();
    let mut band = uploaded(&songs);
    let (mut receiver, new) = (Phone::new(), Song::new(370, 40_000, 3_000));
    let shown = marked(&mut receiver, &mut band);
    begin(&mut receiver, &mut band, &new);
    let pieces = pieces(&new.stream());
    for (at, piece) in pieces.iter().enumerate() {
        if at == pieces.len() / 2 {
            assert_eq!(
                deletes(&mut receiver, &mut band, &[shown[2].0]),
                (Status::Done, 0)
            );
        }
        receiver.take(&mut band, piece);
    }
    // It takes the place that has become free.
    assert_eq!(
        finish(&mut receiver, &mut band, &new),
        Outcome::new(Status::Done, 3)
    );
    let want = [&songs[0], &songs[1], &new, &songs[3]].map(Clone::clone);
    assert_eq!(band.found(), want);
    clean(&band);
    // The song in the same place has another mark: the old wish does not touch it.
    assert_eq!(
        deletes(&mut receiver, &mut band, &[shown[2].0]),
        (Status::Done, 0)
    );
    assert_eq!(band.found(), want);
}

#[test]
fn the_phone_learns_that_deleting_failed() {
    let mut band = uploaded(&[Song::new(380, 900, 0)]);
    let mut receiver = Phone::new();
    let shown = marked(&mut receiver, &mut band);
    band.fail = Some(band.steps + 1);
    assert_eq!(
        deletes(&mut receiver, &mut band, &[shown[0].0]),
        (Status::Storage, 5)
    );
    assert_eq!(band.found().len(), 1);
    assert_eq!(
        deletes(&mut receiver, &mut band, &[shown[0].0]),
        (Status::Done, 0)
    );
    assert!(marked(&mut receiver, &mut band).is_empty());
}

#[test]
fn the_band_sets_the_pace() {
    let song = Song::new(90, 100_000, 0);
    let (mut band, mut receiver) = (FakeBand::default(), Phone::new());
    begin(&mut receiver, &mut band, &song);
    band.said.clear();
    let pieces = pieces(&song.stream());
    let mut told = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        match index {
            50 => band.pace = 4,
            60 => band.deaf = true,
            61 => band.pace = 1,
            65 => band.deaf = false,
            90 => band.pace = 15,
            _ => {}
        }
        receiver.take(&mut band, piece);
        for news in band.said.drain(..) {
            match wire::read_news(&news) {
                Some(News::Pace { pace, .. }) => told.push((index, pace)),
                other => panic!("{other:?}"),
            }
        }
    }
    // What could not be said is said as soon as it can be.
    assert_eq!(told, [(50, 4), (65, 1), (90, 15)]);
    assert_eq!(finish(&mut receiver, &mut band, &song).status, Status::Done);
}

/// The song on its way does not read the answer to Delete, so that one tells it nothing.
#[test]
fn a_new_pace_is_told_even_if_songs_are_deleted_meanwhile() {
    let (old, song) = (Song::new(94, 5_000, 0), Song::new(95, 60_000, 0));
    let (mut band, mut receiver) = (uploaded(&[old]), Phone::new());
    begin(&mut receiver, &mut band, &song);
    let pieces = pieces(&song.stream());
    let mut told = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        if index == 20 {
            band.pace = 1;
            let gone = wire::mark(&band.record(0).unwrap(), "own");
            receiver.take(&mut band, wire::delete(9, [gone].into_iter()).as_bytes());
        }
        band.said.clear();
        receiver.take(&mut band, piece);
        for news in &band.said {
            if let Some(News::Pace { pace, .. }) = wire::read_news(news) {
                told.push((index, pace));
            }
        }
    }
    assert_eq!(told, [(20, 1)]);
    assert_eq!(finish(&mut receiver, &mut band, &song).status, Status::Done);
}

/// Whatever arrives, the songs stay as they are and nothing breaks.
#[test]
fn nonsense_does_no_harm() {
    let songs = [Song::new(91, 5_000, 300), Song::new(92, 900, 0)];
    let mut band = uploaded(&songs);
    let mut receiver = Phone::new();
    let mut dice = Dice(77);
    let song = Song::new(93, 30_000, 2_000);
    let real = pieces(&song.stream());
    for round in 0..60_000 {
        let mut message = match dice.below(4) {
            0 => {
                let len = dice.below(481);
                dice.bytes(len)
            }
            1 => real[dice.below(real.len())].clone(),
            2 => {
                let request = begins(&song.stream(), &song, false);
                wire::request(round as u8, &request).as_bytes().to_vec()
            }
            _ => {
                let sum = if dice.below(2) == 0 {
                    dice.roll() as u32
                } else {
                    sum(&song.stream())
                };
                let request = match dice.below(5) {
                    0 => Request::Finish { sum },
                    1 => Request::Cancel { sum },
                    2 => Request::List {
                        from: dice.roll() as u16,
                    },
                    3 => Request::Hello {
                        version: dice.roll() as u8,
                    },
                    _ => {
                        let marks: Vec<_> = (0..dice.below(130)).map(|n| sum ^ n as u32).collect();
                        let message = wire::delete(round as u8, marks.into_iter());
                        receiver.take(&mut band, message.as_bytes());
                        continue;
                    }
                };
                wire::request(round as u8, &request).as_bytes().to_vec()
            }
        };
        if dice.below(3) == 0 && !message.is_empty() {
            let at = dice.below(message.len().min(24));
            message[at] = dice.roll() as u8;
        }
        receiver.take(&mut band, &message);
        band.said.clear();
        if round % 1_000 == 0 {
            assert_eq!(band.found()[..2], songs);
        }
    }
    receiver.abandon(&mut band);
    receiver.tidy(&mut band);
    assert_eq!(band.found()[..2], songs);
    assert_eq!((band.open, band.windows), (0, 0));
}
