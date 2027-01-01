//! Draws the pages of the player as SVG files, to look at on a PC:
//!
//! `cargo run --example preview -- <folder>`
//!
//! `pages.svg` shows the most important screens side by side, the other files
//! show one page each in every state. They look right with MiSans or Microsoft
//! YaHei installed; `ffmpeg -i pages.svg pages.png` makes a PNG of one.
//!
//! The states and the letter widths in here are also what `tests/screens.rs`
//! checks. All names of songs, artists and devices are made up.

use std::fmt::Write as _;

use band_player_core::icons::{HEAD, ICONS, ROW};
use band_player_core::lists::Source;
use band_player_core::player::Order;
use band_player_core::scene::{
    Align, Area, CORNER, HEIGHT, Item, Overflow, RIM, Scene, TOP, WIDTH,
};
use band_player_core::screens::{
    Device, Forget, Headphones, LIST_SONGS, Notice, Page, Playback, Playlist, SongText, View, draw,
};

pub const PAGES: [Page; 8] = [
    Page::Library,
    Page::Player,
    Page::Song,
    Page::Time,
    Page::Sound,
    Page::Headphones,
    Page::List,
    Page::Info,
];

pub const ASSETS: &str = "/data/icons";
const COVER: &str = "/data/songs/c001.bin";

const SONGS: [(&str, &str); 12] = [
    ("Paper Lighthouse", "Mira Vantongeren"),
    ("Nine Tin Birds", "The Quiet Engines"),
    ("Glass Orchard", "Oda Fenn"),
    ("纸灯塔", "云上信箱"),
    ("Slow Harbour", "Pell & Marrow"),
    ("Illicit Little Lilypads", "Tilli Iljin"),
    ("第七站的雨", "旧城电台"),
    ("Kettle Weather", "Juno Brask"),
    ("MMXXVI", "WWMWM"),
    ("风筝修理铺的漫长下午", "小满与她的朋友们"),
    ("Up", "Ro"),
    ("Salt Maps", "Ivo Lantz"),
];

/// How many songs each playlist has, and whether it holds the current song.
const fn lists(songs: [(u16, bool); 4]) -> [Playlist; 4] {
    let mut lists = [Playlist {
        count: 0,
        holds: false,
    }; 4];
    let mut at = 0;
    while at < 4 {
        (lists[at].count, lists[at].holds) = songs[at];
        at += 1;
    }
    lists
}

const LONG: SongText = SongText {
    title: "The Very Long Road Back From The Lighthouse At The End Of The Map (Live At The Harbour, Part 2)",
    artist: "The Quiet Engines, Mira Vantongeren & The Extraordinary Paper Orchestra Of Nine Tin Birds",
};

const DEVICES: [Device; 6] = [
    device("AirPods Pro", 0x5c3a1f, -48),
    device("Moss Buds 3", 0x000001, -61),
    device("小米耳机 Air", 0xffffff, -77),
    device("Living Room Speaker With A Long Name", 0x123456, -101),
    device("", 0x00ff00, 0),
    device("MW-8080 Studio", 0xabcdef, i8::MIN),
];

const fn device(name: &'static str, key: u32, signal: i8) -> Device<'static> {
    Device { name, key, signal }
}

/// Part of a made-up library, from song number `first` on.
fn list(first: u16, count: u16) -> &'static [SongText<'static>] {
    let songs: Vec<_> = (first..count)
        .take(LIST_SONGS)
        .map(|song| SONGS[usize::from(song) % SONGS.len()])
        .map(|(title, artist)| SongText { title, artist })
        .collect();
    songs.leak()
}

/// A song plays on connected headphones.
fn playing(chinese: bool) -> View<'static> {
    let number = if chinese { 3 } else { 0 };
    View {
        chinese,
        assets: ASSETS,
        song: Some(list(number, 27)[0]),
        cover: Some(COVER),
        song_bytes: 11_640_000,
        deleting: false,
        playlists: lists([(5, true), (12, false), (1, true), (0, false)]),
        playback: Playback::Playing,
        position_ms: 68_400,
        length_ms: 291_000,
        headphones: Headphones::Connected("AirPods Pro"),
        devices: &[],
        volume: Some(50),
        order: Order::InOrder,
        order_is_new: false,
        queue: Source::Local,
        sleep_minutes: None,
        song_count: 27,
        source: Source::Local,
        list_order: Order::InOrder,
        list_count: 27,
        first: 0,
        list: list(0, 27),
        current: Some(number),
        songs_bytes: 212_400_000,
        free_bytes: Some(78_900_000),
        quality: 39,
        joint: false,
        agreed: Some((39, false)),
        allowed: Some(53),
        reserve_ms: 1_000,
        reserve_now_ms: 1_004,
        reserve_lowest_ms: Some(912),
        radio_pause_ms: Some(29),
        gaps: 0,
        late_ms: 4,
        restarts: 0,
        busy_ms: 0,
        touch_guarded: true,
        touches_held: 0,
        touch_waits_ended: 0,
        touch_who: 0,
        touch_wait_ms: 1,
        notice: None,
        forget: Forget::Offered,
        version: "1.0.0",
    }
}

/// Every state worth a look, with a name.
pub fn states(chinese: bool) -> Vec<(&'static str, View<'static>)> {
    let playing = playing(chinese);
    let away = View {
        playback: Playback::Paused,
        headphones: Headphones::Away(Some("AirPods Pro")),
        volume: None,
        agreed: None,
        allowed: None,
        ..playing
    };
    let empty = View {
        song: None,
        cover: None,
        playback: Playback::Stopped,
        position_ms: 0,
        length_ms: 0,
        song_bytes: 0,
        song_count: 0,
        playlists: lists([(0, false); 4]),
        list_count: 0,
        list: &[],
        current: None,
        songs_bytes: 0,
        ..playing
    };
    let nobody = View {
        headphones: Headphones::Away(None),
        volume: None,
        agreed: None,
        allowed: None,
        ..empty
    };
    let notice = |notice| View {
        notice: Some(notice),
        ..playing
    };
    let failed = |notice| View {
        headphones: Headphones::Failed("AirPods Pro"),
        notice: Some(notice),
        ..away
    };
    vec![
        ("playing", playing),
        (
            "paused",
            View {
                playback: Playback::Paused,
                order: Order::Shuffle,
                ..playing
            },
        ),
        (
            "starting",
            View {
                playback: Playback::Starting,
                position_ms: 0,
                volume: None,
                order: Order::RepeatOne,
                ..playing
            },
        ),
        ("no songs", empty),
        ("no songs, no headphones", nobody),
        (
            "another player",
            View {
                notice: Some(Notice::OtherPlayer),
                ..nobody
            },
        ),
        (
            "no song chosen",
            View {
                song_count: 27,
                list_count: 27,
                list: list(0, 27),
                free_bytes: None,
                ..empty
            },
        ),
        (
            "Chinese title",
            View {
                song: Some(list(9, 27)[0]),
                current: Some(9),
                ..playing
            },
        ),
        (
            "one song",
            View {
                song_count: 1,
                list_count: 1,
                list: list(0, 1),
                current: Some(0),
                ..playing
            },
        ),
        ("not connected", away),
        (
            "bluetooth off",
            View {
                headphones: Headphones::BluetoothOff,
                ..away
            },
        ),
        (
            "searching, 0 found",
            View {
                headphones: Headphones::Searching,
                ..away
            },
        ),
        (
            "searching, 6 found",
            View {
                headphones: Headphones::Searching,
                devices: &DEVICES,
                ..away
            },
        ),
        (
            "connecting",
            View {
                playback: Playback::Starting,
                headphones: Headphones::Connecting("AirPods Pro"),
                ..away
            },
        ),
        ("no answer", failed(Notice::NoAnswer)),
        (
            "not compatible",
            View {
                headphones: Headphones::Failed("Living Room Speaker With A Long Name"),
                devices: &DEVICES[..2],
                ..failed(Notice::NoCommonFormat)
            },
        ),
        ("busy", failed(Notice::Busy)),
        ("error", notice(Notice::Code(-1303))),
        ("cannot read", notice(Notice::CannotReadSong)),
        ("restart", notice(Notice::OtherPlayer)),
        (
            "long names",
            View {
                song: Some(LONG),
                headphones: Headphones::Connected("Living Room Speaker With A Long Name"),
                list: &[LONG; LIST_SONGS],
                song_count: 400,
                list_count: 400,
                first: 104,
                current: Some(111),
                song_bytes: 16_777_215,
                songs_bytes: 5_300_000_000,
                free_bytes: Some(1_250_000_000),
                cover: None,
                ..playing
            },
        ),
        (
            "volume unknown",
            View {
                volume: None,
                quality: 53,
                joint: true,
                agreed: Some((53, true)),
                reserve_ms: 500,
                reserve_now_ms: 377,
                reserve_lowest_ms: Some(0),
                radio_pause_ms: Some(1_481),
                gaps: 12,
                late_ms: 193,
                restarts: 7,
                busy_ms: 1034,
                touches_held: 31,
                touch_waits_ended: 12,
                touch_who: b'S',
                touch_wait_ms: 41,
                ..playing
            },
        ),
        (
            "0%",
            View {
                position_ms: 0,
                volume: Some(0),
                order: Order::RepeatAll,
                sleep_minutes: Some(1),
                quality: 31,
                agreed: Some((31, false)),
                reserve_ms: 80,
                reserve_now_ms: 87,
                reserve_lowest_ms: None,
                ..playing
            },
        ),
        (
            "100%",
            View {
                position_ms: 291_000,
                volume: Some(100),
                sleep_minutes: Some(90),
                quality: 53,
                agreed: Some((53, false)),
                ..playing
            },
        ),
        (
            "over an hour",
            View {
                position_ms: 3_753_000,
                length_ms: 5_467_000,
                ..playing
            },
        ),
        (
            "500 songs, middle",
            View {
                song_count: 500,
                list_count: 500,
                first: 240,
                list: list(240, 500),
                current: Some(241),
                ..playing
            },
        ),
        (
            "500 songs, end",
            View {
                song_count: 500,
                list_count: 500,
                first: 496,
                list: list(496, 500),
                current: Some(499),
                ..playing
            },
        ),
        (
            "playlist",
            View {
                queue: Source::Playlist(0),
                source: Source::Playlist(0),
                list_count: 5,
                list: list(3, 8),
                current: Some(1),
                ..playing
            },
        ),
        (
            "from a playlist",
            View {
                queue: Source::Playlist(0),
                ..playing
            },
        ),
        (
            "from the last playlist",
            View {
                queue: Source::Playlist(3),
                ..playing
            },
        ),
        (
            "long playlist",
            View {
                source: Source::Playlist(1),
                list_order: Order::Shuffle,
                list_count: 19,
                first: 8,
                list: list(8, 19),
                current: None,
                ..playing
            },
        ),
        (
            "empty playlist",
            View {
                source: Source::Playlist(3),
                list_count: 0,
                list: &[],
                current: None,
                ..playing
            },
        ),
        (
            "nothing liked",
            View {
                source: Source::Playlist(0),
                playlists: lists([(0, false); 4]),
                list_count: 0,
                list: &[],
                current: None,
                ..playing
            },
        ),
        (
            "in every playlist",
            View {
                playlists: lists([(6, true), (13, true), (2, true), (256, true)]),
                ..playing
            },
        ),
        (
            "new order",
            View {
                order: Order::RepeatAll,
                order_is_new: true,
                playlists: lists([(5, false), (12, false), (1, false), (0, false)]),
                ..playing
            },
        ),
        (
            "tapped delete",
            View {
                deleting: true,
                forget: Forget::Asked,
                ..playing
            },
        ),
        (
            "everything deleted",
            View {
                forget: Forget::Done,
                free_bytes: Some(291_300_000),
                ..nobody
            },
        ),
    ]
}

/// Height of one line in the band's font, measured there; the graphics layer
/// shows only whole lines.
pub const fn line(size: u8) -> i16 {
    match size {
        20 => 27,
        26 => 34,
        _ => size as i16 * 4 / 3,
    }
}

/// Widths of the letters from space to ~ in hundredths of the font size.
/// Measured on the band's own pages where they show the letter, otherwise
/// those of a similar font and a bit more.
#[rustfmt::skip]
const WIDTHS: [u8; 95] = [
    //     !   "   #   $   %   &   '   (   )   *   +   ,   -   .   /
     35, 33, 45, 66, 61, 93, 90, 27, 35, 35, 47, 76, 25, 45, 26, 41,
    // 0   1   2   3   4   5   6   7   8   9   :   ;   <   =   >   ?
     64, 41, 61, 60, 61, 62, 66, 61, 66, 61, 26, 26, 76, 76, 76, 50,
    // @   A   B   C   D   E   F   G   H   I   J   K   L   M   N   O
    106, 66, 66, 69, 74, 57, 59, 75, 71, 26, 49, 66, 55, 89, 78, 79,
    // P   Q   R   S   T   U   V   W   X   Y   Z   [   \   ]   ^   _
     63, 75, 65, 62, 59, 68, 66,105, 67, 63, 64, 35, 43, 35, 76, 48,
    // `   a   b   c   d   e   f   g   h   i   j   k   l   m   n   o
     31, 55, 64, 55, 60, 57, 36, 62, 62, 24, 26, 57, 24, 89, 59, 59,
    // p   q   r   s   t   u   v   w   x   y   z   {   |   }   ~
     61, 58, 40, 47, 35, 62, 49, 82, 53, 52, 51, 35, 28, 35, 76,
];

/// Width of a line of text in pixels. Everything outside ASCII counts as a
/// full square, like a Chinese character.
pub fn width(text: &str, size: u8) -> i32 {
    let hundredths: i32 = text
        .bytes()
        .filter(|byte| byte & 0xc0 != 0x80)
        .map(|byte| {
            let index = usize::from(byte).wrapping_sub(0x20);
            i32::from(*WIDTHS.get(index).unwrap_or(&100))
        })
        .sum();
    (hundredths * i32::from(size) + 99) / 100
}

/// Breaks a text into lines: after a space, or around a Chinese character.
pub fn wrap(text: &str, size: u8, room: i16) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut word = String::new();
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        word.push(letter);
        let breaks = letter == ' ' || !letter.is_ascii();
        if !breaks && letters.peek().is_some_and(char::is_ascii) {
            continue;
        }
        let last = lines.last_mut().unwrap();
        if !last.is_empty() && width(&format!("{last}{}", word.trim_end()), size) > room.into() {
            lines.push(String::new());
        }
        lines.last_mut().unwrap().push_str(&word);
        word.clear();
    }
    lines
        .iter()
        .map(|line| line.trim_end().to_owned())
        .collect()
}

/// Cuts a text that is too long and ends it in dots.
fn dots(text: &str, size: u8, room: i16) -> String {
    if width(text, size) <= room.into() {
        return text.to_owned();
    }
    let mut cut = text.to_owned();
    while !cut.is_empty() && width(&format!("{cut}..."), size) > room.into() {
        cut.pop();
    }
    format!("{cut}...")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

const FONT: &str = "font-family=\"MiSans,Microsoft YaHei\"";

/// An icon as the app writes it for the band, or a made-up cover.
fn picture(name: &str) -> String {
    let Some(icon) = ICONS.iter().find(|icon| icon.name == name) else {
        return r##"<clipPath id="r"><rect width="130" height="130" rx="22"/></clipPath><g clip-path="url(#r)"><rect width="130" height="130" fill="#24435c"/><circle cx="86" cy="44" r="20" fill="#f2c879"/><path d="M0 94Q34 65 68 88T130 78V130H0Z" fill="#12283a"/><path d="M44 96V57L54.5 47L65 57V96Z" fill="#e8e4da"/></g>"##.into();
    };
    let (size, mut row) = (icon.size(), [0; ROW]);
    assert_eq!(icon.head().len(), HEAD);
    let mut pixels = Vec::new();
    for y in 0..size {
        let length = icon.row(y, &mut row);
        pixels.push(0); // No filter in this row.
        for pixel in row[..length].chunks(4) {
            pixels.extend([pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    let data = base64(&png(size as u32, &pixels));
    format!(r#"<image width="{size}" height="{size}" href="data:image/png;base64,{data}"/>"#)
}

/// A PNG file without compression.
fn png(size: u32, rows: &[u8]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        let body = [kind, data].concat();
        out.extend((data.len() as u32).to_be_bytes());
        let sum = body.iter().fold(!0_u32, |sum, byte| {
            (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
                sum >> 1 ^ if sum & 1 == 1 { 0xedb8_8320 } else { 0 }
            })
        });
        out.extend(body);
        out.extend((!sum).to_be_bytes());
    };
    let side = size.to_be_bytes();
    chunk(b"IHDR", &[&side[..], &side, &[8, 6, 0, 0, 0]].concat());
    let mut data = vec![0x78, 1];
    let mut blocks = rows.chunks(0xffff).peekable();
    while let Some(block) = blocks.next() {
        data.push(blocks.peek().is_none().into());
        data.extend((block.len() as u16).to_le_bytes());
        data.extend((!(block.len() as u16)).to_le_bytes());
        data.extend(block);
    }
    let (a, b) = rows.iter().fold((1, 0), |(a, b), byte| {
        let a = (a + u32::from(*byte)) % 65_521;
        (a, (a + b) % 65_521)
    });
    data.extend((b << 16 | a).to_be_bytes());
    chunk(b"IDAT", &data);
    chunk(b"IEND", &[]);
    out
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let whole = three
            .iter()
            .fold(0_u32, |all, byte| all << 8 | u32::from(*byte));
        let whole = whole << (8 * (3 - three.len()));
        for at in 0..4 {
            let letter = LETTERS[(whole >> (18 - 6 * at)) as usize & 63];
            out.push(if at <= three.len() {
                letter.into()
            } else {
                '='
            });
        }
    }
    out
}

fn item(out: &mut String, scene: &Scene, item: &Item) {
    match *item {
        Item::Box {
            area: Area { x, y, w, h },
            radius,
            color,
            rim,
            ..
        } => {
            let _ = write!(
                out,
                r##"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{radius}" fill="#{color:06x}"/>"##
            );
            if rim != 0 {
                let (half, both) = (f32::from(RIM) / 2.0, RIM);
                let _ = write!(
                    out,
                    r##"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="none" stroke="#{rim:06x}" stroke-width="{RIM}"/>"##,
                    f32::from(x) + half,
                    f32::from(y) + half,
                    w - both,
                    h - both,
                    f32::from(radius) - half
                );
            }
        }
        Item::Image { area, path, .. } => {
            let name = scene.str(path).rsplit('/').next().unwrap_or("");
            let icon = ICONS.iter().find(|icon| icon.name == name);
            let size = icon.map_or(130, |icon| icon.size() as i16);
            let (x, y) = (area.x + (area.w - size) / 2, area.y + (area.h - size) / 2);
            let _ = write!(
                out,
                r#"<svg x="{x}" y="{y}" width="{size}" height="{size}" viewBox="0 0 {size} {size}">{}</svg>"#,
                picture(name)
            );
        }
        Item::Text {
            area,
            text,
            size,
            color,
            align,
            overflow,
        } => {
            let text = scene.str(text);
            let fits = width(text, size) <= area.w.into();
            let lines = match overflow {
                Overflow::Dots => vec![dots(text, size, area.w)],
                Overflow::Slide => vec![text.to_owned()],
                Overflow::Wrap => wrap(text, size, area.w),
            };
            let (anchor, x) = match align {
                Align::Center if fits || overflow != Overflow::Slide => {
                    ("middle", area.x + area.w / 2)
                }
                Align::Right => ("end", area.right()),
                _ => ("start", area.x),
            };
            let _ = write!(
                out,
                r##"<svg x="{}" y="{}" width="{}" height="{}" viewBox="{0} {1} {2} {3}"><g font-size="{size}" fill="#{color:06x}" text-anchor="{anchor}" {FONT}>"##,
                area.x, area.y, area.w, area.h
            );
            for (row, text) in (0..).zip(&lines) {
                // The middle of the capitals sits in the middle of the line.
                let y = f32::from(area.y)
                    + f32::from(line(size)) * (row as f32 + 0.5)
                    + 0.36 * f32::from(size);
                let _ = write!(out, r#"<text x="{x}" y="{y:.1}">{}</text>"#, escape(text));
            }
            out.push_str("</g></svg>");
        }
    }
}

/// The panel as an SVG element, with the page scrolled down by `scroll`.
fn panel(scene: &Scene, scroll: i16) -> String {
    let mut out = format!(
        r##"<clipPath id="c"><rect width="{WIDTH}" height="{HEIGHT}" rx="{CORNER}"/></clipPath><g clip-path="url(#c)"><rect width="{WIDTH}" height="{HEIGHT}"/>"##
    );
    let view = HEIGHT - TOP;
    let _ = write!(
        out,
        r#"<svg y="{TOP}" width="{WIDTH}" height="{view}" viewBox="0 {scroll} {WIDTH} {view}">"#
    );
    for part in scene.items() {
        item(&mut out, scene, part);
    }
    out.push_str("</svg>");
    // The firmware's clock runs along the round end.
    let half = WIDTH / 2;
    for (letter, turn) in "08:06".chars().zip([-19, -9, 0, 9, 19]) {
        if half != CORNER {
            break;
        }
        let _ = write!(
            out,
            r##"<text x="{half}" y="25" font-size="22" fill="#ddd" text-anchor="middle" transform="rotate({turn} {half} {half})" {FONT}>{letter}</text>"##
        );
    }
    let _ = write!(
        out,
        r##"<text x="{half}" y="{}" font-size="26" fill="#fff" stroke="#fff" stroke-width=".5" text-anchor="middle" {FONT}>{}</text></g>"##,
        f32::from(TOP) - 6.5,
        escape(scene.title())
    );
    let _ = write!(
        out,
        r##"<rect x=".5" y=".5" width="{}" height="{}" rx="{}" fill="none" stroke="#555"/>"##,
        WIDTH - 1,
        HEIGHT - 1,
        f32::from(CORNER) - 0.5
    );
    out
}

/// How far a page can scroll.
pub fn scroll(scene: &Scene) -> i16 {
    (scene.height() - (HEIGHT - TOP)).max(0)
}

/// Panels side by side, each with a caption.
fn sheet(panels: &[(String, String)], columns: usize) -> String {
    let (step_x, step_y) = (WIDTH as usize + 28, HEIGHT as usize + 46);
    let rows = panels.len().div_ceil(columns);
    let (w, h) = (columns * step_x + 28, rows * step_y + 20);
    let mut out = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><rect width="{w}" height="{h}" fill="#1b1b1f"/>"##
    );
    for (index, (caption, panel)) in panels.iter().enumerate() {
        let (x, y) = (28 + index % columns * step_x, 34 + index / columns * step_y);
        let _ = write!(
            out,
            r##"<text x="{}" y="{}" font-size="14" fill="#aaa" text-anchor="middle" {FONT}>{}</text><svg x="{x}" y="{y}" width="{WIDTH}" height="{HEIGHT}">{panel}</svg>"##,
            x + WIDTH as usize / 2,
            y - 10,
            escape(caption)
        );
    }
    out + "</svg>"
}

/// What the contact sheet shows below the pages in both languages: page,
/// state, Chinese, scrolled down.
const SPECIAL: [(Page, &str, bool, bool); 24] = [
    (Page::Library, "playing", false, true),
    (Page::Library, "500 songs, middle", true, true),
    (Page::Library, "no song chosen", false, false),
    (Page::Library, "no answer", true, false),
    (Page::Library, "no songs, no headphones", false, false),
    (Page::Library, "another player", true, false),
    (Page::List, "playlist", false, false),
    (Page::List, "long playlist", true, true),
    (Page::List, "empty playlist", false, false),
    (Page::List, "nothing liked", true, false),
    (Page::Player, "paused", false, false),
    (Page::Player, "new order", true, false),
    (Page::Player, "not connected", true, false),
    (Page::Player, "no answer", false, false),
    (Page::Player, "no song chosen", false, false),
    (Page::Song, "tapped delete", false, true),
    (Page::Time, "100%", true, false),
    (Page::Sound, "volume unknown", false, false),
    (Page::Sound, "playing", false, true),
    (Page::Sound, "100%", true, false),
    (Page::Headphones, "searching, 6 found", true, false),
    (Page::Headphones, "no answer", false, false),
    (Page::Info, "volume unknown", false, true),
    (Page::Info, "everything deleted", true, true),
];

fn main() {
    let folder = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    std::fs::create_dir_all(&folder).expect("cannot make the folder");
    let save = |name: &str, svg: String| {
        std::fs::write(format!("{folder}/{name}.svg"), svg).expect("cannot write the picture");
    };
    let mut scene = Scene::new();
    let mut shot = |page: Page, state: &(&str, View), down: bool| {
        draw(&mut scene, page, &state.1);
        let up = if down { scroll(&scene) } else { 0 };
        let more = if down { " (end)" } else { "" };
        let caption = format!("{page:?}: {}{more}", state.0);
        (scroll(&scene) > 0, (caption, panel(&scene, up)))
    };
    let mut pages = Vec::new();
    for chinese in [false, true] {
        let states = states(chinese);
        // A playlist has a page of its own.
        let of = |page: Page| {
            let name = if page == Page::List {
                "playlist"
            } else {
                "playing"
            };
            let state = states.iter().find(|state| state.0 == name);
            state.expect("no such state")
        };
        pages.extend(PAGES.map(|page| shot(page, of(page), false).1));
        for page in PAGES {
            let mut panels = Vec::new();
            for state in &states {
                let (scrolls, top) = shot(page, state, false);
                panels.push(top);
                if scrolls {
                    panels.push(shot(page, state, true).1);
                }
            }
            let language = if chinese { "zh" } else { "en" };
            let name = format!("{page:?}-{language}").to_lowercase();
            save(&name, sheet(&panels, 9));
        }
    }
    for (page, name, chinese, down) in SPECIAL {
        let states = states(chinese);
        let state = states.iter().find(|state| state.0 == name);
        pages.push(shot(page, state.expect("no such state"), down).1);
    }
    save("pages", sheet(&pages, PAGES.len()));
}
