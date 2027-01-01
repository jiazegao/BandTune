//! The whole plugin without AstroBox: files are picked, the band answers, the page says
//! what happens. The receiver is the real one.
#[path = "../../../crates/band-upload/tests/common/mod.rs"]
mod common;
mod preview;

use std::collections::VecDeque;

use band_upload::receiver::{Band, Receiver};
use band_upload::wire;
use common::*;
use phone::app::{App, Deleting, Device, Do, Player, State, Token};
use phone::page::{Kind, View, checked, click, page};
use phone::sender::{Missing, Problem};
use phone::song;

const ADDRESS: &str = "AA:BB";

struct Phone {
    app: App,
    band: FakeBand,
    receiver: Receiver<Handle>,
    now: u64,
    /// What is under way: when it is over, and what became of it.
    under_way: VecDeque<(u64, Token, Vec<u8>)>,
    /// Nothing gets through, for this reason.
    trouble: Option<&'static str>,
    asked_to_listen: usize,
    removed: Vec<String>,
    files: Vec<(String, Vec<u8>)>,
    messages: usize,
    /// So many messages about deleting get lost, or their answers do.
    lose: usize,
    lose_answers: usize,
    /// The answer to the next message about deleting comes so much later.
    late: Option<u64>,
    on_the_way: Vec<(u64, Vec<u8>)>,
}

impl Phone {
    fn new() -> Self {
        let mut phone = Self {
            app: App::new(),
            band: FakeBand::default(),
            receiver: Receiver::new(),
            now: 1_000,
            under_way: VecDeque::new(),
            trouble: None,
            asked_to_listen: 0,
            removed: Vec::new(),
            files: Vec::new(),
            messages: 0,
            lose: 0,
            lose_answers: 0,
            late: None,
            on_the_way: Vec::new(),
        };
        phone.connect(true);
        phone
    }

    fn connect(&mut self, there: bool) {
        let band = Device {
            name: "Band 10".into(),
            address: ADDRESS.into(),
        };
        self.app
            .set_devices(if there { vec![band] } else { vec![] }, self.now);
    }

    fn pick(&mut self, name: &str, file: Vec<u8>) -> u32 {
        let id = self.app.new_id();
        let path = format!("songs/{id}.mp3");
        let len = file.len() as u64;
        self.files.push((path.clone(), file));
        self.app.add(id, path, name.into(), len);
        id
    }

    /// Everything that happens in the next milliseconds.
    fn pass(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            while let Some(action) = self.app.next(self.now) {
                match action {
                    Do::Listen { address } => {
                        assert_eq!(address, ADDRESS);
                        self.asked_to_listen += 1;
                        let result = self.trouble.map_or(Ok(()), |text| Err(text.into()));
                        self.app.listening(result, self.now);
                    }
                    Do::Send {
                        address,
                        bytes,
                        token,
                    } => {
                        assert_eq!(address, ADDRESS);
                        self.messages += 1;
                        self.under_way.push_back((self.now + 60, token, bytes));
                    }
                    Do::Prepare { id, file, name } => {
                        let bytes = &self.files.iter().find(|(path, _)| *path == file).unwrap().1;
                        self.app.prepared(id, song::prepare(&name, bytes, |_| None));
                    }
                    Do::Remove { file } => {
                        assert!(self.files.iter().any(|(path, _)| *path == file));
                        self.files.retain(|(path, _)| *path != file);
                        self.removed.push(file);
                    }
                }
            }
            self.now += 10;
            while self
                .under_way
                .front()
                .is_some_and(|(at, ..)| *at <= self.now)
            {
                let (_, token, bytes) = self.under_way.pop_front().unwrap();
                if let Some(text) = self.trouble {
                    self.app.sent(token, Err(text.into()), self.now);
                    continue;
                }
                let deletes = bytes[0] == 0x14;
                if deletes && self.lose > 0 {
                    self.lose -= 1;
                    let text = "Canopus request timed out";
                    self.app.sent(token, Err(text.into()), self.now);
                    continue;
                }
                self.receiver.take(&mut self.band, &bytes);
                if deletes && self.lose_answers > 0 {
                    self.lose_answers -= 1;
                    self.band.said.clear();
                }
                if let Some(late) = self.late.filter(|_| deletes) {
                    self.late = None;
                    let said = std::mem::take(&mut self.band.said);
                    let said = said.into_iter().map(|news| (self.now + late, news));
                    self.on_the_way.extend(said);
                }
                for news in std::mem::take(&mut self.band.said) {
                    self.app.heard(ADDRESS, &news, self.now);
                }
                self.app.sent(token, Ok(()), self.now);
            }
            let due = |(at, _): &mut (u64, Vec<u8>)| *at <= self.now;
            for (_, news) in self.on_the_way.extract_if(.., due).collect::<Vec<_>>() {
                self.app.heard(ADDRESS, &news, self.now);
            }
        }
    }

    fn states(&self) -> Vec<&State> {
        self.app.items().iter().map(|item| &item.state).collect()
    }

    fn page(&self) -> View {
        page(&self.app)
    }

    fn says(&self, words: &str) -> bool {
        self.page().texts().iter().any(|text| text.contains(words))
    }

    /// Clicks, as the plugin's thin layer does.
    fn click(&mut self, what: &str) {
        assert!(self.can(what), "{what} in {:?}", self.page().buttons());
        match what {
            click::TICK_ALL => self.app.tick_all(true),
            click::TICK_NONE => self.app.tick_all(false),
            click::DELETE => self.app.ask_whether_sure(true),
            click::KEEP => self.app.ask_whether_sure(false),
            click::DELETE_NOW => self.app.delete(self.now),
            _ => self.app.tick(click::mark(what).unwrap(), None),
        }
    }

    /// The name of the tick beside this song.
    fn tick_of(&self, title: &str) -> String {
        let song = self.app.songs().iter().find(|song| song.title == title);
        format!("{}{:08x}", click::TICK, song.unwrap().mark)
    }

    fn titles(&self) -> Vec<String> {
        let mut songs: Vec<_> = self.band.found().into_iter().map(|s| s.title).collect();
        songs.extend(self.band.packs.iter().map(|song| song.title.clone()));
        songs
    }

    fn can(&self, what: &str) -> bool {
        self.page()
            .buttons()
            .iter()
            .any(|(click, _)| click.starts_with(what))
    }
}

/// Plain frames with 128 kbit/s and a tag, all different.
fn mp3(title: &str, artist: &str, seconds: usize) -> Vec<u8> {
    let mut frames = Vec::new();
    for id in [("TIT2", title), ("TPE1", artist)] {
        frames.extend(id.0.as_bytes());
        frames.extend((id.1.len() as u32 + 1).to_be_bytes());
        frames.extend([0, 0, 3]);
        frames.extend(id.1.as_bytes());
    }
    let size = frames.len() as u32;
    let mut file = vec![b'I', b'D', b'3', 4, 0, 0];
    file.extend([21, 14, 7, 0].map(|shift| (size >> shift & 127) as u8));
    file.extend(frames);
    let mut dice = Dice(title.len() as u64 * 977 + 1);
    for _ in 0..seconds * 44_100 / 1152 {
        file.extend([0xFF, 0xFB, 0x90, 0x44]);
        file.extend((0..413).map(|_| dice.roll() as u8 & 0x7F));
    }
    file
}

#[test]
fn songs_are_sent_one_after_the_other() {
    let mut phone = Phone::new();
    phone.pass(1_000);
    assert_eq!(
        phone.app.player(),
        &Player::Here {
            version: "1.0.0".into()
        }
    );
    assert!(
        phone.says("BandTune 1.0.0 · 0 songs · room for 104 MB more"),
        "{:?}",
        phone.page().texts()
    );
    assert!(phone.says("AstroBox lets you choose one file"));
    phone.pick("a.mp3", mp3("First", "Someone", 60));
    phone.pick("b.mp3", mp3("Second", "", 8));
    phone.pick("no.mp3", b"This is a text, not a song".to_vec());
    phone.pick("Artist%20-%20Third.mp3", mp3("", "", 5));
    phone.pass(500);
    assert_eq!(phone.states()[0], &State::Sending);
    assert!(phone.says("First") && phone.says("Someone · 1.0 MB"));
    assert_eq!(
        phone
            .page()
            .buttons()
            .iter()
            .filter(|(c, _)| c.starts_with(click::REMOVE))
            .count(),
        3
    );
    phone.pass(2_500);
    assert!(phone.says("KB/s"), "{:?}", phone.page().texts());
    phone.pass(30_000);
    let unusable = State::Unusable(song::Unusable::NotMp3);
    assert_eq!(
        phone.states(),
        [&State::Done, &State::Done, &unusable, &State::Done]
    );
    let names: Vec<_> = phone
        .band
        .found()
        .iter()
        .map(|s| (s.title.clone(), s.artist.clone()))
        .collect();
    let want = [("First", "Someone"), ("Second", ""), ("Third", "Artist")];
    assert_eq!(
        names,
        want.map(|(title, artist)| (title.to_owned(), artist.to_owned()))
    );
    // The page shows them, and the copies of the files are gone.
    assert_eq!(phone.app.songs().len(), 3);
    assert!(phone.says("BandTune 1.0.0 · 3 songs") && phone.says("This is not an MP3 file."));
    assert!(phone.files.is_empty());
    assert_eq!(phone.removed.len(), 4);
    assert!(!phone.app.busy());
    phone.app.clear();
    assert!(phone.states().is_empty());
    // Nothing goes on in the background any more.
    let messages = phone.messages;
    phone.pass(60_000);
    assert_eq!(phone.messages, messages);
}

#[test]
fn a_song_that_is_there_is_not_sent_again() {
    let mut phone = Phone::new();
    phone.pick("a.mp3", mp3("Same", "Someone", 5));
    phone.pick("a.mp3", mp3("Same", "Someone", 5));
    phone.pick("a.mp3", mp3("Same", "Someone", 6));
    phone.pass(20_000);
    assert_eq!(
        phone.states(),
        [&State::Done, &State::AlreadyThere, &State::Done]
    );
    assert_eq!(phone.band.found().len(), 2);
    assert!(phone.says("Already there"));
}

/// AstroBox may ask the person each time. After a no the plugin waits for a click.
#[test]
fn nobody_is_asked_twice_after_a_no() {
    let mut phone = Phone::new();
    phone.trouble = Some("permission denied");
    phone.pass(100_000);
    assert_eq!((phone.asked_to_listen, phone.messages), (1, 0));
    assert!(phone.says("allow it") && phone.can(click::LOOK));
    phone.app.look(phone.now);
    phone.pass(100_000);
    assert_eq!((phone.asked_to_listen, phone.messages), (2, 0));

    // Then a yes, and a no in the middle of a song.
    phone.trouble = None;
    phone.app.look(phone.now);
    phone.pick("a.mp3", mp3("Song", "", 60));
    phone.pick("b.mp3", mp3("Another", "", 60));
    phone.pass(4_000);
    assert!(phone.app.progress().is_some());
    phone.trouble = Some("permission denied");
    phone.pass(1_000);
    let messages = phone.messages;
    phone.pass(100_000);
    assert_eq!(phone.messages, messages);
    let refused = State::Failed(Problem::Lost(Missing::Permission));
    assert_eq!(phone.states()[0], &refused);
    assert!(phone.says("not allowed") && phone.can(click::LOOK));
    // A click and a yes: the other song goes on.
    phone.trouble = None;
    phone.app.look(phone.now);
    phone.pass(30_000);
    assert_eq!(phone.states(), [&refused, &State::Done]);
}

#[test]
fn a_player_that_is_switched_off_is_told_apart_from_none() {
    for (trouble, missing, english, chinese) in [
        (
            "Canopus module 'bandtune' is not listening for messages",
            Missing::Receiver,
            "Tap Enable",
            "点按“启用”",
        ),
        (
            "Canopus module 'bandtune' is not installed",
            Missing::Player,
            "Install it in AstroBox",
            "请先在 AstroBox 中安装",
        ),
        (
            "Canopus request timed out",
            Missing::Connection,
            "Install Canopus",
            "“安装 Canopus”",
        ),
    ] {
        let mut phone = Phone::new();
        phone.trouble = Some(trouble);
        phone.pass(2_000);
        assert_eq!(phone.app.player(), &Player::Missing(missing));
        assert!(phone.says(english) && phone.can(click::LOOK), "{trouble}");
        phone.app.chinese = true;
        assert!(phone.says(chinese), "{trouble}");
    }
}

#[test]
fn the_page_waits_for_the_player() {
    let mut phone = Phone::new();
    phone.trouble = Some("Canopus module 'bandtune' is not installed");
    phone.pick("a.mp3", mp3("Song", "", 5));
    phone.pass(10_000);
    assert_eq!(phone.app.player(), &Player::Missing(Missing::Player));
    assert!(phone.says("Install it") && phone.can(click::LOOK));
    assert!(
        (2..=4).contains(&phone.asked_to_listen),
        "{}",
        phone.asked_to_listen
    );
    // It is loaded now: everything goes on by itself.
    phone.trouble = None;
    phone.pass(20_000);
    assert_eq!(phone.states(), [&State::Done]);

    // After three minutes without a click the plugin leaves the band alone.
    let mut phone = Phone::new();
    phone.trouble = Some("Canopus request timed out");
    phone.pass(400_000);
    let asked = phone.asked_to_listen;
    assert!((40..50).contains(&asked), "{asked}");
    phone.pass(100_000);
    assert_eq!(phone.asked_to_listen, asked);
    phone.trouble = None;
    phone.app.look(phone.now);
    phone.pass(1_000);
    assert_eq!(
        phone.app.player(),
        &Player::Here {
            version: "1.0.0".into()
        }
    );
}

#[test]
fn a_lost_connection_is_explained_and_the_song_goes_on() {
    let mut phone = Phone::new();
    phone.pick("a.mp3", mp3("Song", "", 60));
    phone.pass(3_000);
    let before = phone.app.progress().unwrap().1;
    assert!(before.have > 0);
    let usual = before.speed.unwrap();
    phone.trouble = Some("device_not_connected: gone");
    phone.connect(false);
    phone.pass(5_000);
    phone.connect(true);
    phone.pass(5_000);
    assert!(
        phone.says("The connection is gone"),
        "{:?}",
        phone.page().texts()
    );
    assert!(!phone.says("KB/s") && phone.says("Not ready"));
    phone.trouble = None;
    phone.pass(4_000);
    let after = phone.app.progress().unwrap().1;
    assert!(after.have > before.have);
    assert!(!phone.says("The connection is gone") && phone.says("Ready"));
    // The break does not count into the speed.
    let speed = after.speed.unwrap();
    assert!(speed > usual / 2.0, "{speed} instead of {usual}");
    phone.pass(30_000);
    assert_eq!(phone.states(), [&State::Done]);
    assert_eq!(phone.band.found().len(), 1);
}

#[test]
fn stop_stops_everything() {
    let mut phone = Phone::new();
    phone.pick("a.mp3", mp3("One", "", 60));
    phone.pick("b.mp3", mp3("Two", "", 60));
    phone.pick("c.mp3", mp3("Three", "", 60));
    phone.pass(2_000);
    assert!(phone.can(click::STOP));
    phone.app.stop();
    phone.pass(5_000);
    let stopped = State::Failed(Problem::Stopped);
    assert_eq!(phone.states(), [&stopped, &stopped, &stopped]);
    assert!(phone.band.files.is_empty() && phone.files.is_empty());
    assert!(!phone.can(click::STOP) && phone.can(click::CLEAR) && !phone.app.busy());

    // Removing the running one lets the next one go on.
    phone.app.clear();
    let first = phone.pick("a.mp3", mp3("One", "", 60));
    phone.pick("b.mp3", mp3("Two", "", 5));
    phone.pass(1_000);
    phone.app.remove(first);
    phone.pass(10_000);
    assert_eq!(phone.states(), [&stopped, &State::Done]);
    assert_eq!(phone.band.found()[0].title, "Two");
}

#[test]
fn a_full_band_is_explained() {
    let mut phone = Phone::new();
    phone.band.free = 300_000;
    phone.pick("a.mp3", mp3("Big", "", 60));
    phone.pick("b.mp3", mp3("Small", "", 5));
    phone.pass(10_000);
    assert!(matches!(
        phone.states()[0],
        State::Failed(Problem::Refused(_))
    ));
    assert_eq!(phone.states()[1], &State::Done);
    assert!(phone.says("There is not enough room on the band. Delete some songs first"));
    assert!(phone.says("Add it again to try once more."));
}

#[test]
fn a_band_in_use_slows_the_song_down() {
    let mut phone = Phone::new();
    phone.band.pace = 2;
    phone.pick("a.mp3", mp3("Song", "", 20));
    phone.pass(2_000);
    assert!(phone.says("The band is in use"));
    phone.band.pace = 15;
    phone.pass(20_000);
    assert_eq!(phone.states(), [&State::Done]);
}

#[test]
fn without_a_band_the_page_says_so() {
    let mut phone = Phone::new();
    phone.connect(false);
    phone.pass(5_000);
    assert_eq!(phone.messages, 0);
    assert!(phone.says("Connect your band in AstroBox first"));
    assert!(!phone.can(click::ADD) && phone.can(click::LOOK));
    phone.app.chinese = true;
    assert!(phone.says("请先在 AstroBox 中连接手环"));
    phone.connect(true);
    phone.pass(1_000);
    assert!(phone.says("还可存放") && phone.says("添加歌曲"));
}

#[test]
fn every_button_and_bar_is_complete() {
    let mut phone = Phone::new();
    phone.pick("a.mp3", mp3("Song", "", 60));
    phone.pick("b.mp3", mp3("Other", "", 60));
    phone.pass(3_000);
    fn check(view: &View) {
        match view.kind {
            Kind::Button => assert!(view.click.is_some() && !view.texts().join("").is_empty()),
            Kind::Progress => assert!(view.props.iter().any(|(name, _)| *name == "value")),
            Kind::P | Kind::Badge | Kind::Span => assert!(view.text.is_some()),
            Kind::Div | Kind::Card | Kind::Separator => assert!(view.text.is_none()),
            Kind::Checkbox => assert!(
                view.change.is_some() != view.disabled
                    && view.props.iter().any(|(name, _)| *name == "checked")
            ),
        }
        view.children.iter().for_each(check);
    }
    check(&phone.page());
    phone.pass(60_000);
    check(&phone.page());
    phone.click(click::TICK_ALL);
    phone.click(click::DELETE);
    check(&phone.page());
    phone.click(click::DELETE_NOW);
    check(&phone.page());
}

/// So many small songs are on the band already.
fn with_songs(count: u64) -> Phone {
    let mut phone = Phone::new();
    let mut list = [0; 64].to_vec();
    list[..4].copy_from_slice(b"BPM1");
    list[4..6].copy_from_slice(&(count as u16).to_le_bytes());
    list[6..8].copy_from_slice(&512u16.to_le_bytes());
    for number in 1..=count {
        let song = Song::new(number, 2_000, 0);
        let mut record = song.record();
        record[8..10].copy_from_slice(&(number as u16).to_le_bytes());
        list.extend(record);
        phone.band.put(&format!("s{number:03}.bin"), &song.music);
    }
    phone.band.put("songs.bin", &list);
    phone.pass(5_000);
    phone
}

#[test]
fn ticked_songs_are_deleted_after_a_question() {
    let mut phone = with_songs(6);
    phone.band.packs = vec![Song::new(70, 300, 0)];
    phone.app.look(phone.now);
    phone.pass(1_000);
    assert!(phone.says("Tick the songs you want to delete.") && !phone.can(click::DELETE));
    let (second, fifth, pack) = (
        phone.tick_of("Song 2"),
        phone.tick_of("Song 5"),
        phone.tick_of("Song 70"),
    );
    for tick in [&second, &fifth, &pack, &second, &second] {
        phone.click(tick);
    }
    assert!(
        phone.says("3 selected · 5 KB"),
        "{:?}",
        phone.page().texts()
    );
    // Nothing happens before the second click, and there is a way back.
    phone.click(click::DELETE);
    assert!(phone.says("Delete these 3 songs from the band? This cannot be undone."));
    phone.pass(5_000);
    assert_eq!(phone.titles().len(), 7);
    phone.click(click::KEEP);
    assert!(phone.says("3 selected") && !phone.can(click::DELETE_NOW));
    // Whoever changes the choice is asked again.
    phone.click(click::DELETE);
    phone.click(&second);
    assert!(!phone.can(click::DELETE_NOW) && phone.says("2 selected"));
    phone.app.delete(phone.now);
    phone.pass(5_000);
    assert_eq!(phone.titles().len(), 7);

    phone.click(click::DELETE);
    phone.click(click::DELETE_NOW);
    assert!(phone.says("Deleting: 0 of 2 done") && !phone.can(click::TICK) && phone.app.busy());
    phone.pass(1_000);
    let left = ["Song 1", "Song 2", "Song 3", "Song 4", "Song 6"];
    assert_eq!(phone.titles(), left);
    assert!(phone.says("2 songs deleted.") && phone.says("BandTune 1.0.0 · 5 songs"));
    assert!(!phone.says("Song 5") && !phone.says("song pack"));
    phone.pass(1_000);
    assert!(!phone.app.busy() && phone.app.ticked() == (0, 0));

    // All of them, and the band is empty.
    phone.click(click::TICK_ALL);
    assert!(phone.says("5 selected") && !phone.can(click::TICK_ALL));
    phone.click(click::TICK_NONE);
    assert!(!phone.can(click::DELETE));
    phone.click(click::TICK_ALL);
    phone.click(click::DELETE);
    phone.click(click::DELETE_NOW);
    phone.pass(2_000);
    assert!(phone.titles().is_empty() && phone.says("0 songs"));
    assert_eq!((phone.band.open, phone.band.files.len()), (0, 1));
    let messages = phone.messages;
    phone.pass(60_000);
    assert_eq!(phone.messages, messages);
}

#[test]
fn many_songs_go_in_several_messages() {
    let mut phone = with_songs(300);
    assert_eq!(phone.app.songs().len(), 300);
    // With so many the buttons are also below the list.
    let buttons = |phone: &Phone, what| {
        let page = phone.page();
        let clicks = page.buttons().into_iter().filter(|(c, _)| *c == what);
        clicks.count()
    };
    assert_eq!(buttons(&phone, click::TICK_ALL), 2);
    phone.click(click::TICK_ALL);
    let spared = [phone.tick_of("Song 7"), phone.tick_of("Song 299")];
    spared.iter().for_each(|tick| phone.click(tick));
    phone.click(click::DELETE);
    phone.click(click::DELETE_NOW);
    let mut seen = Vec::new();
    while let Deleting::Now { gone, all } = phone.app.deleting() {
        assert_eq!(all, 298);
        seen.push(gone);
        phone.pass(20);
        assert!(phone.now < 60_000);
    }
    seen.dedup();
    assert_eq!(seen, [0, 119, 238]);
    assert_eq!(phone.app.deleting(), Deleting::Done(298));
    assert_eq!(phone.titles(), ["Song 7", "Song 299"]);
}

/// The band deletes a few songs each time it is asked, so that its page and the music do not
/// have to wait. The page here shows how far it is.
#[test]
fn many_songs_go_in_portions() {
    for (songs, portion) in [(30, 7), (130, 9), (5, 1), (119, 119), (120, 119)] {
        let mut phone = with_songs(songs);
        let songs = songs as usize;
        phone.band.portion = portion;
        phone.click(click::TICK_ALL);
        phone.click(click::DELETE);
        phone.click(click::DELETE_NOW);
        let (messages, begun, mut seen) = (phone.messages, phone.now, vec![0]);
        while let Deleting::Now { gone, all } = phone.app.deleting() {
            assert_eq!(all, songs);
            assert!(gone <= songs - phone.titles().len());
            assert!(gone >= *seen.last().unwrap());
            seen.push(gone);
            phone.pass(10);
            assert!(phone.now < begun + 30_000);
        }
        seen.dedup();
        assert_eq!(phone.app.deleting(), Deleting::Done(songs));
        assert!(phone.titles().is_empty());
        let batches = [songs.min(119), songs.saturating_sub(119)];
        let portions: usize = batches.iter().map(|songs| songs.div_ceil(portion)).sum();
        assert_eq!(
            (phone.messages - messages, seen.len()),
            (portions, portions)
        );
    }
    // One of them plays and is let go only after a while; the others go on meanwhile.
    let mut phone = with_songs(12);
    phone.band.portion = 4;
    let first = phone.band.record(0).unwrap();
    phone.band.playing = vec![wire::mark(&first, "own"); 6];
    phone.click(click::TICK_ALL);
    phone.click(click::DELETE);
    phone.click(click::DELETE_NOW);
    phone.pass(1_000);
    assert_eq!(phone.app.deleting(), Deleting::Now { gone: 11, all: 12 });
    phone.pass(3_000);
    assert_eq!(phone.app.deleting(), Deleting::Done(12));
}

/// An answer that comes after the plugin has asked again must not count for the next songs.
#[test]
fn answers_that_come_too_late_do_not_count() {
    for late in (2_000..6_000).step_by(20) {
        let mut phone = with_songs(200);
        phone.click(click::TICK_ALL);
        phone.click(click::DELETE);
        phone.click(click::DELETE_NOW);
        phone.late = Some(late);
        let begun = phone.now;
        while let Deleting::Now { gone, .. } = phone.app.deleting() {
            let really = 200 - phone.titles().len();
            assert!(gone <= really, "{gone} of {really}, {late} ms late");
            phone.pass(10);
            assert!(phone.now < begun + 10_000);
        }
        assert_eq!(phone.app.deleting(), Deleting::Done(200));
        assert!(phone.titles().is_empty(), "{late} ms late");
        phone.pass(10_000);
        assert!(phone.on_the_way.is_empty() && phone.app.songs().is_empty());
        assert_eq!(phone.app.deleting(), Deleting::Done(200));
    }
}

#[test]
fn a_song_that_plays_only_takes_longer() {
    let mut phone = with_songs(3);
    let first = phone.band.record(0).unwrap();
    phone.band.playing = vec![wire::mark(&first, "own"); 4];
    phone.click(click::TICK_ALL);
    phone.click(click::DELETE);
    phone.click(click::DELETE_NOW);
    phone.pass(800);
    assert!(matches!(phone.app.deleting(), Deleting::Now { .. }));
    phone.pass(3_000);
    assert_eq!(phone.app.deleting(), Deleting::Done(3));

    // One that the player never lets go does not keep the page busy for ever.
    let mut phone = with_songs(2);
    let first = phone.band.record(0).unwrap();
    phone.band.playing = vec![wire::mark(&first, "own"); 1_000];
    phone.click(click::TICK_ALL);
    phone.click(click::DELETE);
    phone.click(click::DELETE_NOW);
    phone.pass(30_000);
    assert!(phone.says("A song is still in use on the band."));
    assert!(phone.titles() == ["Song 1"] && phone.app.songs().len() == 1);
}

#[test]
fn lost_messages_do_not_matter_to_deleting() {
    for (lose, lose_answers) in [(2, 0), (0, 2), (1, 1)] {
        let mut phone = with_songs(4);
        (phone.lose, phone.lose_answers) = (lose, lose_answers);
        let tick = phone.tick_of("Song 3");
        phone.click(&tick);
        phone.click(click::DELETE);
        phone.click(click::DELETE_NOW);
        phone.pass(15_000);
        assert_eq!(
            phone.app.deleting(),
            Deleting::Done(1),
            "{lose}, {lose_answers}"
        );
        assert_eq!(phone.titles(), ["Song 1", "Song 2", "Song 4"]);
    }
    // Without an end it is given up, and the page shows what is still there.
    let mut phone = with_songs(4);
    phone.lose = usize::MAX;
    phone.click(click::TICK_ALL);
    phone.click(click::DELETE);
    phone.click(click::DELETE_NOW);
    phone.pass(20_000);
    assert!(phone.says("The band did not answer.") && phone.says("Song 4"));
    assert!(phone.titles().len() == 4 && phone.can(click::TICK_ALL));

    // The band is gone in the middle.
    let mut phone = with_songs(4);
    phone.lose = usize::MAX;
    phone.click(click::TICK_ALL);
    phone.click(click::DELETE);
    phone.click(click::DELETE_NOW);
    phone.pass(300);
    phone.trouble = Some("device_not_connected: gone");
    phone.connect(false);
    phone.pass(5_000);
    assert!(!phone.app.busy() && phone.titles().len() == 4);
    (phone.trouble, phone.lose) = (None, 0);
    phone.connect(true);
    phone.pass(5_000);
    assert!(phone.can(click::TICK_ALL) && phone.app.ticked().0 == 0);
    // Not allowed: nobody is asked twice.
    phone.click(click::TICK_ALL);
    phone.click(click::DELETE);
    phone.click(click::DELETE_NOW);
    phone.trouble = Some("permission denied");
    let messages = phone.messages;
    phone.pass(20_000);
    assert_eq!(phone.messages, messages + 1);
    assert!(phone.says("AstroBox was not allowed to ask the band."));
}

/// The plugin numbers its questions, and so does every song that is being sent.
#[test]
fn songs_can_be_deleted_while_another_one_is_sent() {
    for wait in (0..6_000).step_by(400) {
        let mut phone = with_songs(9);
        phone.pick("a.mp3", mp3("New", "Someone", 40));
        phone.pass(300 + wait);
        let ticks = [phone.tick_of("Song 2"), phone.tick_of("Song 8")];
        for tick in &ticks {
            phone.click(tick);
        }
        phone.click(click::DELETE);
        phone.click(click::DELETE_NOW);
        phone.pass(500);
        assert_eq!(phone.app.deleting(), Deleting::Done(2), "after {wait} ms");
        let there = phone.app.songs().len();
        assert!(there == 7 || there == 8 && phone.states() == [&State::Done]);
        phone.pass(30_000);
        assert_eq!(phone.app.songs().len(), 8, "after {wait} ms");
        assert_eq!(phone.states(), [&State::Done], "after {wait} ms");
        let mut titles = phone.titles();
        titles.sort();
        let want = [
            "New", "Song 1", "Song 3", "Song 4", "Song 5", "Song 6", "Song 7", "Song 9",
        ];
        assert_eq!(titles, want);
    }
}

/// What is there, and how much room there is, is only certain when the songs are gone.
#[test]
fn a_song_that_is_added_during_the_deletion_waits_for_its_end() {
    let mut phone = with_songs(30);
    phone.pick("a.mp3", mp3("New", "Someone", 5));
    phone.pass(10_000);
    assert_eq!(phone.states(), [&State::Done]);
    // The same file again, while its copy on the band goes.
    phone.band.portion = 2;
    phone.click(click::TICK_ALL);
    phone.click(click::DELETE);
    phone.click(click::DELETE_NOW);
    phone.pick("a.mp3", mp3("New", "Someone", 5));
    phone.pass(200);
    assert!(matches!(phone.app.deleting(), Deleting::Now { .. }));
    phone.pass(30_000);
    assert_eq!(phone.states(), [&State::Done, &State::Done]);
    assert_eq!(phone.titles(), ["New"]);

    // There is only room for it when they are gone.
    let mut phone = with_songs(40);
    phone.band.portion = 4;
    let big = mp3("Big", "", 9);
    let there: usize = phone
        .band
        .files
        .values()
        .map(|file| file.borrow().now.len())
        .sum();
    phone.band.free = (there + big.len() + 10_000) as u64;
    assert!(phone.band.free().unwrap() < 200_000);
    phone.click(click::TICK_ALL);
    phone.click(click::DELETE);
    phone.click(click::DELETE_NOW);
    phone.pick("b.mp3", big);
    phone.pass(30_000);
    assert_eq!(phone.states(), [&State::Done], "{:?}", phone.page().texts());
    assert_eq!(phone.titles(), ["Big"]);
}

/// The list comes in several messages, by place. Songs that go in between move the rest up.
#[test]
fn the_list_is_complete_even_if_it_was_being_read_while_songs_went() {
    for wait in 0..60 {
        let mut phone = with_songs(40);
        let ticks = ["Song 1", "Song 2", "Song 3", "Song 20"].map(|title| phone.tick_of(title));
        ticks.iter().for_each(|tick| phone.click(tick));
        phone.click(click::DELETE);
        phone.app.look(phone.now);
        phone.pass(wait * 5);
        // Until the list is there again the ticks stay as they are.
        assert_eq!(phone.app.ticked().0, 4, "after {} ms", wait * 5);
        phone.click(click::DELETE_NOW);
        phone.pass(3_000);
        assert_eq!(phone.app.deleting(), Deleting::Done(4));
        let shown: Vec<_> = phone
            .app
            .songs()
            .iter()
            .map(|song| song.title.clone())
            .collect();
        assert_eq!(shown, phone.titles(), "after {} ms", wait * 5);
        assert_eq!(shown.len(), 36);
    }
}

#[test]
fn a_tick_is_understood_in_every_form() {
    for (payload, want) in [
        ("{\"checked\":true}", Some(true)),
        ("{\"checked\": false}", Some(false)),
        (" { \"value\" : true } ", Some(true)),
        ("true", Some(true)),
        ("false", Some(false)),
        ("", None),
        ("{}", None),
        ("{\"checked\":\"indeterminate\"}", None),
        ("{\"checked\":true,\"value\":false}", None),
    ] {
        assert_eq!(checked(payload), want, "{payload}");
    }
    assert_eq!(click::mark("tick:0000beef"), Some(0xBEEF));
    for wrong in ["tick:", "tick:xyz", "all", "remove:1", "tick:123456789"] {
        assert_eq!(click::mark(wrong), None, "{wrong}");
    }
    // Clicks that come too late, after the song has gone, do nothing.
    let mut phone = with_songs(2);
    phone.app.tick(0x1234, Some(true));
    assert_eq!(phone.app.ticked().0, 0);
    let mark = phone.app.songs()[0].mark;
    phone.app.tick(mark, Some(true));
    phone.app.tick(mark, Some(true));
    assert_eq!(phone.app.ticked().0, 1);
    phone.band.packs.clear();
    let gone = wire::delete(1, [mark].into_iter());
    phone.receiver.take(&mut phone.band, gone.as_bytes());
    phone.app.look(phone.now);
    phone.pass(1_000);
    assert_eq!(phone.app.ticked().0, 0);
}

/// PREVIEW=FOLDER cargo test --test app preview -- --ignored
#[test]
#[ignore = "writes files to look at"]
fn preview() {
    let folder = std::env::var("PREVIEW").expect("a folder");
    for (name, chinese) in [("page-en.html", false), ("page-zh.html", true)] {
        let mut views = Vec::new();
        let mut phone = Phone::new();
        phone.app.chinese = chinese;
        phone.trouble = Some("Canopus module 'bandtune' is not installed");
        phone.pass(3_000);
        views.push(phone.page());

        phone.trouble = None;
        phone.app.look(phone.now);
        phone.band.packs = vec![Song {
            title: "Paper Lanterns".into(),
            artist: "Lina Moreau".into(),
            length_ms: 212_000,
            ..Song::new(1, 300, 0)
        }];
        phone.pick("a.mp3", mp3("Slow Tide", "The Quiet Harbour", 120));
        phone.pass(18_000);
        phone.pick(
            "b.mp3",
            mp3(
                "A Rather Long Title That Does Not Fit Into One Line",
                "Someone Invented",
                215,
            ),
        );
        phone.pick("c.mp3", mp3("微风与海", "测试乐队", 180));
        phone.pass(8_000);
        phone.band.pace = 2;
        phone.pass(3_000);
        phone.pick("d.wav", b"no song".to_vec());
        phone.pass(300);
        views.push(phone.page());

        phone.band.pace = 15;
        phone.pass(120_000);
        phone.app.clear();
        for title in ["Slow Tide", "微风与海"] {
            let tick = phone.tick_of(title);
            phone.click(&tick);
        }
        views.push(phone.page());
        phone.click(click::DELETE);
        views.push(phone.page());
        phone.click(click::DELETE_NOW);
        phone.pass(3_000);
        views.push(phone.page());
        std::fs::write(format!("{folder}/{name}"), preview::sheet(&views)).unwrap();
    }
}
