//! The format of the song files, byte by byte, and the way from a time to a
//! place in the file.

use band_player_core::library::{
    HEADER, MAX_SONGS_IN_PACK, Pack, RECORD, SEEK_POINTS, read_header, read_record,
};

const DAY: u32 = 24 * 60 * 60 * 1_000;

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

    /// From `low` to `high`; short steps are as likely as long ones.
    fn between(&mut self, low: u32, high: u32) -> u32 {
        let span = u64::from(high - low) + 1;
        let step = (self.next() >> 32) >> (self.next() % 32);
        low + (step % span) as u32
    }
}

fn put(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn get(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn header(songs: u16, record: u16) -> [u8; HEADER] {
    let mut header = [0; HEADER];
    header[..4].copy_from_slice(b"BPM1");
    header[4..6].copy_from_slice(&songs.to_le_bytes());
    header[6..8].copy_from_slice(&record.to_le_bytes());
    header
}

/// Song number 1 without any texts.
fn record(bytes: u32, length_ms: u32, seek: impl Fn(u32) -> u32) -> [u8; RECORD] {
    let mut record = [0; RECORD];
    put(&mut record, 0, bytes);
    put(&mut record, 4, length_ms);
    put(&mut record, 8, 1);
    for point in 0..SEEK_POINTS {
        put(&mut record, 256 + 4 * point, seek(point as u32));
    }
    record
}

#[test]
fn every_field_is_read_from_its_place() {
    assert_eq!((HEADER, RECORD, SEEK_POINTS), (64, 512, 64));
    let mut header = [0; HEADER];
    header[..8].copy_from_slice(b"BPM1\xe7\x03\x00\x02");
    header[16..22].copy_from_slice("音乐".as_bytes());
    assert_eq!(read_header(&header), Some(Pack { songs: 999 }));

    let mut record = [0; RECORD];
    record[..16].copy_from_slice(&[
        0x40, 0x4b, 0x4c, 0x00, // 5 000 000 bytes
        0x20, 0x3c, 0x03, 0x00, // 212 000 ms
        0x2a, 0x01, // s298.bin
        0x01, 0x00, // with a cover
        0x33, 0x22, 0x11, 0x00, // red 0x11, green 0x22, blue 0x33
    ]);
    record[32..37].copy_from_slice(b"Tides");
    record[128..139].copy_from_slice(b"Mara Lindqv");
    for point in 0..SEEK_POINTS {
        put(&mut record, 256 + 4 * point, 78_000 * point as u32);
    }
    let song = read_record(&record).unwrap();
    assert_eq!((song.bytes, song.length_ms), (5_000_000, 212_000));
    assert_eq!((song.number, song.has_cover), (298, true));
    assert_eq!(song.tint, 0x11_2233);
    assert_eq!((song.title, song.artist), ("Tides", "Mara Lindqv"));
    assert_eq!(song.offset_at(0), 0);
    assert_eq!(song.offset_at(106_000), 32 * 78_000);
}

#[test]
fn only_a_known_header_is_accepted() {
    for songs in [1, 2, 256, MAX_SONGS_IN_PACK] {
        assert_eq!(read_header(&header(songs, 512)), Some(Pack { songs }));
    }
    for songs in [0, MAX_SONGS_IN_PACK + 1, u16::MAX] {
        assert_eq!(read_header(&header(songs, 512)), None);
    }
    for record in [0, 2, 511, 513, 1_024, u16::MAX] {
        assert_eq!(read_header(&header(5, record)), None);
    }
    for at in 0..HEADER {
        let mut changed = header(5, 512);
        changed[at] ^= 0x40;
        // The songs' number stays a possible one; the rest is not looked at.
        let songs = match at {
            4 => Some(5 ^ 0x40),
            5.. if at > 7 => Some(5),
            _ => None,
        };
        assert_eq!(read_header(&changed), songs.map(|songs| Pack { songs }));
    }
}

#[test]
fn a_song_has_to_be_playable() {
    let fits = |bytes, length_ms, number: u16| {
        let mut record = record(bytes, length_ms, |_| 0);
        record[8..10].copy_from_slice(&number.to_le_bytes());
        let song = read_record(&record);
        if let Some(song) = song {
            let fields = (song.bytes, song.length_ms, song.number);
            assert_eq!(fields, (bytes, length_ms, number));
            assert_eq!((song.title, song.artist), ("", ""));
            assert_eq!((song.has_cover, song.tint), (false, 0));
        }
        song.is_some()
    };
    assert!(fits(104, 100, 1));
    assert!(fits(u32::MAX, DAY, 999));
    for bytes in [0, 1, 103] {
        assert!(!fits(bytes, 1_000, 1));
    }
    for length_ms in [0, 1, 99, DAY + 1, u32::MAX] {
        assert!(!fits(10_000, length_ms, 1));
    }
    for number in [0, 1_000, u16::MAX] {
        assert!(!fits(10_000, 1_000, number));
    }
}

#[test]
fn seek_points_have_to_go_forward_inside_the_file() {
    let fits = |seek: &dyn Fn(u32) -> u32| read_record(&record(6_400, 1_000, seek)).is_some();
    assert!(fits(&|point| point * 100));
    // Standing still is fine: frames are longer than 1/64 of a short song.
    assert!(fits(&|point| point / 7 * 700));
    assert!(fits(&|_| 6_399));
    assert!(fits(&|point| if point == 63 { 6_399 } else { 0 }));
    assert!(!fits(&|_| 6_400));
    assert!(!fits(&|point| if point == 63 { 6_400 } else { 0 }));
    assert!(!fits(&|point| if point == 63 { u32::MAX } else { 0 }));
    assert!(!fits(&|point| 6_300 - point * 100));
    for back in 1..64 {
        assert!(!fits(
            &|point| 101 + point * 100 - 101 * u32::from(point == back)
        ));
        assert!(!fits(
            &|point| 100 * point + 6_400 * u32::from(point == back)
        ));
    }
}

#[test]
fn unknown_bits_do_not_matter() {
    let mut record = record(6_400, 1_000, |point| point * 100);
    for at in (16..32).chain(224..256) {
        record[at] = 0xff;
    }
    record[10..12].copy_from_slice(&[0xfe, 0xff]);
    record[12..16].copy_from_slice(&[0x56, 0x34, 0x12, 0xff]);
    let song = read_record(&record).unwrap();
    assert!(!song.has_cover);
    // Always a color, whatever stands in the fourth byte.
    assert_eq!(song.tint, 0x12_3456);
}

#[test]
fn texts_end_at_the_first_zero_or_where_they_stop_being_utf_8() {
    let long = "é".repeat(47) + "!";
    let full = "静".repeat(32);
    for (field, text) in [
        (&b""[..], ""),
        (b"\0hidden", ""),
        (b"Song\0hidden", "Song"),
        (long.as_bytes(), long.as_str()),
        // No room for a zero: the text ends with its field.
        (full.as_bytes(), full.as_str()),
        ("静候 (Live) 🎵".as_bytes(), "静候 (Live) 🎵"),
        // Cut off in the middle of a character.
        (&"静候".as_bytes()[..5], "静"),
        (&"静候".as_bytes()[..4], "静"),
        (&"a🎵".as_bytes()[..4], "a"),
        // Not UTF-8 at all, or only at the beginning.
        (b"\xff", ""),
        (b"\x80abc", ""),
        (b"ab\xffcd", "ab"),
        (b"ab\xc0\x80", "ab"),
        (b"ab\xed\xa0\x80", "ab"),
        (b"ab\xb0\xa1\xb0\xa1\0", "ab"),
    ] {
        for at in [32, 128] {
            let mut record = record(6_400, 1_000, |point| point * 100);
            // Neighbours that a text must not run into.
            record[16..32].fill(b'<');
            record[32..224].fill(0);
            record[224..256].fill(b'>');
            record[at..at + field.len()].copy_from_slice(field);
            let other = if at == 32 { 128 } else { 32 };
            record[other] = b'x';
            let song = read_record(&record).unwrap();
            let expected = if at == 32 { (text, "x") } else { ("x", text) };
            assert_eq!((song.title, song.artist), expected);
        }
    }
}

#[test]
fn positions_lie_on_straight_lines_between_the_points() {
    // 64 seconds, so that each point is a whole second.
    let seek = |point: u32| point * point * 1_000;
    let record = record(4_096_000, 64_000, seek);
    let song = read_record(&record).unwrap();
    for point in 0..64 {
        let ms = point * 1_000;
        // The last line ends with the file.
        let (from, to) = (seek(point), seek(point + 1));
        assert_eq!(song.offset_at(ms), from);
        assert_eq!(song.offset_at(ms + 1), from + (to - from) / 1_000);
        assert_eq!(song.offset_at(ms + 500), (from + to) / 2);
        assert_eq!(song.offset_at(ms + 999), to - (to - from) / 1_000);
    }
    for ms in [64_000, 64_001, 90_000, DAY, u32::MAX - 1, u32::MAX] {
        assert_eq!(song.offset_at(ms), song.offset_at(63_999));
    }
}

#[test]
fn the_largest_and_smallest_songs_do_not_overflow() {
    let last = u32::MAX - 1;
    for (length_ms, far) in [(DAY, 0), (DAY, last), (DAY, 1 << 31), (100, 0), (100, last)] {
        // One jump over nearly the whole file, at each of the points.
        for jump in 0..=64 {
            let seek = |point| if point < jump { 0 } else { far };
            let record = record(u32::MAX, length_ms, seek);
            let song = read_record(&record).unwrap();
            let mut before = 0;
            for ms in (0..=length_ms).step_by(length_ms as usize / 100) {
                let offset = song.offset_at(ms);
                assert!(offset >= before && offset < u32::MAX);
                before = offset;
            }
            assert!(song.offset_at(u32::MAX) >= before);
            assert!(song.offset_at(u32::MAX) < u32::MAX);
        }
    }
    let record = record(104, 100, |_| 103);
    assert_eq!(read_record(&record).unwrap().offset_at(u32::MAX), 103);
}

#[test]
fn a_song_whose_fields_were_overwritten_does_not_panic() {
    let record = record(6_400, 1_000, |point| point * 100);
    let mut song = read_record(&record).unwrap();
    for (bytes, length_ms) in [(0, 0), (0, 1_000), (6_400, 0), (6_400, 1), (50, 7)] {
        (song.bytes, song.length_ms) = (bytes, length_ms);
        for ms in [0, 1, 999, u32::MAX] {
            assert!(song.offset_at(ms) <= 6_400);
        }
    }
}

/// The same line, worked out the long way.
fn line(record: &[u8; RECORD], ms: u32) -> u32 {
    let (bytes, length) = (get(record, 0), u128::from(get(record, 4)));
    let time = 64 * u128::from(ms).min(length - 1);
    let point = (0..64).rev().find(|point| point * length <= time).unwrap();
    let seek = |point: usize| {
        if point < 64 {
            get(record, 256 + 4 * point)
        } else {
            bytes
        }
    };
    let (from, to) = (seek(point as usize), seek(point as usize + 1));
    from + (u128::from(to - from) * (time - point * length) / length) as u32
}

/// Any valid record.
fn random_record(random: &mut Random) -> [u8; RECORD] {
    let bytes = random.between(104, u32::MAX);
    let length_ms = random.between(100, DAY);
    let mut points: Vec<u32> = (0..64).map(|_| random.between(0, bytes - 1)).collect();
    points.sort();
    let mut record = record(bytes, length_ms, |point| points[point as usize]);
    put(
        &mut record,
        8,
        random.between(1, 999) | random.between(0, 1) << 16,
    );
    put(&mut record, 12, random.between(0, 0xff_ffff));
    let len = random.between(0, 95) as usize;
    for byte in &mut record[32..32 + len] {
        *byte = random.next() as u8;
    }
    record
}

#[test]
fn later_is_never_further_forward_in_any_song() {
    let mut random = Random(1);
    for _ in 0..20_000 {
        let record = random_record(&mut random);
        let song = read_record(&record).unwrap();
        let mut times: Vec<u32> = (0..40)
            .map(|_| random.between(0, song.length_ms))
            .chain([0, song.length_ms - 1, song.length_ms, u32::MAX])
            .collect();
        for _ in 0..10 {
            // On both sides of a point.
            let point = u64::from(random.between(0, 64)) * u64::from(song.length_ms) / 64;
            times.extend([point as u32, point as u32 + 1]);
        }
        times.sort();
        let mut before = 0;
        for ms in times {
            let offset = song.offset_at(ms);
            assert_eq!(offset, line(&record, ms));
            assert!(offset >= before && offset < song.bytes);
            before = offset;
        }
    }
}

#[test]
fn a_position_finds_its_frame_in_a_song_made_by_the_book() {
    // 320 kbit/s: 1044 bytes a frame, and one more in 48 of 49. Then a song
    // that changes its rate all the time.
    let even = |frame: u64| (frame + 1) * 144 * 320_000 / 44_100 - frame * 144 * 320_000 / 44_100;
    let uneven = |frame: u64| 104 + (frame * 7_919 % 941);
    let makers: [(&dyn Fn(u64) -> u64, u32); 2] = [(&even, 1), (&uneven, 12)];
    for (size, tolerance) in makers {
        for frames in [64_u64, 100, 1_000, 8_123] {
            let mut starts = vec![0];
            for frame in 0..frames {
                starts.push(starts[frame as usize] + size(frame));
            }
            let bytes = starts.pop().unwrap() as u32;
            // Exact times in samples; 1152 samples a frame.
            let samples = frames * 1_152;
            let length_ms = (samples * 1_000 / 44_100) as u32;
            let record = record(bytes, length_ms, |point| {
                let frame = (u64::from(point) * samples).div_ceil(64 * 1_152);
                starts[frame as usize] as u32
            });
            let song = read_record(&record).unwrap();
            for ms in (0..length_ms).step_by(7) {
                let frame = u64::from(ms) * 44_100 / 1_152_000;
                let offset = u64::from(song.offset_at(ms));
                let found = starts.partition_point(|start| *start <= offset) as u64 - 1;
                assert!(
                    found.abs_diff(frame) <= u64::from(tolerance),
                    "{ms} ms is in frame {frame}, not {found} of {frames}"
                );
            }
        }
    }
}

#[test]
fn damaged_files_are_refused_or_safe() {
    let mut random = Random(2);
    let mut accepted = 0;
    for _ in 0..100_000 {
        let mut header = header(random.between(0, 1_001) as u16, 512);
        header[random.between(0, 63) as usize] = random.next() as u8;
        if let Some(pack) = read_header(&header) {
            assert!((1..=999).contains(&pack.songs));
        }

        let mut record = random_record(&mut random);
        for _ in 0..random.between(0, 3) {
            let at = random.between(0, 511) as usize;
            // Small changes near the limits, or anything at all.
            record[at] = match random.next() % 4 {
                0 => record[at].wrapping_add(1),
                1 => record[at].wrapping_sub(1),
                2 => 0,
                _ => random.next() as u8,
            };
        }
        let (bytes, length_ms) = (get(&record, 0), get(&record, 4));
        let number = get(&record, 8) & 0xffff;
        let points: Vec<u32> = (0..64).map(|i| get(&record, 256 + 4 * i)).collect();
        let playable = bytes >= 104
            && (100..=DAY).contains(&length_ms)
            && (1..=999).contains(&number)
            && points.is_sorted()
            && points[63] < bytes;
        let song = read_record(&record);
        assert_eq!(song.is_some(), playable);
        let Some(song) = song else { continue };
        accepted += 1;
        for ms in [
            0,
            random.next() as u32,
            random.between(0, length_ms),
            u32::MAX,
        ] {
            assert_eq!(song.offset_at(ms), line(&record, ms));
        }
        let field = record[32..128].split(|byte| *byte == 0).next().unwrap();
        let valid = (0..=field.len())
            .rev()
            .find(|end| std::str::from_utf8(&field[..*end]).is_ok());
        assert_eq!(song.title.as_bytes(), &field[..valid.unwrap()]);
    }
    assert!((20_000..95_000).contains(&accepted), "{accepted}");
}

#[test]
fn random_bytes_never_panic() {
    let mut random = Random(3);
    for _ in 0..100_000 {
        let mut record = [0; RECORD];
        for eight in record.chunks_exact_mut(8) {
            eight.copy_from_slice(&random.next().to_le_bytes());
        }
        // Two of three get past the first checks.
        if random.next() % 3 > 0 {
            put(&mut record, 0, u32::MAX - (random.next() as u32 >> 8));
            put(&mut record, 4, random.between(100, DAY));
            put(&mut record, 8, random.between(1, 999));
        }
        if let Some(song) = read_record(&record) {
            song.offset_at(random.next() as u32);
        }
        read_header(record.first_chunk().unwrap());
    }
}
