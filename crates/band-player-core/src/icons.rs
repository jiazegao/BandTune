//! The icons, as the band's own picture files.
//!
//! They are stored as masks: how much of each pixel an icon covers, in 16 steps. That takes an
//! eighth of the room, and the same mask can be had in several colors. `tools/icons.py` draws
//! them. The app writes the files when it starts for the first time.

/// All icons. Several of them may be one mask in different colors.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Icon {
    Previous,
    Next,
    Play,
    Pause,
    PlaySmall,
    PauseSmall,
    Heart,
    HeartOff,
    InOrder,
    RepeatAll,
    RepeatOne,
    Shuffle,
    Headphones,
    HeadphonesOff,
    Left,
    LeftOff,
    Right,
    RightOff,
    List1,
    List2,
    List3,
    On,
    Off,
    Info,
    Moon,
    MoonOff,
    /// Stands in for a missing cover.
    Note,
}

/// An icon file: its name, and which mask it is in which color (0xRRGGBB).
pub struct Drawing {
    pub name: &'static str,
    mask: u8,
    color: u32,
}

const fn drawing(name: &'static str, mask: u8, color: u32) -> Drawing {
    Drawing { name, mask, color }
}

/// On amber: nearly black.
const INK: u32 = 0x1c1405;
const WHITE: u32 = 0xffffff;
const AMBER: u32 = 0xffb32e;
const GREY: u32 = 0xa39c90;
const DIM: u32 = 0x5f5a52;
const PINK: u32 = 0xff6480;
const TEAL: u32 = 0x45d6bb;
const BLUE: u32 = 0x78acff;

/// In the order of [`Icon`].
pub const ICONS: [Drawing; 27] = [
    drawing("previous.bin", 0, WHITE),
    drawing("next.bin", 1, WHITE),
    drawing("play.bin", 2, INK),
    drawing("pause.bin", 3, INK),
    drawing("play_small.bin", 4, INK),
    drawing("pause_small.bin", 5, INK),
    drawing("heart.bin", 6, PINK),
    drawing("heart_off.bin", 7, WHITE),
    drawing("in_order.bin", 8, WHITE),
    drawing("repeat_all.bin", 9, AMBER),
    drawing("repeat_one.bin", 10, AMBER),
    drawing("shuffle.bin", 11, AMBER),
    drawing("headphones.bin", 12, AMBER),
    drawing("headphones_off.bin", 12, GREY),
    drawing("left.bin", 13, WHITE),
    drawing("left_off.bin", 13, DIM),
    drawing("right.bin", 14, WHITE),
    drawing("right_off.bin", 14, DIM),
    drawing("list1.bin", 15, AMBER),
    drawing("list2.bin", 15, TEAL),
    drawing("list3.bin", 15, BLUE),
    drawing("on.bin", 16, AMBER),
    drawing("off.bin", 17, DIM),
    drawing("info.bin", 18, GREY),
    drawing("moon.bin", 19, AMBER),
    drawing("moon_off.bin", 19, GREY),
    drawing("note.bin", 20, GREY),
];

/// Width and height of each mask in pixels; always even.
const SIZES: [u8; 21] = [
    44, 44, 44, 44, 28, 28, 32, 32, 32, 32, 32, 32, 32, 28, 28, 32, 32, 32, 32, 32, 72,
];

/// Two pixels a byte, the left one in the high bits. Row after row, mask after mask.
static MASKS: [u8; bytes_before(SIZES.len())] = *include_bytes!("../assets/icons.bin");

const fn bytes_before(mask: usize) -> usize {
    let (mut at, mut bytes) = (0, 0);
    while at < mask {
        bytes += SIZES[at] as usize * SIZES[at] as usize / 2;
        at += 1;
    }
    bytes
}

/// The app's own icon: a band with sound in it, on an amber disc. This is its sign: left, top,
/// width and height of the box around it, then how much of each pixel it covers.
static SIGN: &[u8] = include_bytes!("../assets/app.bin");
/// The band's list of apps wants this size.
pub const APP_SIZE: usize = 117;
const DISC_TOP: u32 = 0xffc852;
const DISC_BOTTOM: u32 = 0xff8a1e;

/// The bytes of a picture file before its pixels.
pub const HEAD: usize = 12;
/// The most bytes that a row of pixels has.
pub const ROW: usize = APP_SIZE * 4;

impl Drawing {
    /// Width and height in pixels.
    pub fn size(&self) -> usize {
        SIZES
            .get(usize::from(self.mask))
            .map_or(0, |size| usize::from(*size))
    }

    /// The length of the whole file.
    pub fn bytes(&self) -> usize {
        HEAD + self.size() * self.size() * 4
    }

    /// The file begins with this: LVGL 9's magic, 32 bits a pixel, its size.
    pub fn head(&self) -> [u8; HEAD] {
        head(self.size())
    }

    /// One row: blue, green, red and opacity of each pixel. Answers its length.
    pub fn row(&self, row: usize, out: &mut [u8; ROW]) -> usize {
        let size = self.size();
        let at = bytes_before(self.mask.into()) + row * size / 2;
        let covered = MASKS.get(at..at + size / 2).unwrap_or(&[]);
        let [blue, green, red, _] = self.color.to_le_bytes();
        let pairs = covered.iter().flat_map(|two| [two >> 4, two & 15]);
        for (pixel, cover) in out.chunks_exact_mut(4).zip(pairs) {
            pixel.copy_from_slice(&[blue, green, red, cover * 17]);
        }
        size * 4
    }
}

/// A color between two others, `part` of `whole` on the way to the second one.
fn between(first: u32, second: u32, part: usize, whole: usize) -> u32 {
    let channel = |shift: u32| {
        let of = |color: u32| (color >> shift & 0xff) as usize;
        let mixed = (of(first) * (whole - part) + of(second) * part + whole / 2) / whole;
        (mixed as u32) << shift
    };
    channel(0) | channel(8) | channel(16)
}

/// The beginning of the app's icon file.
pub const APP_HEAD: [u8; HEAD] = head(APP_SIZE);

/// One row of the app's icon.
pub fn app_row(y: usize, out: &mut [u8; ROW]) {
    let (left, top, width) = match SIGN {
        [left, top, width, ..] => (usize::from(*left), usize::from(*top), usize::from(*width)),
        _ => return,
    };
    let covered = y.checked_sub(top).map_or(&[][..], |row| {
        let at = 4 + row * width / 2;
        SIGN.get(at..at + width / 2).unwrap_or(&[])
    });
    let amber = between(DISC_TOP, DISC_BOTTOM, y.min(APP_SIZE - 1), APP_SIZE - 1);
    for (x, pixel) in out.chunks_exact_mut(4).enumerate() {
        let sign = x.checked_sub(left).map_or(0, |x| {
            let two = covered.get(x / 2).copied().unwrap_or(0);
            usize::from(if x % 2 == 0 { two >> 4 } else { two & 15 })
        });
        // 4 x 4 points of the pixel, in eighths of a pixel from the middle of the disc.
        let far = |at: usize, step: usize| (8 * at + 2 * step + 1).abs_diff(4 * APP_SIZE);
        let inside = (0..16).filter(|point| {
            let (dx, dy) = (far(x, point % 4), far(y, point / 4));
            dx * dx + dy * dy <= 464 * 464
        });
        let opacity = (inside.count() * 255 / 16) as u8;
        let [blue, green, red, _] = between(amber, INK, sign, 15).to_le_bytes();
        pixel.copy_from_slice(&[blue, green, red, opacity]);
    }
}

/// Changes whenever an icon does, so that an app knows whether its files are from this version.
pub fn stamp() -> u32 {
    let texts = ICONS.iter().flat_map(|icon| icon.name.as_bytes());
    let colors = ICONS.iter().flat_map(|icon| icon.color.to_le_bytes());
    let others = [INK, DISC_TOP, DISC_BOTTOM].map(u32::to_le_bytes);
    let bytes = MASKS.iter().chain(SIGN).chain(texts).copied();
    let all = bytes.chain(colors).chain(others.into_iter().flatten());
    // FNV-1a.
    all.fold(0x811c_9dc5, |sum, byte| {
        (sum ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

const fn head(size: usize) -> [u8; HEAD] {
    let [low, high] = (size as u16).to_le_bytes();
    let [row_low, row_high] = (size as u16 * 4).to_le_bytes();
    [
        0x19, 0x10, 0, 0, low, high, low, high, row_low, row_high, 0, 0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_a_whole_picture() {
        let mut row = [0; ROW];
        for (at, icon) in ICONS.iter().enumerate() {
            let size = icon.size();
            assert!(size.is_multiple_of(2) && size * 4 <= ROW, "{}", icon.name);
            let mut inked = 0;
            for y in 0..size {
                assert_eq!(icon.row(y, &mut row), size * 4);
                inked += row[..size * 4].chunks(4).filter(|p| p[3] > 127).count();
                // Nothing touches the edge, so nothing was cut off there.
                let ends = [row[3], row[size * 4 - 1]];
                assert!(ends.iter().all(|cover| *cover < 128), "{}", icon.name);
            }
            // Something is there, and it is not just a block.
            let all = size * size;
            assert!(inked > all / 20 && inked < all * 3 / 4, "{}", icon.name);
            assert_eq!(icon.bytes(), 12 + 4 * all);
            let twins = ICONS.iter().filter(|other| other.name == icon.name);
            assert_eq!(twins.count(), 1, "{}", icon.name);
            assert!(icon.name.ends_with(".bin") && at < 256);
        }
        assert_eq!(Icon::Note as usize + 1, ICONS.len());
        assert_eq!(ICONS[Icon::Note as usize].name, "note.bin");
    }

    #[test]
    fn the_app_has_a_round_icon_with_a_sign() {
        let mut row = [0; ROW];
        let (mut dark, mut inside) = (0, 0);
        for y in 0..APP_SIZE {
            app_row(y, &mut row);
            let pixel = |x: usize| &row[4 * x..4 * x + 4];
            for x in 0..APP_SIZE {
                // Left and right of the disc are the same.
                assert_eq!(pixel(x)[3], pixel(APP_SIZE - 1 - x)[3]);
                inside += usize::from(pixel(x)[3] > 127);
                dark += usize::from(pixel(x)[3] > 127 && pixel(x)[2] < 60);
            }
        }
        let disc: usize = 58 * 58 * 355 / 113;
        assert!(disc.abs_diff(inside) < 60, "{inside}");
        // A capsule of 48 x 82 pixels without its three bars.
        assert!((2_600..3_000).contains(&dark), "{dark}");
        assert_eq!(APP_HEAD[4..10], [117, 0, 117, 0, 212, 1]);
        app_row(1_000, &mut row);
    }

    #[test]
    fn the_head_is_the_one_of_the_band() {
        let play = &ICONS[Icon::Play as usize];
        assert_eq!(play.head(), [0x19, 0x10, 0, 0, 44, 0, 44, 0, 176, 0, 0, 0]);
    }
}
