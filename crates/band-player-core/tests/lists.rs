//! Playlists that survive new packs and broken files, and the queue.

use band_player_core::library::{RECORD, is_deleted};
use band_player_core::lists::{LISTED, PLAYLISTS, Playlists, Queue, SOURCES, Source, key, on_band};
use band_player_core::player::{MAX_SONGS, Order, Player};

fn record(bytes: u32, title: &str) -> [u8; RECORD] {
    let mut record = [0; RECORD];
    record[..4].copy_from_slice(&bytes.to_le_bytes());
    record[4..8].copy_from_slice(&180_000_u32.to_le_bytes());
    record[32..32 + title.len()].copy_from_slice(title.as_bytes());
    record
}

fn saved(lists: &Playlists) -> Vec<u8> {
    let mut file = Vec::new();
    assert!(lists.save(|piece| {
        assert!(piece.len() <= 256);
        file.extend_from_slice(piece);
        true
    }));
    file
}

fn load(lists: &mut Playlists, file: &[u8]) -> bool {
    let mut rest = file;
    lists.load(|buffer| {
        let Some((piece, after)) = rest.split_at_checked(buffer.len()) else {
            return false;
        };
        buffer.copy_from_slice(piece);
        rest = after;
        true
    })
}

#[test]
fn a_song_is_known_by_what_it_is() {
    let song = record(8_000_000, "Tides");
    let mut moved = song;
    // Another number in the file names, another cover: still the same song.
    moved[8..12].copy_from_slice(&[7, 0, 1, 0]);
    moved[12..16].copy_from_slice(&[1, 2, 3, 0]);
    assert_eq!(key(&song), key(&moved));
    assert_ne!(key(&song), key(&record(8_000_001, "Tides")));
    assert_ne!(key(&song), key(&record(8_000_000, "Fader")));
    assert_ne!(key(&[0; RECORD]), 0);
    assert!(!is_deleted(&song) && is_deleted(&record(0, "Tides")));
}

#[test]
fn songs_go_in_and_out_of_each_list_alone() {
    let mut lists = Playlists::new();
    assert!(lists.add(0, 11) && lists.add(0, 22) && lists.add(0, 33) && lists.add(3, 22));
    assert!(!lists.add(0, 22), "twice");
    assert!(!lists.add(PLAYLISTS as u8, 5), "no such list");
    assert!(!lists.add(1, 0), "no song");
    assert!(lists.remove(0, 22) && !lists.remove(0, 22) && !lists.remove(9, 22));
    assert_eq!(lists.keys(0), [11, 33]);
    assert_eq!(lists.keys(3), [22]);
    assert!(lists.holds(3, 22) && !lists.holds(1, 22));
    assert!(lists.keys(200).is_empty());
    for key in 100.. {
        if !lists.add(1, key) {
            break;
        }
    }
    assert_eq!(lists.keys(1).len(), LISTED);
    assert!(lists.remove(1, 100) && lists.add(1, 7));
    assert_eq!(lists.keys(1).last(), Some(&7));
}

#[test]
fn a_song_changes_its_place() {
    let songs = [1, 2, 3, 4, 5];
    for from in 0..5 {
        for to in [0, 1, 2, 3, 4, 5, u16::MAX] {
            let mut lists = Playlists::new();
            songs.iter().for_each(|song| assert!(lists.add(2, *song)));
            let mut want = songs.to_vec();
            let song = want.remove(from);
            want.insert(want.len().min(to.into()), song);
            let changed = lists.place(2, song, to);
            assert_eq!(lists.keys(2), want, "{from} to {to}");
            assert_eq!(changed, want != songs);
            // Once more changes nothing.
            assert!(!lists.place(2, song, to));
        }
    }
    let mut lists = Playlists::new();
    assert!(!lists.place(0, 1, 0), "an empty list");
    assert!(lists.add(0, 1) && !lists.place(0, 1, 7), "the only song");
    assert!(!lists.place(0, 9, 0), "another song");
    assert!(!lists.place(9, 1, 0), "no such list");
    assert_eq!(lists.keys(0), [1]);
}

#[test]
fn the_file_brings_the_lists_back() {
    let mut lists = Playlists::new();
    for (list, songs) in [(0, 40_u64), (1, 0), (2, 32), (3, LISTED as u64)] {
        for song in 0..songs {
            assert!(lists.add(list, 1 + song * 7919 + u64::from(list) << 20));
        }
    }
    let file = saved(&lists);
    assert_eq!(file.len(), 16 + 8 * (40 + 32 + LISTED) + 4);
    let mut back = Playlists::new();
    back.add(1, 99);
    assert!(load(&mut back, &file));
    for list in 0..PLAYLISTS as u8 {
        assert_eq!(back.keys(list), lists.keys(list));
    }
    // Anything broken leaves empty lists, not wrong songs.
    for at in [0, 4, 5, 12, 16, 300, file.len() - 1] {
        let mut broken = file.clone();
        broken[at] ^= 0x40;
        assert!(!load(&mut back, &broken), "byte {at}");
        assert!((0..PLAYLISTS as u8).all(|list| back.keys(list).is_empty()));
    }
    for length in [0, 3, 15, 16, 100, file.len() - 1] {
        assert!(!load(&mut back, &file[..length]), "{length} bytes");
    }
    assert!(
        !lists.save(|piece| piece.len() != 4),
        "a failed write is told"
    );
}

#[test]
fn a_playlist_follows_its_songs() {
    let library = [5, 6, 7, 8];
    let found: Vec<_> = on_band(&[8, 99, 5], &library).collect();
    assert_eq!(found, [3, 0]);
}

#[test]
fn sources_have_numbers() {
    for number in 0..SOURCES as u8 {
        assert_eq!(Source::from_number(number).unwrap().number(), number);
    }
    assert_eq!(Source::from_number(SOURCES as u8), None);
    assert_eq!(Source::Playlist(200).number(), PLAYLISTS as u8);
}

#[test]
fn the_queue_follows_the_library() {
    let mut queue = Queue::new();
    queue.fill(Source::Local, 0..5);
    queue.follow(7, |_| None);
    assert_eq!(queue.songs(), [0, 1, 2, 3, 4, 5, 6]);
    queue.fill(Source::Playlist(1), [4, 2, 6].into_iter());
    assert_eq!((queue.song(1), queue.song(3)), (Some(2), None));
    assert_eq!((queue.find(6), queue.find(0)), (Some(2), None));
    // Song 2 was deleted, the ones behind it moved up.
    queue.follow(6, |song| (song != 2).then_some(song - u16::from(song > 2)));
    assert_eq!(queue.songs(), [3, 5]);
    assert_eq!(queue.source(), Source::Playlist(1));
    queue.fill(Source::Local, 0..u16::MAX);
    assert_eq!(queue.songs().len(), usize::from(MAX_SONGS));
}

#[test]
fn every_list_brings_its_order() {
    let mut player = Player::new();
    let _ = player.library(9, None, 1);
    player.set_order(Order::Shuffle);
    assert_eq!(player.order(), Order::Shuffle);
    player.next_order();
    assert_eq!(player.order(), Order::InOrder);
    let mut order = Order::InOrder;
    for number in 0..4 {
        assert_eq!(Order::from_number(number), Some(order));
        assert_eq!(order as u8, number);
        order = order.next();
    }
    assert_eq!((order, Order::from_number(4)), (Order::InOrder, None));
}
