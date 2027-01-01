use band_upload::wire::*;

#[test]
fn requests_come_back_the_same() {
    let bytes = [7; PIECE];
    let requests = [
        Request::Hello { version: 3 },
        Request::List { from: 0x1234 },
        Request::Begin {
            sum: 0x8765_4321,
            plan: Plan {
                cover: 67_612,
                music: 8_000_000,
            },
            song: 7,
            again: true,
        },
        Request::Begin {
            sum: 1,
            plan: Plan { cover: 0, music: 1 },
            song: u32::MAX,
            again: false,
        },
        Request::Data {
            piece: 17_000,
            bytes: &bytes,
        },
        Request::Data {
            piece: 0,
            bytes: &bytes[..1],
        },
        Request::Finish { sum: u32::MAX },
        Request::Cancel { sum: 0 },
        Request::Settings,
        Request::Headphones,
        Request::Playlist { list: 3, from: 300 },
        Request::Change(Change::Volume(0)),
        Request::Change(Change::Volume(LOUDEST)),
        Request::Change(Change::Quality(39)),
        Request::Change(Change::Joint(true)),
        Request::Change(Change::Joint(false)),
        Request::Change(Change::Reserve(1_000)),
        Request::Change(Change::Order { list: 4, order: 3 }),
        Request::Change(Change::Sleep(90)),
        Request::Edit {
            list: 2,
            edit: Edit::Move {
                key: 0xFEDC_BA98_7654_3210,
                to: 255,
            },
        },
        Request::Wish(Wish::Search),
        Request::Wish(Wish::StopSearch),
        Request::Wish(Wish::Connect([1, 2, 3, 4, 5, 6])),
        Request::Wish(Wish::Disconnect),
        Request::Wish(Wish::PairAgain),
        Request::Wish(Wish::Forget([9; 6])),
    ];
    for (number, want) in (200u8..).zip(&requests) {
        let message = request(number, want);
        assert!(message.as_bytes().len() <= MESSAGE);
        assert_eq!(read_request(message.as_bytes()), Some((number, *want)));
    }
    assert_eq!(request(1, &requests[4]).as_bytes().len(), MESSAGE);
}

#[test]
fn marks_come_back_the_same() {
    let marks: Vec<u32> = (0..200).map(|n| 0xFEDC_BA98 ^ n).collect();
    for count in [0, 1, 2, MOST_MARKS] {
        let message = delete(77, marks[..count].iter().copied());
        assert!(message.as_bytes().len() <= MESSAGE);
        let Some((77, Request::Delete { marks: read })) = read_request(message.as_bytes()) else {
            panic!("{count}")
        };
        assert_eq!(read.iter().collect::<Vec<_>>(), marks[..count]);
        // Written once more it is still the same.
        let again = request(77, &Request::Delete { marks: read });
        assert_eq!(again.as_bytes(), message.as_bytes());
        for short in 4..message.as_bytes().len() {
            assert_eq!(read_request(&message.as_bytes()[..short]), None);
        }
    }
    let full = delete(1, marks.iter().copied());
    let Some((1, Request::Delete { marks: read })) = read_request(full.as_bytes()) else {
        panic!()
    };
    assert_eq!(read.iter().collect::<Vec<_>>(), marks[..MOST_MARKS]);
}

#[test]
fn keys_come_back_the_same() {
    let keys: Vec<u64> = (0..100).map(|n| 0xFEDC_BA98_7654_3210 ^ n).collect();
    for count in [0, 1, MOST_KEYS] {
        for add in [false, true] {
            let message = edit_list(5, 3, add, keys[..count].iter().copied());
            assert!(message.as_bytes().len() <= MESSAGE);
            let Some((5, Request::Edit { list: 3, edit })) = read_request(message.as_bytes())
            else {
                panic!("{count}")
            };
            let read = match edit {
                Edit::Add(keys) if add => keys,
                Edit::Remove(keys) if !add => keys,
                other => panic!("{other:?}"),
            };
            assert_eq!(read.iter().collect::<Vec<_>>(), keys[..count]);
            let again = request(5, &Request::Edit { list: 3, edit });
            assert_eq!(again.as_bytes(), message.as_bytes());
        }
    }
    let full = edit_list(1, 0, true, keys.iter().copied());
    assert_eq!(full.as_bytes().len(), 6 + 8 * MOST_KEYS);
}

/// The phone works the key out from what List says, and the player from the song's record.
#[test]
fn phone_and_player_agree_on_the_key_of_a_song() {
    let long = "歌".repeat(40); // 120 bytes
    for (title, artist) in [
        ("Song", "Somebody"),
        ("", ""),
        ("第七站的雨", "旧城电台"),
        (long.as_str(), long.as_str()),
    ] {
        let mut record = [0; RECORD];
        record[..4].copy_from_slice(&8_634_211u32.to_le_bytes());
        record[4..8].copy_from_slice(&291_000u32.to_le_bytes());
        // The player keeps 95 bytes at most, and no half characters.
        let cut = |text: &str| text[..text.floor_char_boundary(95)].to_owned();
        for (at, text) in [(32, cut(title)), (128, cut(artist))] {
            record[at..at + text.len()].copy_from_slice(text.as_bytes());
        }
        record[256..].fill(7); // the rest does not count
        let (title, artist) = (cut(title), cut(artist));
        let entry = Entry {
            mark: 1,
            length_ms: 291_000,
            bytes: 8_634_211,
            own: true,
            title: &title,
            artist: &artist,
        };
        assert_eq!(
            key(&entry),
            band_player_core::lists::key(&record),
            "{title}"
        );
    }
}

#[test]
fn what_no_player_has_is_not_understood() {
    for (what, list, value) in [
        (0, 0, 0),
        (1, 0, 128),
        (1, 0, 256),
        (2, 0, 40),
        (4, 0, 100),
        (4, 0, 66_536),
        (5, 5, 0),
        (5, 0, 4),
        (6, 0, 20),
        (7, 0, 0),
    ] {
        let mut message = vec![0x20, 1, what, list];
        message.extend(u32::to_le_bytes(value));
        assert_eq!(read_request(&message), None, "{what} {list} {value}");
    }
    // There are four playlists, three ways to change them, and six wishes.
    for message in [
        [0x05, 1, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [0x21, 1, 4, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [0x21, 1, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [0x22, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        [0x22, 1, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ] {
        assert_eq!(read_request(&message), None, "{message:?}");
    }
}

#[test]
fn settings_and_headphones_come_back_the_same() {
    let link = Link {
        connection: Connection::Failed,
        searching: true,
        trouble: Trouble::Code(-1303),
    };
    let full = Settings {
        volume: Some(LOUDEST),
        quality: 39,
        joint: true,
        reserve: 1_000,
        sleep: 90,
        orders: [3, 2, 1, 0, 3],
        agreed: Some((31, false)),
        queue: 4,
        plays: true,
        song: u64::MAX,
        edition: 255,
        link,
    };
    let ask = request(7, &Request::Settings);
    let change = request(7, &Request::Change(Change::Joint(true)));
    for ask in [ask, change] {
        for now in [full, Settings::default()] {
            let message = settings(ask.as_bytes(), 3, &now);
            let want = News::Answer {
                number: 7,
                pace: 3,
                answer: Answer::Settings(now),
            };
            assert_eq!(read_news(message.as_bytes()), Some(want));
            for short in 0..message.as_bytes().len() {
                assert_eq!(read_news(&message.as_bytes()[..short]), None);
            }
        }
    }
    for trouble in [
        Trouble::None,
        Trouble::NoAnswer,
        Trouble::Unfit,
        Trouble::Busy,
        Trouble::OtherPlayer,
        Trouble::Song,
        Trouble::NoHeadphones,
        Trouble::Leaving,
        Trouble::Code(-1),
        Trouble::Code(i32::MIN),
    ] {
        assert_eq!(Trouble::from_value(trouble.value()), trouble);
    }

    let headset = |last_byte, name| Headset {
        address: [1, 2, 3, 4, 5, last_byte],
        paired: last_byte % 2 == 0,
        last: last_byte == 0,
        active: last_byte == 1,
        signal: -40 - last_byte.cast_signed(),
        name,
    };
    // As many as the band can have: five that it is paired with, and six that were found.
    let names = ["AirPods Pro", "", "一副名字很长的耳机就是很长"];
    let all: Vec<_> = (0..11)
        .map(|n| headset(n, names[usize::from(n) % 3]))
        .collect();
    let ask = request(8, &Request::Wish(Wish::Search));
    for count in [0, 1, all.len()] {
        let mut message = HeadsetsMessage::new(ask.as_bytes(), 15);
        assert!(all[..count].iter().all(|one| message.add(one)));
        let message = message.finish(&link);
        let Some(News::Answer {
            number: 8,
            pace: 15,
            answer: Answer::Headphones(headsets),
        }) = read_news(message.as_bytes())
        else {
            panic!("{count}")
        };
        assert_eq!(headsets.link, link);
        let read: Vec<_> = headsets.iter().collect();
        assert_eq!(read.len(), count);
        for (read, want) in read.iter().zip(&all) {
            // Nobody has more than 30 bytes for a name.
            assert!(want.name.starts_with(read.name) && read.name.len() > 27 || read == want);
        }
        for short in 0..message.as_bytes().len() {
            assert_eq!(read_news(&message.as_bytes()[..short]), None);
        }
    }
    // Too many: the last ones are left out, and the message stays whole.
    let long = "x".repeat(30);
    let mut message = HeadsetsMessage::new(ask.as_bytes(), 15);
    let fitted = (0..20).filter(|n| message.add(&headset(*n, &long))).count();
    assert_eq!(fitted, 12);
    assert!(read_news(message.finish(&link).as_bytes()).is_some());
}

#[test]
fn playlists_come_back_in_parts() {
    let keys: Vec<u64> = (1..=150).map(|n| n * 0x0101_0101_0101).collect();
    let ask = request(3, &Request::Playlist { list: 2, from: 0 });
    let mut read = Vec::new();
    while read.len() < keys.len() {
        let message = playlist(ask.as_bytes(), 9, 2, &keys, read.len() as u16);
        assert!(message.as_bytes().len() <= MESSAGE);
        let Some(News::Answer {
            number: 3,
            pace: 9,
            answer: Answer::Playlist(part),
        }) = read_news(message.as_bytes())
        else {
            panic!("{}", read.len())
        };
        assert_eq!((part.list, part.songs), (2, 150));
        assert_eq!(usize::from(part.first), read.len());
        read.extend(part.keys.iter());
    }
    assert_eq!(read, keys);
    // Behind the end there is nothing, and that is no mistake.
    for (keys, first) in [(&keys[..], 150), (&keys[..], 500), (&[], 0)] {
        let message = playlist(ask.as_bytes(), 9, 2, keys, first);
        let Some(News::Answer {
            answer: Answer::Playlist(part),
            ..
        }) = read_news(message.as_bytes())
        else {
            panic!()
        };
        assert_eq!(part.keys.iter().len(), 0);
    }
}

#[test]
fn a_refusal_says_why() {
    let message = edit_list(6, 1, true, [1].into_iter());
    for ask in [
        request(6, &Request::Settings),
        request(6, &Request::Headphones),
        request(6, &Request::Playlist { list: 0, from: 0 }),
        request(6, &Request::Change(Change::Volume(5))),
        message,
        request(6, &Request::Wish(Wish::Search)),
    ] {
        for outcome in [
            Outcome::from(Trouble::OtherPlayer),
            Outcome::new(Status::Full, 256),
            Outcome::new(Status::NotUnderstood, 0),
        ] {
            let said = answer(ask.as_bytes(), 15, outcome, 0);
            let want = News::Answer {
                number: 6,
                pace: 15,
                answer: Answer::Refused(outcome),
            };
            assert_eq!(read_news(said.as_bytes()), Some(want));
        }
    }
}

#[test]
fn news_come_back_the_same() {
    let hello = Greeting {
        version: 1,
        extras: 1,
        songs: 999,
        free: 300_000,
        player: "1.0.0",
    };
    let done = Outcome::new(Status::Done, 5);
    let ask = request(9, &Request::Finish { sum: 1 });
    for (message, want) in [
        (
            greeting(9, 15, &hello),
            News::Answer {
                number: 9,
                pace: 15,
                answer: Answer::Hello(hello),
            },
        ),
        (pace(8, 4), News::Pace { tag: 8, pace: 4 }),
        (
            trouble(8, 4, Outcome::new(Status::Incomplete, 70_000)),
            News::Trouble {
                tag: 8,
                pace: 4,
                outcome: Outcome::new(Status::Incomplete, 70_000),
            },
        ),
        (
            answer(ask.as_bytes(), 3, done, 77),
            News::Answer {
                number: 9,
                pace: 3,
                answer: Answer::Transfer {
                    outcome: done,
                    free: 77,
                },
            },
        ),
    ] {
        assert_eq!(read_news(message.as_bytes()), Some(want));
    }
    let ask = delete(9, [1, 2, 3].into_iter());
    for outcome in [
        Outcome::new(Status::Done, 2),
        Outcome::new(Status::NotUnderstood, 0),
    ] {
        assert_eq!(
            read_news(answer(ask.as_bytes(), 3, outcome, 77).as_bytes()),
            Some(News::Answer {
                number: 9,
                pace: 3,
                answer: Answer::Delete { outcome, free: 77 },
            })
        );
    }
    // A Hello or List that failed is answered like a transfer.
    let failed = Outcome::new(Status::Storage, 5);
    for ask in [Request::Hello { version: 1 }, Request::List { from: 0 }] {
        let message = answer(request(4, &ask).as_bytes(), 3, failed, 0);
        assert_eq!(
            read_news(message.as_bytes()),
            Some(News::Answer {
                number: 4,
                pace: 3,
                answer: Answer::Transfer {
                    outcome: failed,
                    free: 0
                }
            })
        );
    }
}

#[test]
fn broken_news_are_recognized() {
    for bad in [
        &[][..],
        &[0x81],
        &[0x99, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        &[0xC1, 0, 200, 0, 0, 0, 0, 0],
    ] {
        assert_eq!(read_news(bad), None);
    }
}

#[test]
fn broken_lists_are_recognized() {
    let mut list = EntriesMessage::new(1, 15, 0);
    let entry = Entry {
        mark: 0x1234_5678,
        length_ms: 1,
        bytes: 2,
        own: true,
        title: "Tïtle",
        artist: "",
    };
    assert!(list.add(&entry) && list.add(&entry));
    let message = list.finish(700);
    let good = message.as_bytes();
    let Some(News::Answer {
        answer: Answer::List(entries),
        ..
    }) = read_news(good)
    else {
        panic!()
    };
    assert_eq!((entries.songs, entries.first, entries.count), (700, 0, 2));
    assert_eq!(entries.iter().collect::<Vec<_>>(), [entry, entry]);
    for len in 0..good.len() {
        assert_eq!(read_news(&good[..len]), None, "{len} bytes");
    }
}

#[test]
fn a_long_list_message_stays_whole() {
    let long = "字".repeat(80);
    let mut list = EntriesMessage::new(1, 15, 0);
    let entry = Entry {
        mark: 9,
        length_ms: 1,
        bytes: 2,
        own: false,
        title: &long,
        artist: &long,
    };
    let count = (0..9).take_while(|_| list.add(&entry)).count();
    assert_eq!(count, 2);
    let message = list.finish(9);
    let Some(News::Answer {
        answer: Answer::List(entries),
        ..
    }) = read_news(message.as_bytes())
    else {
        panic!()
    };
    assert!(entries.iter().all(|entry| entry.title == "字".repeat(32)));
}

#[test]
fn the_plan_covers_every_byte_once() {
    for (cover, music) in [
        (0, 1),
        (0, 471),
        (1, 4096),
        (4096, 472 * 7),
        (67_612, 8_481_122),
    ] {
        let plan = Plan { cover, music };
        assert_eq!(plan.music_at() % BLOCK as u32, 0);
        assert!(plan.music_at() >= Plan::COVER_AT + cover);
        let mut at = 0;
        for piece in 0..plan.pieces() {
            assert_eq!(plan.piece(piece).0, at);
            at += plan.piece(piece).1 as u32;
        }
        assert_eq!(at, plan.total());
        assert_eq!(plan.piece(plan.pieces()), (plan.total(), 0));
        assert_eq!(plan.piece(u32::MAX).1, 0);
    }
    let huge = Plan {
        cover: LARGEST_COVER,
        music: LARGEST_MUSIC,
    };
    assert!(huge.sensible() && huge.piece(huge.pieces() - 1).1 != 0);
    assert!(
        !Plan {
            cover: 0,
            music: LARGEST_MUSIC + 1
        }
        .sensible()
    );
    assert!(
        !Plan {
            cover: u32::MAX,
            music: 1
        }
        .sensible()
    );
}

#[test]
fn the_checksum_is_the_usual_one() {
    let mut sum = Checksum::START;
    sum.add(b"1234");
    sum.add(b"56789");
    assert_eq!(sum.value(), 0xCBF4_3926);
}
