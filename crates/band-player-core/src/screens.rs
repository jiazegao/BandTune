//! What each page shows.
//!
//! The library is the way in: the current song on top, the playlists as tiles in their own
//! colors, and below them all songs. A tap on a song opens the player: the cover with a column
//! of switches beside it. Everything else lies behind the thing it is about: the song behind its
//! cover, the time behind the bar, the sound behind the headphones.

use core::fmt::{self, Display, Formatter};

use crate::icons::{ICONS, Icon};
use crate::lists::{PLAYLISTS, Source};
use crate::player::Order;
use crate::scene::{Align, Area, CORNER, NONE, Overflow, Scene, WIDTH};

/// What a page shows. Its number is its place on the band: a page only opens pages with a higher
/// number, or goes back to 0.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Page {
    /// The current song, the playlists, and all songs.
    Library = 0,
    /// One playlist, whichever [`Action::Show`] opened.
    List = 1,
    Player = 2,
    /// The current song: its size, the playlists it is in, delete it.
    Song = 3,
    /// Where the song is, and when the music ends.
    Time = 4,
    /// Everything about the sound: volume, headphones, quality.
    Sound = 5,
    Headphones = 6,
    /// Version, storage, numbers about the stream, and the way to delete everything.
    Info = 7,
}

/// How many pages the band has to know; it allows eight.
pub const PAGE_NUMBERS: u32 = 8;

impl Page {
    pub const fn number(self) -> u32 {
        self as u32
    }

    pub const fn from_number(number: u32) -> Option<Self> {
        Some(match number {
            0 => Self::Library,
            1 => Self::List,
            2 => Self::Player,
            3 => Self::Song,
            4 => Self::Time,
            5 => Self::Sound,
            6 => Self::Headphones,
            7 => Self::Info,
            _ => return None,
        })
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Open(Page),
    Toggle,
    Next,
    Previous,
    Back10,
    Forward10,
    Stop,
    /// The next play order for the list that plays now, or for the open list.
    Order,
    ListOrder,
    Sleep,
    Quieter,
    Louder,
    /// Plays a song by its number in the open list.
    Play(u16),
    /// Turns to the part of the open list that starts at this number.
    Turn(u16),
    Search,
    StopSearch,
    Reconnect,
    Disconnect,
    PairAgain,
    /// Connects to a found device; the number is `Device::key`, 24 bits.
    Device(u32),
    /// The next sound quality: 31, 39, 53.
    Quality,
    Joint,
    /// The next amount of music that the headphones get in advance.
    Reserve,
    /// Opens [`Page::List`] with this playlist.
    Show(u8),
    /// Puts the current song into the playlist with this number, or takes it out.
    Add(u8),
    Remove(u8),
    /// Deletes the current song from the band; it takes two taps.
    Delete,
    /// Deletes everything that the player has ever stored; it takes two taps, too.
    Forget,
}

impl Action {
    /// Never `scene::NONE`: the action in the top 8 bits, its number below.
    pub fn code(self) -> u32 {
        let (kind, number) = match self {
            Self::Open(page) => (1, page.number()),
            Self::Toggle => (2, 0),
            Self::Next => (3, 0),
            Self::Previous => (4, 0),
            Self::Back10 => (5, 0),
            Self::Forward10 => (6, 0),
            Self::Stop => (7, 0),
            Self::Order => (8, 0),
            Self::Sleep => (9, 0),
            Self::Quieter => (10, 0),
            Self::Louder => (11, 0),
            Self::Play(song) => (12, song.into()),
            Self::Turn(first) => (13, first.into()),
            Self::Search => (14, 0),
            Self::StopSearch => (15, 0),
            Self::Reconnect => (16, 0),
            Self::Disconnect => (17, 0),
            Self::PairAgain => (18, 0),
            Self::Device(key) => (19, key & 0xff_ffff),
            Self::Quality => (20, 0),
            Self::Joint => (21, 0),
            Self::Show(list) => (22, list.into()),
            Self::Add(list) => (23, list.into()),
            Self::Remove(list) => (24, list.into()),
            Self::Delete => (25, 0),
            Self::ListOrder => (26, 0),
            Self::Reserve => (27, 0),
            Self::Forget => (28, 0),
        };
        kind << 24 | number
    }

    pub fn from_code(code: u32) -> Option<Self> {
        let number = code & 0xff_ffff;
        let action = match code >> 24 {
            1 => Self::Open(Page::from_number(number)?),
            2 => Self::Toggle,
            3 => Self::Next,
            4 => Self::Previous,
            5 => Self::Back10,
            6 => Self::Forward10,
            7 => Self::Stop,
            8 => Self::Order,
            9 => Self::Sleep,
            10 => Self::Quieter,
            11 => Self::Louder,
            12 => Self::Play(number as u16),
            13 => Self::Turn(number as u16),
            14 => Self::Search,
            15 => Self::StopSearch,
            16 => Self::Reconnect,
            17 => Self::Disconnect,
            18 => Self::PairAgain,
            19 => Self::Device(number),
            20 => Self::Quality,
            21 => Self::Joint,
            22..=24 if number >= PLAYLISTS as u32 => return None,
            22 => Self::Show(number as u8),
            23 => Self::Add(number as u8),
            24 => Self::Remove(number as u8),
            25 => Self::Delete,
            26 => Self::ListOrder,
            27 => Self::Reserve,
            28 => Self::Forget,
            _ => return None,
        };
        // A number that does not belong to the action makes the code unknown.
        (action.code() == code).then_some(action)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Playback {
    Stopped,
    Starting,
    Playing,
    Paused,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Headphones<'a> {
    BluetoothOff,
    /// Not connected; the name of the last ones, if there were any.
    Away(Option<&'a str>),
    Searching,
    Connecting(&'a str),
    Connected(&'a str),
    Failed(&'a str),
}

/// Something went wrong that the listener can do something about.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// Another player uses Bluetooth; the band has to be restarted.
    OtherPlayer,
    CannotReadSong,
    NoCommonFormat,
    NoAnswer,
    Busy,
    Code(i32),
}

/// How far the wish to delete everything has come.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Forget {
    #[default]
    Offered,
    /// The button was tapped once.
    Asked,
    /// The player is at it.
    Working,
    /// Nothing is left. The player does nothing any more until the band restarts.
    Done,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Device<'a> {
    pub name: &'a str,
    pub key: u32,
    /// In dBm: the closer to 0, the stronger. Anything from 0 on is unknown.
    pub signal: i8,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SongText<'a> {
    pub title: &'a str,
    pub artist: &'a str,
}

/// A playlist: how many of its songs are on the band, and whether it holds the
/// current one.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Playlist {
    pub count: u16,
    pub holds: bool,
}

/// Everything the pages can show, copied out of the player before drawing.
#[derive(Copy, Clone, Debug)]
pub struct View<'a> {
    /// Chinese texts; otherwise English.
    pub chinese: bool,
    /// The folder of the icon files in [`ICONS`], without a slash at the end.
    pub assets: &'a str,
    /// The current song and its cover file.
    pub song: Option<SongText<'a>>,
    pub cover: Option<&'a str>,
    /// Size of its file, and whether the delete button was tapped once and
    /// waits for the second tap.
    pub song_bytes: u32,
    pub deleting: bool,
    pub playlists: [Playlist; PLAYLISTS],
    pub playback: Playback,
    pub position_ms: u32,
    pub length_ms: u32,
    pub headphones: Headphones<'a>,
    pub devices: &'a [Device<'a>],
    /// Percent, once the headphones have told it.
    pub volume: Option<u8>,
    /// The order of the list that plays now, and whether it was changed a moment ago.
    pub order: Order,
    pub order_is_new: bool,
    pub sleep_minutes: Option<u16>,
    /// The list that plays now: a playlist, or all songs.
    pub queue: Source,
    /// Songs on the band.
    pub song_count: u16,
    /// The open list, its own play order, and the part of it that is on the page:
    /// at most [`LIST_SONGS`] songs from number `first` on.
    pub source: Source,
    pub list_order: Order,
    pub list_count: u16,
    pub first: u16,
    pub list: &'a [SongText<'a>],
    /// The current song's number in the open list.
    pub current: Option<u16>,
    /// Bytes of all songs together, and free in the band's storage.
    pub songs_bytes: u64,
    pub free_bytes: Option<u64>,
    /// Chosen quality (31, 39 or 53) and joint stereo.
    pub quality: u8,
    pub joint: bool,
    /// What the headphones agreed to, while connected.
    pub agreed: Option<(u8, bool)>,
    /// The highest quality that the headphones allow, once they have told it.
    pub allowed: Option<u8>,
    /// How much music the headphones are to get in advance, how much they hold now, and the
    /// least of it since it was full. All in milliseconds.
    pub reserve_ms: u32,
    pub reserve_now_ms: u32,
    pub reserve_lowest_ms: Option<u32>,
    /// The longest time that the radio had music to send and sent none, if that can be told.
    pub radio_pause_ms: Option<u32>,
    pub gaps: u32,
    pub late_ms: u32,
    /// How often the player had to wake silent headphones.
    pub restarts: u32,
    /// How long the band's storage was busy at most.
    pub busy_ms: u32,
    /// Touches that had to wait because another task asked the touch chip, waits for that
    /// chip that were cut short, and the longest one.
    /// None of these numbers says anything if the player does not know the touch chip.
    pub touch_guarded: bool,
    pub touches_held: u32,
    pub touch_waits_ended: u32,
    /// A letter for who waited then.
    pub touch_who: u8,
    pub touch_wait_ms: u32,
    pub notice: Option<Notice>,
    pub forget: Forget,
    pub version: &'a str,
}

/// How many songs of a list stand on a page at a time.
pub const LIST_SONGS: usize = 8;

/// Where the source code is; the license asks for that.
pub const SOURCE: [&str; 2] = ["github.com/", "jiazegao/BandTune"];

/// Fills `scene` with the page. The scene is cleared first.
pub fn draw(scene: &mut Scene, page: Page, view: &View) {
    scene.clear();
    let mut pen = Pen {
        scene,
        view,
        y: GAP,
    };
    let title = pen.say(match page {
        Page::Library => Word::App,
        Page::List => match view.source {
            Source::Local => Word::AllSongs,
            Source::Playlist(list) => list_name(list),
        },
        Page::Player => match view.playback {
            Playback::Stopped => Word::Ready,
            Playback::Starting => Word::Starting,
            Playback::Playing => Word::Playing,
            Playback::Paused => Word::Paused,
        },
        Page::Song => Word::Song,
        Page::Time => Word::Time,
        Page::Sound => Word::Sound,
        Page::Headphones => Word::Bluetooth,
        Page::Info => Word::Info,
    });
    pen.scene.set_title(format_args!("{title}"));
    // While everything is being deleted, and after that, there is nothing else to show or to do.
    let (color, word) = match view.forget {
        Forget::Working => (GREY, Word::Deleting),
        Forget::Done => (AMBER, Word::Forgotten),
        Forget::Offered | Forget::Asked => return pen.page(page),
    };
    let text = Report(pen.say(word), None);
    pen.hint(color, text);
}

impl Pen<'_> {
    fn page(&mut self, page: Page) {
        match page {
            Page::Library => self.library(),
            Page::List => self.list(),
            Page::Player => self.player(),
            Page::Song => self.song(),
            Page::Time => self.time(),
            Page::Sound => self.sound(),
            Page::Headphones => self.headphones(),
            Page::Info => self.info(),
        }
    }
}

/// The playlists have fixed names: the band has no keyboard.
fn list_name(list: u8) -> Word {
    match list {
        0 => Word::Liked,
        1 => Word::List1,
        2 => Word::List2,
        _ => Word::List3,
    }
}

macro_rules! words {
    ($($word:ident $english:literal $chinese:literal)*) => {
        #[derive(Copy, Clone)]
        enum Word { $($word),* }

        /// An English and a Chinese line for each [`Word`]. One long text takes
        /// less room than a table of pointers, and a page looks up few words.
        const WORDS: &str = concat!($($english, "\n", $chinese, "\n"),*);
    };
}

words! {
    App "BandTune" "随环听"
    AllSongs "All songs" "全部歌曲"
    Liked "Liked" "我喜欢"
    List1 "List 1" "歌单 1"
    List2 "List 2" "歌单 2"
    List3 "List 3" "歌单 3"
    Song "Song" "歌曲"
    Time "Time" "进度与定时"
    Sound "Audio" "音频"
    Bluetooth "Bluetooth" "耳机"
    Info "Info" "信息"
    Library "Library" "曲库"

    Ready "Player" "播放器"
    Playing "Playing" "正在播放"
    Paused "Paused" "已暂停"
    Starting "Loading" "正在加载"
    PlayAll "Play all" "播放全部"

    OneSong "song" "首歌"
    ManySongs "songs" "首歌"
    NoSongs "No songs yet" "还没有歌曲"
    AddSongs
        "Send songs with the BandTune plugin in AstroBox"
        "用 AstroBox 的随环听插件传歌"
    EmptyLiked "Tap the heart while a song plays" "播放时点心形，歌曲就会出现在这里"
    EmptyList "Tap the cover of a song, then this list" "播放时点封面，再点这个歌单"
    NoSong "No song chosen" "还没有选择歌曲"

    InLists "In these lists" "所在歌单"
    Delete "Delete song" "删除歌曲"
    FromBand "from the band" "从手环上删除"
    TapAgain "Tap again" "再点一次"
    ForGood "It's gone for good" "删除后无法恢复"

    BluetoothOff "Bluetooth off" "蓝牙已关闭"
    NotConnected "Not connected" "未连接"
    NoDevice "No device" "未连接"
    Searching "Searching..." "正在搜索..."
    Connecting "Connecting..." "正在连接..."
    Connected "Connected" "已连接"
    Failed "Can't connect" "连接失败"
    NoContact "No contact" "连接失败"

    CannotRead "Can't read it" "无法读取"
    Restart "Restart band" "请重启手环"
    RestartAdvice
        "Another player uses Bluetooth. Restart the band."
        "其他播放器正在使用蓝牙，请重启手环"
    Unfit "Not suitable" "耳机不兼容"
    UnfitAdvice
        "They do not work with this player."
        "这副耳机与本播放器不兼容"
    NoAnswer "No answer" "耳机无响应"
    NoAnswerAdvice
        "No answer. Turn them on and try again."
        "没有响应，请先打开耳机再试"
    Busy "Radio busy" "蓝牙正忙"
    BusyAdvice "Bluetooth is busy. Try again soon." "蓝牙忙，请稍后再试"
    Error "Error" "错误"

    Left "left" "剩余"
    Back10 "-10 s" "-10秒"
    Forward10 "+10 s" "+10秒"
    InOrder "In order" "顺序播放"
    RepeatAll "Repeat all" "列表循环"
    RepeatOne "Repeat one" "单曲循环"
    Shuffle "Shuffle" "随机播放"
    SleepTimer "Sleep timer" "定时关闭"
    Minutes "min" "分钟"
    Stop "Stop" "停止播放"

    Volume "Volume" "音量"
    VolumeUnknown "Volume unknown" "音量未知"
    VolumeAdvice "Change it on the headphones" "请在耳机上调音量"
    Quality "Quality" "音质"
    Steady "Steady" "稳定"
    Good "Good" "较好"
    Best "Best" "最好"
    JointStereo "Joint stereo" "联合立体声"
    On "On" "已开启"
    Off "Off" "已关闭"
    OnLater "On next time" "重新连接后开启"
    OffLater "Off next time" "重新连接后关闭"
    Reserve "Kept ready" "耳机预存"
    NotForAirPods "AirPods need 0 s, or they fall silent" "AirPods 请用 0 秒 否则会没有声音"
    Seconds "s" "秒"

    Search "Search" "搜索耳机"
    StopSearch "Stop search" "停止搜索"
    Reconnect "Reconnect" "重新连接"
    PairAgain "Pair again" "重新配对"
    Disconnect "Disconnect" "断开连接"
    Cancel "Cancel" "取消"
    Signal "Signal" "信号"
    PairingMode "Put headphones in pairing mode" "让耳机进入配对模式"
    TurnOn "Turn on Bluetooth on the band" "请先打开手环的蓝牙"

    Version "Version" "版本"
    Code "Source code" "源代码"
    SongStorage "Songs" "歌曲占用"
    FreeStorage "Free storage" "剩余空间"
    InUse "In use now" "当前使用"
    Joint "joint" "联合立体声"
    Separate "separate" "普通立体声"
    Allowed "Headphones allow" "耳机最高支持"
    ReserveNow "Kept ready / least" "耳机预存 / 最低"
    RadioPause "Radio pause" "无线最长停顿"
    Gaps "Gaps" "断音次数"
    Delay "Longest delay" "最长延迟"
    Restarts "Restarts" "自动恢复次数"
    StorageBusy "Storage busy" "存储最长占用"
    TouchesHeld "Touches queued" "触摸排队次数"
    TouchWait "Touch chip wait" "触摸最长等待"
    MoreWhilePlaying "More while music plays" "播放时会显示更多"
    Forget "Delete all" "删除全部数据"
    Everything "songs, settings" "歌曲、歌单、设置"
    Deleting "Deleting..." "正在删除…"
    Forgotten
        "All deleted. You can uninstall BandTune now."
        "数据已全部删除，现在可以卸载随环听"
}

// The look: a small hi-fi set. Whatever is on or plays is amber, on warm and nearly black
// cards. Every playlist has a color of its own.
const WHITE: u32 = 0xffffff;
const GREY: u32 = 0xa39c90;
/// The text of a button that does nothing now.
const DIM: u32 = 0x5f5a52;
const BLACK: u32 = 0x000000;
const CARD: u32 = 0x24211c;
/// The card of the song that plays.
const CARD_ON: u32 = 0x3a2b10;
/// The rim around what plays: the playlist in the library, and the song in every list.
const BLUE: u32 = 0x3d94ff;
const AMBER: u32 = 0xffb32e;
/// The empty part of a scale.
const TRACK: u32 = 0x423d35;
/// The loud end of a scale, and whatever is wrong.
const CORAL: u32 = 0xff7a59;
/// Something that cannot be taken back.
const RED: u32 = 0xff5a4f;
const CARD_RED: u32 = 0x38170f;
/// The tiles of the playlists.
const TILES: [u32; PLAYLISTS] = [0x3b1823, 0x3a2b10, 0x10322c, 0x182a47];

/// The only four font sizes, each with the height of a line in the band's font.
const SMALL: (u8, i16) = (20, 27);
/// For the titles of cards: about 14 letters fit.
const SONG: (u8, i16) = (24, 32);
const NORMAL: (u8, i16) = (26, 34);
const BIG: (u8, i16) = (44, 58);

const SIDE: i16 = 8;
const WIDE: i16 = WIDTH - 2 * SIDE;
const GAP: i16 = 6;
const ROUND: i16 = 24;
/// Two things side by side.
const HALF: i16 = (WIDE - GAP) / 2;
const RIGHT: i16 = SIDE + HALF + GAP;
/// Where a text on the bare page begins, and its width.
const MARGIN: i16 = 14;
const TEXT: i16 = WIDTH - 2 * MARGIN;
/// The same for a text that may get a card under it.
const INSET: i16 = 18;
const INNER: i16 = WIDTH - 2 * INSET;
/// Room below a long page, to scroll its last card out of the round end.
const END: i16 = CORNER * 2 / 3 - 6;

/// Where things are that need another place on the broad panel. First the capsule.
#[cfg(not(feature = "wide"))]
mod place {
    use super::{Area, HALF};
    /// The tile of a playlist is half as wide as the panel. Its height, then in it the icon,
    /// and the left end, the middle and the width of the number of songs and of the name.
    pub const TILE: i16 = 74;
    pub const TILE_ICON: (i16, i16) = (10, 7);
    pub const TILE_COUNT: (i16, i16, i16) = (43, 24, HALF - 43 - 12);
    pub const TILE_NAME: (i16, i16, i16) = (14, 54, HALF - 18);
    /// The page of the player, from the top down. The song stands below its cover.
    pub const COVER: Area = Area::new(8, 8, 130, 130);
    /// Like, play order and sound, and the card that holds them: one below the other.
    pub const SWITCHES: Area = Area::new(146, 0, 58, 148);
    pub const SWITCH: [Area; 3] = [
        Area::new(146, 0, 58, 48),
        Area::new(146, 50, 58, 48),
        Area::new(146, 100, 58, 48),
    ];
    pub const SONG: Area = Area::new(8, 153, 196, 64);
    pub const TIME: Area = Area::new(8, 222, 196, 52);
    /// Back, play, on.
    pub const BUTTONS: [Area; 3] = [
        Area::new(8, 288, 60, 60),
        Area::new(68, 280, 76, 76),
        Area::new(144, 288, 60, 60),
    ];
    pub const LIST: Area = Area::new(46, 370, 120, 50);
}
/// The broad panel: a tile is one line, and a song stands beside its cover with the three icons
/// below it.
#[cfg(feature = "wide")]
mod place {
    use super::{Area, HALF};
    pub const TILE: i16 = 58;
    pub const TILE_ICON: (i16, i16) = (10, 13);
    pub const TILE_COUNT: (i16, i16, i16) = (108, 29, HALF - 108 - 10);
    pub const TILE_NAME: (i16, i16, i16) = (47, 29, 61);
    pub const COVER: Area = Area::new(8, 8, 130, 130);
    pub const SWITCHES: Area = Area::new(146, 80, 182, 58);
    pub const SWITCH: [Area; 3] = [
        Area::new(147, 80, 60, 58),
        Area::new(207, 80, 60, 58),
        Area::new(267, 80, 60, 58),
    ];
    pub const SONG: Area = Area::new(146, 8, 182, 66);
    pub const TIME: Area = Area::new(8, 154, 320, 52);
    pub const BUTTONS: [Area; 3] = [
        Area::new(44, 230, 64, 64),
        Area::new(128, 222, 80, 80),
        Area::new(228, 230, 64, 64),
    ];
    pub const LIST: Area = Area::new(88, 324, 160, 54);
}

/// Milliseconds as 1:08, from an hour on as 1:02:33.
struct Time(u32);

impl Display for Time {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let (minutes, seconds) = (self.0 / 60_000, self.0 / 1000 % 60);
        if minutes < 60 {
            write!(f, "{minutes}:{seconds:02}")
        } else {
            write!(f, "{}:{:02}:{seconds:02}", minutes / 60, minutes % 60)
        }
    }
}

/// The size of a file or of the storage: 8.5 MB, 212 MB, 1.2 GB.
struct Size(u64);

impl Display for Size {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        // In tenths of a megabyte; no band has more than a few gigabytes.
        let tenths = self.0.saturating_add(50_000) / 100_000;
        let tenths = u32::try_from(tenths).unwrap_or(u32::MAX);
        if tenths < 1000 {
            write!(f, "{}.{} MB", tenths / 10, tenths % 10)
        } else if tenths < 10_000 {
            write!(f, "{} MB", tenths / 10)
        } else {
            write!(f, "{}.{} GB", tenths / 10_000, tenths / 1000 % 10)
        }
    }
}

/// A fixed text, and the number of an error that has no text of its own.
struct Report(&'static str, Option<i32>);

impl Report {
    /// How many lines of [`TEXT`] it takes in small letters.
    fn lines(&self) -> i16 {
        // The band rounds each letter to whole pixels, so a line may hold a little less. In a
        // long line there are more of them.
        const ROOM: i16 = TEXT - TEXT / 8 * TEXT / 550;
        let (mut lines, mut x) = (1, 0);
        for byte in self.0.bytes() {
            let letter = match byte {
                0..=0x7f => 10,
                // The first byte of a Chinese character.
                0xc0.. => 20,
                _ => 0,
            };
            if x + letter > ROOM {
                (lines, x) = (lines + 1, 0);
            }
            x += letter;
        }
        lines
    }
}

impl Display for Report {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        f.write_str(self.0)?;
        if let Some(code) = self.1 {
            write!(f, " {code}")?;
        }
        Ok(())
    }
}

/// The start of a long name. A card shows no more than this.
fn short(name: &str) -> &str {
    let mut end = 48;
    while end < name.len() && !name.is_char_boundary(end) {
        end += 1;
    }
    name.get(..end).unwrap_or(name)
}

/// The note of a card, unless there is nothing to write.
fn note<'a>(text: &'a &str) -> Option<&'a dyn Display> {
    if text.is_empty() { None } else { Some(text) }
}

/// How much of `room` belongs to this part of the whole. Something is never nothing.
fn share(part: u32, whole: u32, room: i16) -> i16 {
    if part == 0 || whole == 0 {
        return 0;
    }
    // Hours of milliseconds times some pixels are more than 32 bits.
    let share = u64::from(part.min(whole)) * u64::from(room.unsigned_abs()) / u64::from(whole);
    (share as i16).max(1)
}

const fn order_name(order: Order) -> Word {
    match order {
        Order::InOrder => Word::InOrder,
        Order::RepeatAll => Word::RepeatAll,
        Order::RepeatOne => Word::RepeatOne,
        Order::Shuffle => Word::Shuffle,
    }
}

const fn order_icon(order: Order) -> Icon {
    match order {
        Order::InOrder => Icon::InOrder,
        Order::RepeatAll => Icon::RepeatAll,
        Order::RepeatOne => Icon::RepeatOne,
        Order::Shuffle => Icon::Shuffle,
    }
}

/// The colors of a card: itself and its rim, its title, the note below.
type Look = ((u32, u32), u32, u32);
const PLAIN: Look = ((CARD, 0), WHITE, GREY);
/// Can be set: what it is set to has the color of everything that is on.
const SETTING: Look = ((CARD, 0), WHITE, AMBER);
const PLAYS: Look = ((CARD_ON, BLUE), AMBER, GREY);
const DANGER: Look = ((CARD_RED, 0), RED, GREY);

/// Puts a page together from the top down.
struct Pen<'a> {
    scene: &'a mut Scene,
    view: &'a View<'a>,
    /// Where the next card starts.
    y: i16,
}

impl<'a> Pen<'a> {
    fn say(&self, word: Word) -> &'static str {
        let line = 2 * word as usize + usize::from(self.view.chinese);
        // Searching for a byte takes less code than searching for a character.
        let mut lines = WORDS.as_bytes().split(|byte| *byte == b'\n');
        core::str::from_utf8(lines.nth(line).unwrap_or(&[])).unwrap_or("")
    }

    /// One line of text: its left end, the height its middle is at, its width.
    fn text(
        &mut self,
        (x, middle, w): (i16, i16, i16),
        (size, h): (u8, i16),
        color: u32,
        align: Align,
        text: &dyn Display,
    ) {
        self.scene.text(
            Area::new(x, middle - h / 2, w, h),
            size,
            color,
            align,
            Overflow::Dots,
            format_args!("{text}"),
        );
    }

    /// A name that stands alone. One that is too long slides.
    fn headline(&mut self, (x, middle, w): (i16, i16, i16), size: (u8, i16), text: &str) {
        self.scene.text(
            Area::new(x, middle - size.1 / 2, w, size.1),
            size.0,
            WHITE,
            Align::Left,
            Overflow::Slide,
            format_args!("{text}"),
        );
    }

    fn icon(&mut self, area: Area, icon: Icon, action: u32) {
        let name = ICONS.get(icon as usize).map_or("", |icon| icon.name);
        let (mut path, mut len) = ([0; 128], 0);
        let bytes = self.view.assets.bytes().chain(*b"/").chain(name.bytes());
        for (to, from) in path.iter_mut().zip(bytes) {
            *to = from;
            len += 1;
        }
        let path = core::str::from_utf8(path.get(..len).unwrap_or(&[])).unwrap_or("");
        self.scene.image(area, path, action);
    }

    /// A card over the whole width: maybe an icon, a title, maybe a note below it.
    fn card(
        &mut self,
        (colors, title_color, note_color): Look,
        icon: Option<Icon>,
        title: &dyn Display,
        note: Option<&dyn Display>,
        action: Action,
    ) {
        let area = Area::new(SIDE, self.y, WIDE, 72);
        self.scene.framed(area, ROUND, colors, action.code());
        let x = if icon.is_some() { 58 } else { SIDE + 16 };
        let w = area.right() - 4 - x;
        let middle = area.y + if note.is_some() { 23 } else { 36 };
        self.text((x, middle, w), SONG, title_color, Align::Left, title);
        if let Some(note) = note {
            self.text((x, area.y + 52, w), SMALL, note_color, Align::Left, note);
        }
        if let Some(icon) = icon {
            self.icon(Area::new(SIDE + 9, area.y + 18, 36, 36), icon, NONE);
        }
        self.y += area.h + GAP;
    }

    /// A button with its text in the middle, which can be switched off.
    fn pill(&mut self, area: Area, title: &str, on: bool, action: Action) {
        self.colored_pill(area, CARD, title, on, action);
    }

    fn colored_pill(&mut self, area: Area, color: u32, title: &str, on: bool, action: Action) {
        let (title_color, action) = if on {
            (WHITE, action.code())
        } else {
            (DIM, NONE)
        };
        self.scene.rect(area, area.h / 2, color, action);
        if !title.is_empty() {
            let line = (area.x + 4, area.y + area.h / 2, area.w - 8);
            self.text(line, SONG, title_color, Align::Center, &title);
        }
    }

    /// Two of them side by side.
    fn pair(&mut self, buttons: [(&str, bool, Action); 2]) {
        for ((title, on, action), x) in buttons.into_iter().zip([SIDE, RIGHT]) {
            self.pill(Area::new(x, self.y, HALF, 60), title, on, action);
        }
        self.y += 60 + GAP;
    }

    /// A few lines of advice.
    fn hint(&mut self, color: u32, text: Report) {
        let area = Area::new(MARGIN, self.y, TEXT, text.lines() * SMALL.1);
        self.scene.text(
            area,
            SMALL.0,
            color,
            Align::Left,
            Overflow::Wrap,
            format_args!("{text}"),
        );
        self.y += area.h + 10;
    }

    /// Something to know, not to tap: a grey label above its value. Nobody sees the box under
    /// them, but it lets the device keep both as one picture.
    fn fact(&mut self, label: Word, value: &dyn Display) {
        let area = Area::new(0, self.y, WIDTH, 62);
        self.scene.rect(area, 0, BLACK, NONE);
        let (label, top, low) = (self.say(label), area.y + 14, area.y + 43);
        self.text((MARGIN, top, TEXT), SMALL, GREY, Align::Left, &label);
        self.text((MARGIN, low, TEXT), SONG, WHITE, Align::Left, value);
        self.y += area.h + 4;
    }

    fn connected(&self) -> bool {
        matches!(self.view.headphones, Headphones::Connected(_))
    }

    /// What the headphones are doing.
    fn state(&self) -> &'static str {
        self.say(match self.view.headphones {
            Headphones::BluetoothOff => Word::BluetoothOff,
            Headphones::Away(_) => Word::NotConnected,
            Headphones::Searching => Word::Searching,
            Headphones::Connecting(_) => Word::Connecting,
            Headphones::Connected(_) => Word::Connected,
            Headphones::Failed(_) => Word::Failed,
        })
    }

    /// The name of the headphones this is about, or the word for them.
    fn these(&self, word: Word) -> &'a str {
        match self.view.headphones {
            Headphones::Away(Some(name))
            | Headphones::Connecting(name)
            | Headphones::Connected(name)
            | Headphones::Failed(name)
                if !name.is_empty() =>
            {
                short(name)
            }
            _ => self.say(word),
        }
    }

    fn headphones_icon(&self) -> Icon {
        if self.connected() {
            Icon::Headphones
        } else {
            Icon::HeadphonesOff
        }
    }

    /// The way to the headphones, with what they are doing.
    fn headphones_card(&mut self) {
        let (name, state) = (self.these(Word::Bluetooth), self.state());
        let look = if self.connected() { SETTING } else { PLAIN };
        let icon = Some(self.headphones_icon());
        let open = Action::Open(Page::Headphones);
        self.card(look, icon, &name, Some(&state), open);
    }

    /// A song that cannot be read has no title.
    fn title(&self, song: SongText<'a>) -> &'a str {
        if song.title.is_empty() {
            self.say(Word::CannotRead)
        } else {
            song.title
        }
    }

    /// A number of songs and the word after it.
    fn songs(&self, count: u16) -> (u32, &'static str) {
        let word = if count == 1 {
            Word::OneSong
        } else {
            Word::ManySongs
        };
        (count.into(), self.say(word))
    }

    /// What went wrong, in few words or with advice.
    fn report(&self, notice: Notice, advice: bool) -> Report {
        let (few, more, code) = match notice {
            Notice::OtherPlayer => (Word::Restart, Word::RestartAdvice, None),
            Notice::CannotReadSong => (Word::CannotRead, Word::CannotRead, None),
            Notice::NoCommonFormat => (Word::Unfit, Word::UnfitAdvice, None),
            Notice::NoAnswer => (Word::NoAnswer, Word::NoAnswerAdvice, None),
            Notice::Busy => (Word::Busy, Word::BusyAdvice, None),
            Notice::Code(code) => (Word::Error, Word::Error, Some(code)),
        };
        Report(self.say(if advice { more } else { few }), code)
    }

    /// What needs attention right now: in few words, in which color, and whether the page of
    /// the headphones helps. `None` while all is well.
    fn trouble(&self) -> Option<(Report, u32, bool)> {
        if let Some(notice) = self.view.notice {
            let helps = notice != Notice::CannotReadSong;
            Some((self.report(notice, false), CORAL, helps))
        } else if self.connected() {
            None
        } else {
            Some((Report(self.state(), None), AMBER, true))
        }
    }

    fn plays(&self) -> bool {
        matches!(self.view.playback, Playback::Starting | Playback::Playing)
    }

    /// The way in: what plays, the playlists, all songs, and at the end everything else.
    fn library(&mut self) {
        let view = self.view;
        if view.song_count != 0 {
            self.strip();
            self.tiles();
            self.songs_of_list();
        } else if let Some(notice @ (Notice::OtherPlayer | Notice::Code(_))) = view.notice {
            // A player that could not start does not even know about songs.
            let report = self.report(notice, true);
            self.hint(CORAL, report);
        } else {
            self.headline((MARGIN, self.y + 17, TEXT), NORMAL, self.say(Word::NoSongs));
            self.y += 38;
            let how = Report(self.say(Word::AddSongs), None);
            self.hint(GREY, how);
        }
        self.headphones_card();
        let (info, version) = (self.say(Word::Info), self.say(Word::Version));
        let version = format_args!("{version} {}", view.version);
        let open = Action::Open(Page::Info);
        self.card(PLAIN, Some(Icon::Info), &info, Some(&version), open);
        self.scene.end_at(self.y + END);
    }

    /// The current song: a button that plays or pauses, and the way to the player.
    fn strip(&mut self) {
        let (view, y) = (self.view, self.y);
        let round = Area::new(SIDE, y + 6, 56, 56);
        self.scene.rect(round, 28, AMBER, Action::Toggle.code());
        let icon = if self.plays() {
            Icon::PauseSmall
        } else {
            Icon::PlaySmall
        };
        self.icon(round, icon, NONE);
        let card = Area::new(68, y, WIDTH - SIDE - 68, 68);
        let player = Action::Open(Page::Player).code();
        self.scene.rect(card, ROUND, CARD, player);
        let w = card.w - 11;
        let (high, low) = ((79, y + 21, w), (79, y + 48, w));
        let Some(song) = view.song else {
            let (all, (count, songs)) = (self.say(Word::PlayAll), self.songs(view.song_count));
            self.text(high, SONG, WHITE, Align::Left, &all);
            let count = format_args!("{count} {songs}");
            self.text(low, SMALL, GREY, Align::Left, &count);
            self.y += card.h + GAP;
            return;
        };
        let title = short(self.title(song));
        self.text(high, SONG, WHITE, Align::Left, &title);
        match (self.trouble(), view.headphones) {
            // The usual words have no room here.
            (Some((_, color, _)), Headphones::Away(_)) if view.notice.is_none() => {
                let none = self.say(Word::NoDevice);
                self.text(low, SMALL, color, Align::Left, &none);
            }
            (Some((_, color, _)), Headphones::Failed(_)) if view.notice.is_none() => {
                let failed = self.say(Word::NoContact);
                self.text(low, SMALL, color, Align::Left, &failed);
            }
            (Some((text, color, _)), _) => self.text(low, SMALL, color, Align::Left, &text),
            (None, _) => self.text(low, SMALL, GREY, Align::Left, &short(song.artist)),
        }
        self.y += card.h + GAP;
    }

    /// The playlists, two and two. The one that plays has a rim.
    fn tiles(&mut self) {
        let icons = [Icon::Heart, Icon::List1, Icon::List2, Icon::List3];
        let tiles = self.view.playlists.iter().zip(icons).zip(TILES);
        let top = self.y;
        for (number, ((list, icon), color)) in (0_u8..).zip(tiles) {
            let x = if number % 2 == 0 { SIDE } else { RIGHT };
            let y = top + i16::from(number / 2) * (place::TILE + GAP);
            let area = Area::new(x, y, HALF, place::TILE);
            let plays = self.view.queue == Source::Playlist(number);
            let colors = (color, if plays { BLUE } else { 0 });
            self.scene
                .framed(area, ROUND, colors, Action::Show(number).code());
            let (count, name) = (list.count, self.say(list_name(number)));
            let at = |(left, middle, w)| (x + left, y + middle, w);
            self.text(at(place::TILE_COUNT), SMALL, WHITE, Align::Right, &count);
            self.text(at(place::TILE_NAME), SMALL, WHITE, Align::Left, &name);
            let (left, down) = place::TILE_ICON;
            self.icon(Area::new(x + left, y + down, 32, 32), icon, NONE);
        }
        self.y = top + 2 * (place::TILE + GAP);
    }

    /// One playlist.
    fn list(&mut self) {
        self.songs_of_list();
        self.scene.end_at(self.y + END);
    }

    /// The open list: how many songs, its play order, and the songs, some at a time.
    fn songs_of_list(&mut self) {
        let (view, y) = (self.view, self.y);
        self.scene.set_mark(y - GAP);
        // Nobody sees the box; it holds both lines together, as in `fact`.
        self.scene.rect(Area::new(0, y, 142, 62), 0, BLACK, NONE);
        let (count, songs) = self.songs(view.list_count);
        let count = format_args!("{count} {songs}");
        self.text((MARGIN, y + 18, 124), SONG, WHITE, Align::Left, &count);
        let order = self.say(order_name(view.list_order));
        self.text((MARGIN, y + 46, 124), SMALL, GREY, Align::Left, &order);
        let button = Area::new(WIDTH - SIDE - 60, y + 3, 60, 56);
        self.scene.rect(button, 28, CARD, Action::ListOrder.code());
        self.icon(button, order_icon(view.list_order), NONE);
        self.y += 62 + GAP;
        if view.list_count == 0 {
            let how = match view.source {
                Source::Local => Word::AddSongs,
                Source::Playlist(0) => Word::EmptyLiked,
                Source::Playlist(_) => Word::EmptyList,
            };
            let how = Report(self.say(how), None);
            self.hint(GREY, how);
            return;
        }
        // With a single part there is nothing to turn.
        let parts = view.list_count > LIST_SONGS as u16;
        if parts {
            self.pager();
        }
        let mut number = view.first;
        for song in view.list.iter().take(LIST_SONGS) {
            let look = if view.current == Some(number) {
                PLAYS
            } else {
                PLAIN
            };
            let (title, artist) = (short(self.title(*song)), short(song.artist));
            self.card(look, None, &title, note(&artist), Action::Play(number));
            number = number.saturating_add(1);
        }
        if parts {
            self.pager();
        }
    }

    /// Turns the list: back, where it is, on. What leads nowhere stays in its place, but dark.
    fn pager(&mut self) {
        let (view, y, shown) = (self.view, self.y, LIST_SONGS as u16);
        let before = view.first.saturating_sub(shown);
        let after = view.first.saturating_add(shown);
        let left = (SIDE, [Icon::LeftOff, Icon::Left], view.first > 0, before);
        let more = after < view.list_count;
        let right = (
            WIDTH - SIDE - 60,
            [Icon::RightOff, Icon::Right],
            more,
            after,
        );
        for (x, icons, on, to) in [left, right] {
            let area = Area::new(x, y, 60, 52);
            let action = if on { Action::Turn(to).code() } else { NONE };
            self.scene.rect(area, 26, CARD, action);
            self.icon(area, icons[usize::from(on)], NONE);
        }
        let (here, all) = (view.first / shown + 1, view.list_count.div_ceil(shown));
        let text = format_args!("{here}/{all}");
        let line = (SIDE + 62, y + 26, WIDE - 2 * 62);
        self.text(line, SMALL, GREY, Align::Center, &text);
        self.y += 52 + GAP;
    }

    /// Everything on this page is in sight at once.
    fn player(&mut self) {
        let view = self.view;
        // To what can be done with the song.
        let details = match view.song {
            Some(_) => Action::Open(Page::Song).code(),
            None => NONE,
        };
        self.cover(details);
        self.switches();
        self.now(details);

        // Black on black: the scale and the times are one button.
        let time = Action::Open(Page::Time).code();
        let area = place::TIME;
        self.scene.rect(area, 16, BLACK, time);
        let (position, length) = (view.position_ms / 1000, view.length_ms / 1000);
        let track = Area::new(INSET, area.y + 10, INNER, 6);
        self.scene.rect(track, 3, TRACK, NONE);
        let (mut done, mut knob) = (track, Area::new(0, area.y + 6, 14, 14));
        done.w = share(position, length, track.w).max(track.h);
        knob.x = track.x + share(position, length, track.w - knob.w);
        self.scene.rect(done, 3, AMBER, NONE);
        self.scene.rect(knob, 7, WHITE, NONE);
        let (position, length) = (Time(view.position_ms), Time(view.length_ms));
        let (half, low) = (INNER / 2, area.y + 37);
        self.text((INSET, low, half), SMALL, WHITE, Align::Left, &position);
        let right = (INSET + half, low, half);
        self.text(right, SMALL, GREY, Align::Right, &length);

        let [left, round, right] = place::BUTTONS;
        self.icon(left, Icon::Previous, Action::Previous.code());
        self.scene
            .rect(round, round.h / 2, AMBER, Action::Toggle.code());
        let play = if self.plays() {
            Icon::Pause
        } else {
            Icon::Play
        };
        self.icon(round, play, NONE);
        self.icon(right, Icon::Next, Action::Next.code());
        // The list that plays, by its name and in its color, and the way to it.
        let (name, color, open) = match view.queue {
            Source::Local => (Word::Library, CARD, Action::Open(Page::Library)),
            Source::Playlist(list) => (
                list_name(list),
                TILES.get(usize::from(list)).copied().unwrap_or(CARD),
                Action::Show(list),
            ),
        };
        self.colored_pill(place::LIST, color, self.say(name), true, open);
    }

    /// The song's cover on the left. Both items are always there: then the ones after them
    /// keep their places, and the device keeps their widgets.
    fn cover(&mut self, details: u32) {
        let area = place::COVER;
        let card = if self.view.cover.is_some() {
            BLACK
        } else {
            CARD
        };
        self.scene.rect(area, 22, card, NONE);
        match self.view.cover {
            Some(path) => self.scene.image(area, path, details),
            None => self.icon(area, Icon::Note, details),
        }
    }

    /// Like, play order and sound beside the cover.
    fn switches(&mut self) {
        let view = self.view;
        self.scene.rect(place::SWITCHES, 29, CARD, NONE);
        let (heart, like) = match view.song {
            None => (Icon::HeartOff, NONE),
            Some(_) if view.playlists[0].holds => (Icon::Heart, Action::Remove(0).code()),
            Some(_) => (Icon::HeartOff, Action::Add(0).code()),
        };
        let sound = Action::Open(Page::Sound).code();
        let switches = [
            (heart, like),
            (order_icon(view.order), Action::Order.code()),
            (self.headphones_icon(), sound),
        ];
        for (area, (icon, action)) in place::SWITCH.into_iter().zip(switches) {
            self.icon(area, icon, action);
        }
    }

    /// Title and artist. If the headphones need attention, that takes the artist's place, and a
    /// tap leads to them.
    fn now(&mut self, details: u32) {
        let (view, trouble) = (self.view, self.trouble());
        let (card, action) = match &trouble {
            Some((_, _, true)) => (CARD, Action::Open(Page::Headphones).code()),
            _ => (BLACK, details),
        };
        let area = place::SONG;
        self.scene.rect(area, 20, card, action);
        let (x, w) = (area.x + INSET - SIDE, area.w - 2 * (INSET - SIDE));
        let (high, low) = ((x, area.y + 18, w), (x, area.y + 48, w));
        if let Some(song) = view.song {
            self.headline(high, NORMAL, self.title(song));
        } else {
            let (count, songs) = self.songs(view.song_count);
            let count = format_args!("{count} {songs}");
            self.text(high, NORMAL, WHITE, Align::Left, &count);
        }
        let artist = view.song.map_or("", |song| song.artist);
        match trouble {
            // The icon alone may not tell everybody what was chosen.
            _ if view.order_is_new => {
                let order = self.say(order_name(view.order));
                self.text(low, SMALL, AMBER, Align::Left, &order);
            }
            Some((text, color, _)) => self.text(low, SMALL, color, Align::Left, &text),
            None => self.text(low, SMALL, GREY, Align::Left, &artist),
        }
    }

    /// The current song and what can be done with it.
    fn song(&mut self) {
        let view = self.view;
        let Some(song) = view.song else {
            let none = Report(self.say(Word::NoSong), None);
            self.hint(GREY, none);
            return;
        };
        self.headline((MARGIN, 20, TEXT), NORMAL, self.title(song));
        self.text((MARGIN, 50, TEXT), SMALL, GREY, Align::Left, &song.artist);
        let size = format_args!("{}, {}", Size(view.song_bytes.into()), Time(view.length_ms));
        self.text((MARGIN, 78, TEXT), SMALL, GREY, Align::Left, &size);
        let lists = self.say(Word::InLists);
        self.text((MARGIN, 114, TEXT), SMALL, AMBER, Align::Left, &lists);
        self.y = 132;
        for (number, (list, color)) in (0_u8..).zip(view.playlists.iter().zip(TILES)) {
            let (color, mark, action) = if list.holds {
                (color, Icon::On, Action::Remove(number))
            } else {
                (CARD, Icon::Off, Action::Add(number))
            };
            let area = Area::new(SIDE, self.y, WIDE, 54);
            self.scene.rect(area, ROUND, color, action.code());
            let line = (SIDE + 16, self.y + 27, WIDE - 72);
            let name = self.say(list_name(number));
            self.text(line, SONG, WHITE, Align::Left, &name);
            let right = area.right() - 12 - 32;
            self.icon(Area::new(right, self.y + 11, 32, 32), mark, NONE);
            self.y += area.h + GAP;
        }
        self.y += 10;
        let (title, note) = if view.deleting {
            (Word::TapAgain, Word::ForGood)
        } else {
            (Word::Delete, Word::FromBand)
        };
        let (title, note) = (self.say(title), self.say(note));
        self.card(DANGER, None, &title, Some(&note), Action::Delete);
        self.scene.end_at(self.y + END);
    }

    /// Where the song is, and when the music ends.
    fn time(&mut self) {
        let view = self.view;
        let (position, length) = (view.position_ms, view.length_ms);
        let big = (MARGIN, 30, TEXT);
        self.text(big, BIG, WHITE, Align::Left, &Time(position));
        let (left, word) = (Time(length.saturating_sub(position)), self.say(Word::Left));
        let line = (MARGIN, 70, TEXT);
        if view.chinese {
            let left = format_args!("{word} {left}");
            self.text(line, SMALL, GREY, Align::Left, &left);
        } else {
            let left = format_args!("{left} {word}");
            self.text(line, SMALL, GREY, Align::Left, &left);
        }
        // A scale like on a tape deck.
        const LINES: i16 = INNER / 8;
        let done = share(position / 1000, length / 1000, LINES);
        for number in 0..LINES {
            let color = if number < done { AMBER } else { TRACK };
            let high = if number % 7 == 0 { 32 } else { 22 };
            let area = Area::new(INSET + 1 + number * 8, 122 - high, 5, high);
            self.scene.rect(area, 2, color, NONE);
        }
        let on = view.playback != Playback::Stopped;
        self.y = 138;
        self.pair([
            (self.say(Word::Back10), on, Action::Back10),
            (self.say(Word::Forward10), on, Action::Forward10),
        ]);
        let (title, unit) = (self.say(Word::SleepTimer), self.say(Word::Minutes));
        match view.sleep_minutes {
            None => {
                let (moon, off) = (Some(Icon::MoonOff), self.say(Word::Off));
                self.card(PLAIN, moon, &title, Some(&off), Action::Sleep);
            }
            Some(minutes) => {
                let minutes = format_args!("{} {unit}", u32::from(minutes));
                let moon = Some(Icon::Moon);
                self.card(SETTING, moon, &title, Some(&minutes), Action::Sleep);
            }
        }
        let stop = Area::new(SIDE, self.y, WIDE, 56);
        self.pill(stop, self.say(Word::Stop), on, Action::Stop);
    }

    fn sound(&mut self) {
        let view = self.view;
        let volume = view.volume.filter(|_| self.connected()).map(u32::from);
        let unknown = volume.is_none() && self.connected();
        let what = match volume {
            Some(_) => self.say(Word::Volume),
            None if unknown => self.say(Word::VolumeUnknown),
            None => self.state(),
        };
        self.text((MARGIN, 14, TEXT), SMALL, GREY, Align::Left, &what);
        let big = (MARGIN, 54, 120);
        match volume {
            Some(percent) => {
                let percent = format_args!("{percent}%");
                self.text(big, BIG, WHITE, Align::Left, &percent);
            }
            None => self.text(big, BIG, DIM, Align::Left, &"--"),
        }
        // A staircase; its last steps are the loud ones.
        const STEPS: i16 = 10;
        const STEP: i16 = (INNER + 4) / STEPS;
        let level = share(volume.unwrap_or(0), 100, STEPS);
        for step in 0..STEPS {
            let color = match step {
                _ if step >= level => TRACK,
                8.. => CORAL,
                _ => AMBER,
            };
            let high = 10 + 5 * step;
            let area = Area::new(INSET + step * STEP, 138 - high, STEP - 4, high);
            self.scene.rect(area, 4, color, NONE);
        }
        let quieter = volume.is_some_and(|percent| percent > 0);
        let louder = volume.is_some_and(|percent| percent < 100);
        self.y = 150;
        let middle = self.y + 30;
        self.pair([("", quieter, Action::Quieter), ("", louder, Action::Louder)]);
        // The signs are drawn: the font's minus is much shorter than its plus.
        let (minus, plus) = (SIDE + HALF / 2, RIGHT + HALF / 2);
        for (area, on) in [
            (Area::new(minus - 12, middle - 2, 24, 4), quieter),
            (Area::new(plus - 12, middle - 2, 24, 4), louder),
            (Area::new(plus - 2, middle - 12, 4, 24), louder),
        ] {
            let color = if on { WHITE } else { DIM };
            self.scene.rect(area, 2, color, NONE);
        }
        if unknown {
            let advice = Report(self.say(Word::VolumeAdvice), None);
            self.hint(GREY, advice);
        }
        self.headphones_card();
        self.settings();
        self.scene.end_at(self.y + END);
    }

    /// How the music is sent.
    fn settings(&mut self) {
        let view = self.view;
        let level = self.say(match view.quality {
            53 => Word::Best,
            39 => Word::Good,
            _ => Word::Steady,
        });
        let (title, quality) = (self.say(Word::Quality), u32::from(view.quality));
        let quality = format_args!("{level} ({quality})");
        self.card(SETTING, None, &title, Some(&quality), Action::Quality);
        // Both sides agree on it when they connect.
        let later = view.agreed.is_some_and(|(_, used)| used != view.joint);
        let joint = self.say(match (view.joint, later) {
            (true, false) => Word::On,
            (false, false) => Word::Off,
            (true, true) => Word::OnLater,
            (false, true) => Word::OffLater,
        });
        let title = self.say(Word::JointStereo);
        self.card(SETTING, None, &title, Some(&joint), Action::Joint);
        let tenths = view.reserve_ms.saturating_add(50) / 100;
        let (whole, tenth, unit) = (tenths / 10, tenths % 10, self.say(Word::Seconds));
        let title = self.say(Word::Reserve);
        if tenth == 0 {
            let reserve = format_args!("{whole} {unit}");
            self.card(SETTING, None, &title, Some(&reserve), Action::Reserve);
        } else {
            let reserve = format_args!("{whole}.{tenth} {unit}");
            self.card(SETTING, None, &title, Some(&reserve), Action::Reserve);
        }
        // They broke down with half a second.
        let warning = Report(self.say(Word::NotForAirPods), None);
        self.hint(GREY, warning);
    }

    fn headphones(&mut self) {
        let view = self.view;
        let round = Area::new(SIDE, self.y, 52, 52);
        self.scene.rect(round, 26, CARD, NONE);
        self.icon(round, self.headphones_icon(), NONE);
        let (x, w) = (66, WIDTH - 4 - 66);
        // The panel is narrower up there.
        self.headline((x, round.y + 13, w - 4), SONG, self.these(Word::Bluetooth));
        let color = if self.connected() { AMBER } else { GREY };
        let (state, line) = (self.state(), (x, round.y + 41, w));
        self.text(line, SMALL, color, Align::Left, &state);
        self.y += round.h + 12;
        if let Some(notice) = view.notice {
            let report = self.report(notice, true);
            self.hint(CORAL, report);
        }
        const SEARCH: (Word, Action) = (Word::Search, Action::Search);
        const RECONNECT: (Word, Action) = (Word::Reconnect, Action::Reconnect);
        let buttons: &[_] = match view.headphones {
            Headphones::Connected(_) => &[(Word::Disconnect, Action::Disconnect)],
            Headphones::Connecting(_) => &[(Word::Cancel, Action::Disconnect)],
            Headphones::Searching => &[(Word::StopSearch, Action::StopSearch)],
            Headphones::Away(Some(_)) => &[RECONNECT, SEARCH],
            Headphones::Failed(_) => &[RECONNECT, (Word::PairAgain, Action::PairAgain), SEARCH],
            Headphones::Away(None) | Headphones::BluetoothOff => &[SEARCH],
        };
        for (word, action) in buttons {
            let area = Area::new(SIDE, self.y, WIDE, 56);
            self.pill(area, self.say(*word), true, *action);
            self.y += area.h + GAP;
        }
        if !matches!(
            view.headphones,
            Headphones::Connected(_) | Headphones::Connecting(_)
        ) {
            for device in view.devices.iter().take(16) {
                let signal = format_args!("{} {} dBm", self.say(Word::Signal), device.signal);
                let signal = (device.signal < 0).then_some(&signal as &dyn Display);
                let name = match device.name {
                    "" => self.say(Word::Bluetooth),
                    name => short(name),
                };
                self.card(PLAIN, None, &name, signal, Action::Device(device.key));
            }
            let advice = self.say(match view.headphones {
                Headphones::BluetoothOff => Word::TurnOn,
                _ => Word::PairingMode,
            });
            self.hint(GREY, Report(advice, None));
        }
        self.scene.end_at(self.y + END);
    }

    fn info(&mut self) {
        let view = self.view;
        self.fact(Word::Version, &view.version);
        let area = Area::new(0, self.y, WIDTH, 84);
        self.scene.rect(area, 0, BLACK, NONE);
        let label = self.say(Word::Code);
        let top = (MARGIN, area.y + 14, TEXT);
        self.text(top, SMALL, GREY, Align::Left, &label);
        for (line, y) in SOURCE.iter().zip([area.y + 41, area.y + 67]) {
            self.text((MARGIN, y, TEXT), SMALL, WHITE, Align::Left, line);
        }
        self.y += area.h + 4;
        self.fact(Word::SongStorage, &Size(view.songs_bytes));
        match view.free_bytes {
            Some(free) => self.fact(Word::FreeStorage, &Size(free)),
            None => self.fact(Word::FreeStorage, &"--"),
        }
        if let Some((quality, joint)) = view.agreed {
            let mode = self.say(if joint { Word::Joint } else { Word::Separate });
            let quality = u32::from(quality);
            self.fact(Word::InUse, &format_args!("{quality} {mode}"));
        }
        if let Some(allowed) = view.allowed {
            self.fact(Word::Allowed, &allowed);
        }
        if view.playback == Playback::Playing {
            self.stream();
        } else {
            let more = Report(self.say(Word::MoreWhilePlaying), None);
            self.hint(GREY, more);
        }
        let (title, note) = if view.forget == Forget::Asked {
            (Word::TapAgain, Word::ForGood)
        } else {
            (Word::Forget, Word::Everything)
        };
        let (title, note) = (self.say(title), self.say(note));
        self.card(DANGER, None, &title, Some(&note), Action::Forget);
        self.scene.end_at(self.y + END);
    }

    /// How the music gets to the headphones.
    fn stream(&mut self) {
        let view = self.view;
        if view.reserve_ms != 0 {
            let now = view.reserve_now_ms;
            match view.reserve_lowest_ms {
                Some(least) => {
                    self.fact(Word::ReserveNow, &format_args!("{now} / {least} ms"));
                }
                None => self.fact(Word::ReserveNow, &format_args!("{now} ms")),
            }
        }
        match view.radio_pause_ms {
            Some(pause) => self.fact(Word::RadioPause, &format_args!("{pause} ms")),
            None => self.fact(Word::RadioPause, &"--"),
        }
        self.fact(Word::Gaps, &view.gaps);
        self.fact(Word::Delay, &format_args!("{} ms", view.late_ms));
        self.fact(Word::Restarts, &view.restarts);
        self.fact(Word::StorageBusy, &format_args!("{} ms", view.busy_ms));
        if !view.touch_guarded {
            self.fact(Word::TouchesHeld, &"--");
            self.fact(Word::TouchWait, &"--");
            return;
        }
        self.fact(Word::TouchesHeld, &view.touches_held);
        let (ms, ended) = (view.touch_wait_ms, view.touch_waits_ended);
        if ended == 0 {
            self.fact(Word::TouchWait, &format_args!("{ms} ms"));
        } else {
            let who = char::from(view.touch_who);
            self.fact(Word::TouchWait, &format_args!("{ms} ms ({ended}{who})"));
        }
    }
}
