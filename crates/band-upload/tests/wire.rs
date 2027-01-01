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
    ];
    for (number, want) in (240u8..).zip(&requests) {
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
fn news_come_back_the_same() {
    let hello = Greeting {
        version: 1,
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
