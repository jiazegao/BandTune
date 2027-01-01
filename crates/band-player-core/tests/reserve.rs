//! The reserve against a storage that is often busy, compared with what the files hold.

use band_player_core::reserve::{Reserve, Storage, Taken};

/// Files that hold nothing but their own number and place, so that every wrong byte shows.
struct Disk {
    /// Size of each file, and the error it ends with (0: none).
    files: Vec<(usize, i32)>,
    /// Open files: which one, and where it stands.
    open: Vec<Option<(usize, usize)>>,
    busy: bool,
    /// Pieces it hands out are at most this long.
    short: usize,
    /// Only for `fill_at_once`: reading while busy is allowed.
    may_wait: bool,
    reads: usize,
    /// It is busy from this reading on.
    busy_after: Option<usize>,
}

fn byte(file: usize, at: usize) -> u8 {
    (file * 91 + at * 7 + at / 251) as u8
}

impl Disk {
    fn new(files: &[(usize, i32)]) -> Self {
        Self {
            files: files.to_vec(),
            open: Vec::new(),
            busy: false,
            short: 512,
            may_wait: false,
            reads: 0,
            busy_after: None,
        }
    }

    fn open(&mut self, file: usize, at: usize) -> i32 {
        assert!(!self.busy, "opened while the storage was busy");
        self.open.push(Some((file, at)));
        self.open.len() as i32 - 1
    }

    fn still_open(&self) -> usize {
        self.open.iter().flatten().count()
    }
}

impl Storage for Disk {
    fn free(&mut self) -> bool {
        !self.busy && self.busy_after.is_none_or(|reads| self.reads < reads)
    }

    fn read(&mut self, file: i32, to: &mut [u8]) -> i32 {
        assert!(
            !self.busy || self.may_wait,
            "the music waits for the storage"
        );
        assert!((1..=512).contains(&to.len()));
        self.reads += 1;
        let (which, at) = self.open[file as usize]
            .as_mut()
            .expect("read from a closed file");
        let (size, error) = self.files[*which];
        let count = to.len().min(size - *at).min(self.short);
        for (n, to) in to[..count].iter_mut().enumerate() {
            *to = byte(*which, *at + n);
        }
        *at += count;
        if count == 0 { error } else { count as i32 }
    }

    fn close(&mut self, file: i32) {
        assert!(!self.busy || self.may_wait, "closing waits for the storage");
        assert!(self.open[file as usize].take().is_some(), "closed twice");
    }
}

fn reserve(size: usize) -> Reserve<usize> {
    let mut reserve = Reserve::new();
    assert!(reserve.give(Box::leak(vec![0; size].into_boxed_slice())));
    reserve
}

/// Takes all that is there and compares it with the file, from `at` on.
fn drain(reserve: &mut Reserve<usize>, file: usize, at: &mut usize, most: usize) -> Taken {
    let mut buffer = [0; 700];
    let mut got = 0;
    while got < most {
        let ask = buffer.len().min(most - got);
        match reserve.take(&mut buffer[..ask]) {
            Taken::Bytes(count) => {
                for (n, there) in buffer[..count].iter().enumerate() {
                    assert_eq!(*there, byte(file, *at + n), "file {file} at {}", *at + n);
                }
                *at += count;
                got += count;
            }
            other => return other,
        }
    }
    Taken::Bytes(got)
}

#[test]
fn memory_has_to_be_a_power_of_two() {
    let mut reserve = Reserve::<usize>::new();
    assert!(!reserve.give(Box::leak(vec![0; 5000].into_boxed_slice())));
    assert!(!reserve.give(Box::leak(vec![0; 2048].into_boxed_slice())));
    assert_eq!(reserve.size(), 0);
    assert!(reserve.give(Box::leak(vec![0; 4096].into_boxed_slice())));
    assert_eq!(reserve.size(), 4096);
}

#[test]
fn without_memory_or_a_song_there_is_nothing() {
    let mut disk = Disk::new(&[(1000, 0)]);
    let mut empty = Reserve::<usize>::new();
    assert_eq!(empty.take(&mut [0; 10]), Taken::End);
    assert_eq!(empty.fill(&mut disk, 4096), 0);
    assert!(empty.go_on().is_none() && !empty.wants_next() && !empty.has_files());
    empty.clear();
    let mut reserve = reserve(4096);
    assert_eq!(reserve.take(&mut [0; 10]), Taken::End);
    assert_eq!((reserve.fill(&mut disk, 4096), disk.reads), (0, 0));
}

#[test]
fn a_song_comes_out_as_it_is_in_the_file() {
    for size in [1, 511, 512, 513, 4095, 4096, 4097, 100_000] {
        let mut disk = Disk::new(&[(size, 0)]);
        let mut reserve = reserve(8192);
        let file = disk.open(0, 0);
        reserve.open(&mut disk, 0, file);
        let mut at = 0;
        loop {
            reserve.fill(&mut disk, 4096);
            match drain(&mut reserve, 0, &mut at, 600) {
                Taken::End => break,
                Taken::Error(error) => panic!("error {error}"),
                _ => {}
            }
        }
        reserve.fill(&mut disk, 4096);
        assert_eq!((at, disk.still_open()), (size, 0));
        assert!(reserve.wants_next());
    }
}

#[test]
fn a_busy_storage_is_left_alone_and_the_music_goes_on() {
    let mut disk = Disk::new(&[(500_000, 0)]);
    let mut reserve = reserve(131_072);
    let file = disk.open(0, 0);
    reserve.open(&mut disk, 0, file);
    while reserve.fill(&mut disk, 4096) > 0 {}
    assert!(reserve.ready() > 131_072 - 512);
    // At 320 kbit/s a packet of music needs 580 bytes; so many fit into 2.4 seconds.
    let (mut at, packets) = (0, 2_400 * 10 / 145);
    disk.busy = true;
    for _ in 0..packets {
        assert_eq!(drain(&mut reserve, 0, &mut at, 580), Taken::Bytes(580));
        assert_eq!(reserve.fill(&mut disk, 4096), 0);
    }
    // It runs dry at last, says so, and goes on in the right place.
    while drain(&mut reserve, 0, &mut at, 580) != Taken::Later {}
    assert!(reserve.waits());
    disk.busy = false;
    assert_eq!(reserve.fill(&mut disk, 4096), 4096);
    assert!(!reserve.waits());
    assert_eq!(drain(&mut reserve, 0, &mut at, 580), Taken::Bytes(580));
}

#[test]
fn it_is_filled_in_one_go_and_then_left_alone() {
    let mut disk = Disk::new(&[(1_000_000, 0)]);
    let mut reserve = reserve(65_536);
    let file = disk.open(0, 0);
    reserve.open(&mut disk, 0, file);
    while reserve.fill(&mut disk, 4096) > 0 {}
    let (mut at, mut quiet, mut least) = (0, 0, usize::MAX);
    for _ in 0..1000 {
        drain(&mut reserve, 0, &mut at, 580);
        quiet += usize::from(reserve.fill(&mut disk, 4096) == 0);
        least = least.min(reserve.ready());
    }
    // Reading takes 4096 bytes at once and playing 580, so six turns of seven are quiet.
    assert!(quiet > 800, "{quiet} of 1000 turns without reading");
    assert!(least >= 65_536 / 4 * 3 - 1024, "{least} bytes were left");
}

#[test]
fn the_next_song_follows_without_a_look_at_the_storage() {
    let mut disk = Disk::new(&[(10_000, 0), (20_000, 0)]);
    let mut reserve = reserve(32_768);
    let first = disk.open(0, 0);
    reserve.open(&mut disk, 0, first);
    assert!(!reserve.wants_next());
    while reserve.fill(&mut disk, 4096) > 0 {}
    assert!(reserve.wants_next());
    let second = disk.open(1, 0);
    reserve.then(&mut disk, 1, second);
    assert!(!reserve.wants_next());
    while reserve.fill(&mut disk, 4096) > 0 {}
    disk.busy = true;
    let mut at = 0;
    assert_eq!(drain(&mut reserve, 0, &mut at, usize::MAX), Taken::End);
    assert_eq!(
        (at, reserve.song(), reserve.next()),
        (10_000, Some(0), Some(1))
    );
    // The end stays the end until somebody goes on.
    assert_eq!(reserve.take(&mut [0; 100]), Taken::End);
    assert_eq!(reserve.go_on(), Some(1));
    assert!(reserve.ready() > 19_000);
    at = 0;
    assert_eq!(
        drain(&mut reserve, 1, &mut at, 15_000),
        Taken::Bytes(15_000)
    );
}

#[test]
fn something_else_may_come_next_after_all() {
    let mut disk = Disk::new(&[(3_000, 0), (9_000, 0), (5_000, 0)]);
    let mut reserve = reserve(16_384);
    let first = disk.open(0, 0);
    reserve.open(&mut disk, 0, first);
    while reserve.fill(&mut disk, 4096) > 0 {}
    let second = disk.open(1, 0);
    reserve.then(&mut disk, 1, second);
    reserve.fill(&mut disk, 4096);
    // The storage is busy just now: the file is closed later.
    disk.busy = true;
    reserve.forget_next();
    assert!(reserve.wants_next() && reserve.has_unneeded() && reserve.has_files());
    let mut at = 0;
    assert_eq!(drain(&mut reserve, 0, &mut at, 1_000), Taken::Bytes(1_000));
    disk.busy = false;
    let third = disk.open(2, 0);
    reserve.then(&mut disk, 2, third);
    while reserve.fill(&mut disk, 4096) > 0 {}
    assert_eq!(drain(&mut reserve, 0, &mut at, usize::MAX), Taken::End);
    assert_eq!((at, reserve.go_on()), (3_000, Some(2)));
    at = 0;
    assert_eq!(drain(&mut reserve, 2, &mut at, usize::MAX), Taken::End);
    reserve.fill(&mut disk, 4096);
    assert_eq!((at, disk.still_open()), (5_000, 0));
}

#[test]
fn an_error_comes_after_the_music_before_it() {
    let mut disk = Disk::new(&[(3_000, -5), (9_000, 0)]);
    let mut reserve = reserve(16_384);
    let file = disk.open(0, 0);
    reserve.open(&mut disk, 0, file);
    while reserve.fill(&mut disk, 4096) > 0 {}
    assert!(!reserve.wants_next(), "after an error the rules decide");
    let mut at = 0;
    assert_eq!(
        drain(&mut reserve, 0, &mut at, usize::MAX),
        Taken::Error(-5)
    );
    reserve.fill(&mut disk, 4096);
    assert_eq!((at, disk.still_open()), (3_000, 0));
}

#[test]
fn it_tells_whether_the_next_song_can_begin() {
    let mut disk = Disk::new(&[(3_000, 0), (9_000, 0), (300, 0)]);
    for (song, short) in [(1, true), (2, false)] {
        let mut reserve = reserve(16_384);
        assert!(!reserve.next_is_short_of(2048), "there is none");
        let first = disk.open(0, 0);
        reserve.open(&mut disk, 0, first);
        while reserve.fill(&mut disk, 4096) > 0 {}
        let next = disk.open(song, 0);
        reserve.then(&mut disk, song, next);
        assert!(reserve.next_is_short_of(2048));
        reserve.fill(&mut disk, 1000);
        // A short song that is there to its end is enough.
        reserve.fill(&mut disk, 1000);
        assert_eq!(reserve.next_is_short_of(4096), short);
        reserve.fill(&mut disk, 4096);
        assert!(!reserve.next_is_short_of(4096));
    }
}

#[test]
fn the_first_bytes_are_there_at_once() {
    let mut disk = Disk::new(&[(100_000, 0), (700, 0), (0, 0), (0, -5)]);
    disk.may_wait = true;
    for (file, ready) in [(0, 2048), (1, 700), (2, 0), (3, 0)] {
        let mut reserve = reserve(16_384);
        disk.busy = false;
        let open = disk.open(file, 0);
        reserve.open(&mut disk, file, open);
        disk.busy = true;
        reserve.fill_at_once(&mut disk, 2048, 8192);
        assert_eq!(reserve.ready(), ready);
    }
}

#[test]
fn more_than_the_first_bytes_only_while_the_storage_is_free() {
    // Somebody else gets the storage after so many readings.
    for (readings, ready) in [(0, 2048), (3, 2048), (4, 2048), (7, 3584), (99, 8192)] {
        let mut disk = Disk::new(&[(100_000, 0)]);
        let mut reserve = reserve(16_384);
        let open = disk.open(0, 0);
        reserve.open(&mut disk, 0, open);
        disk.may_wait = true;
        disk.busy_after = Some(disk.reads + readings);
        reserve.fill_at_once(&mut disk, 2048, 8192);
        assert_eq!(reserve.ready(), ready, "busy after {readings} readings");
    }
}

/// xorshift; the same numbers every time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }
}

#[test]
fn random_sessions_never_mix_up_a_byte_or_forget_a_file() {
    for seed in 1..=400u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let files: Vec<_> = (0..12)
            .map(|_| (dice.roll(30_000), if dice.roll(6) == 0 { -5 } else { 0 }))
            .collect();
        let mut disk = Disk::new(&files);
        let mut reserve = reserve(4096 << dice.roll(4));
        // What should come out: the song and where it stands.
        let mut now: Option<(usize, usize)> = None;
        let mut next: Option<usize> = None;
        for _ in 0..600 {
            disk.busy = dice.roll(3) == 0;
            disk.short = 1 + dice.roll(512);
            match dice.roll(12) {
                0 if !disk.busy => {
                    let file = dice.roll(files.len());
                    let at = dice.roll(files[file].0 + 1);
                    let open = disk.open(file, at);
                    reserve.open(&mut disk, file, open);
                    (now, next) = (Some((file, at)), None);
                }
                1 if dice.roll(6) == 0 => {
                    reserve.clear();
                    (now, next) = (None, None);
                }
                2 if dice.roll(4) == 0 => {
                    reserve.forget_next();
                    next = None;
                }
                3 => {
                    assert_eq!(reserve.go_on(), next);
                    if let Some(file) = next.take() {
                        now = Some((file, 0));
                    }
                }
                4 | 5 if !disk.busy && reserve.wants_next() => {
                    let file = dice.roll(files.len());
                    let open = disk.open(file, 0);
                    reserve.then(&mut disk, file, open);
                    next = Some(file);
                }
                6 if !disk.busy => reserve.close(&mut disk),
                7 | 8 => {
                    reserve.fill(&mut disk, 1 + dice.roll(6000));
                }
                _ => {
                    let most = 1 + dice.roll(3000);
                    let Some((file, at)) = &mut now else {
                        assert_eq!(reserve.take(&mut [0; 9]), Taken::End);
                        continue;
                    };
                    let (size, error) = files[*file];
                    match drain(&mut reserve, *file, at, most) {
                        Taken::End => assert_eq!((*at, error), (size, 0)),
                        Taken::Error(there) => assert_eq!((*at, error), (size, there)),
                        Taken::Later => assert!(reserve.has_files()),
                        Taken::Bytes(_) => {}
                    }
                }
            }
            assert_eq!(reserve.song(), now.map(|(file, _)| file));
            assert_eq!(reserve.next(), next);
            assert_eq!(reserve.has_files(), disk.still_open() > 0);
            assert!(disk.still_open() <= 4, "files pile up");
        }
        reserve.clear();
        disk.busy = false;
        reserve.close(&mut disk);
        assert_eq!(disk.still_open(), 0, "seed {seed}: a file was forgotten");
        assert!(!reserve.has_files());
    }
}
