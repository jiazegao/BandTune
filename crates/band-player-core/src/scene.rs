//! What one page of the player shows, as plain data.
//!
//! `screens` turns the player's state into a [`Scene`]. The graphics layer of
//! the device draws it with the firmware's own widgets and reports a tap as the
//! action number of the item that was tapped. Nothing here knows the firmware,
//! so whole pages can be built and checked on a PC.

use core::fmt::{self, Write};

/// The panel in pixels, and the radius of its corners. That of the Band 10 is a capsule; the
/// feature `wide` is for the broad one of the Band 9 Pro and the Band 10 Pro.
#[cfg(not(feature = "wide"))]
mod panel {
    pub const WIDTH: i16 = 212;
    pub const HEIGHT: i16 = 520;
    pub const CORNER: i16 = WIDTH / 2;
    pub const TOP: i16 = 68;
}
#[cfg(feature = "wide")]
mod panel {
    pub const WIDTH: i16 = 336;
    pub const HEIGHT: i16 = 480;
    pub const CORNER: i16 = 48;
    pub const TOP: i16 = 66;
}
pub use panel::{CORNER, HEIGHT, WIDTH};
/// The firmware draws the clock and the page title above this line. A scene
/// starts here and scrolls when it is taller than the rest of the panel.
pub const TOP: i16 = panel::TOP;

pub const MAX_ITEMS: usize = 96;
pub const TEXT_BYTES: usize = 3072;
/// No action: the item does not react to taps.
pub const NONE: u32 = 0;
/// How thick the rim of a box is.
pub const RIM: i16 = 3;

/// A rectangle inside the scene. (0, 0) is the left end of the line at [`TOP`].
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: i16,
    pub y: i16,
    pub w: i16,
    pub h: i16,
}

impl Area {
    pub const fn new(x: i16, y: i16, w: i16, h: i16) -> Self {
        Self { x, y, w, h }
    }

    pub const fn right(self) -> i16 {
        self.x + self.w
    }

    pub const fn bottom(self) -> i16 {
        self.y + self.h
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// What happens to a text that is too long for its area.
#[repr(u8)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Overflow {
    /// One line that ends in an ellipsis.
    Dots,
    /// One line that slides along, only while it does not fit.
    Slide,
    /// As many lines as the height allows.
    Wrap,
}

/// A piece of the scene's text store; read it with [`Scene::str`].
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    start: u16,
    len: u16,
}

/// Later items lie on top of earlier ones. Colors are 0xRRGGBB. The layout is
/// fixed, like that of [`Scene`], so that a test can read a page from memory.
#[repr(C, u32)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A filled rectangle with round corners. With an action it is a button and
    /// lights up while it is pressed. `rim` is the color of a line just inside its
    /// edge, [`RIM`] pixels thick; 0: there is none.
    Box {
        area: Area,
        radius: i16,
        color: u32,
        action: u32,
        rim: u32,
    },
    /// `size` is the font size in pixels. Taps go to the box underneath.
    Text {
        area: Area,
        text: Span,
        size: u8,
        color: u32,
        align: Align,
        overflow: Overflow,
    },
    /// An image file in the firmware's format, at its own size in the middle of
    /// `area`. With an action the whole area reacts to taps.
    Image { area: Area, path: Span, action: u32 },
}

#[repr(C)]
pub struct Scene {
    items: [Item; MAX_ITEMS],
    count: usize,
    text: [u8; TEXT_BYTES],
    used: usize,
    title: Span,
    height: i16,
    overflowed: bool,
    mark: i16,
}

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

impl Scene {
    const EMPTY: Item = Item::Box {
        area: Area::new(0, 0, 0, 0),
        radius: 0,
        color: 0,
        action: NONE,
        rim: 0,
    };

    pub const fn new() -> Self {
        Self {
            items: [Self::EMPTY; MAX_ITEMS],
            count: 0,
            text: [0; TEXT_BYTES],
            used: 0,
            title: Span { start: 0, len: 0 },
            height: 0,
            overflowed: false,
            mark: 0,
        }
    }

    pub fn clear(&mut self) {
        self.count = 0;
        self.used = 0;
        self.title = Span::default();
        self.height = 0;
        self.overflowed = false;
        self.mark = 0;
    }

    /// The name of the page, shown by the firmware next to the clock.
    pub fn set_title(&mut self, title: fmt::Arguments) {
        self.title = self.store(title);
    }

    pub fn title(&self) -> &str {
        self.str(self.title)
    }

    pub fn items(&self) -> &[Item] {
        &self.items[..self.count]
    }

    /// The text of a span, always followed by a zero byte in the store.
    pub fn str(&self, span: Span) -> &str {
        let start = usize::from(span.start);
        core::str::from_utf8(&self.text[start..start + usize::from(span.len)]).unwrap_or("")
    }

    /// A pointer to the zero-terminated text, for the firmware's functions.
    pub fn c_str(&self, span: Span) -> *const u8 {
        self.text[usize::from(span.start)..].as_ptr()
    }

    /// Height of the content; the page scrolls when this exceeds what is visible.
    pub fn height(&self) -> i16 {
        self.height
    }

    /// Whether the page can be scrolled.
    pub fn scrolls(&self) -> bool {
        self.height > HEIGHT - TOP
    }

    /// How many items belong to the box with this number: the texts, and the images that are no
    /// buttons, that follow it at once and lie on it. Together they make a picture that looks
    /// the same until one of them changes. 0 if there is none, or one that moves by itself.
    pub fn parts_on(&self, number: usize) -> usize {
        let Some((Item::Box { area: card, .. }, rest)) = self
            .items()
            .get(number..)
            .and_then(|items| items.split_first())
        else {
            return 0;
        };
        let mut parts = 0;
        for item in rest {
            let (area, moves) = match item {
                Item::Text { area, overflow, .. } => (area, *overflow == Overflow::Slide),
                Item::Image { area, action, .. } if *action == NONE => (area, false),
                _ => break,
            };
            let on_it = area.x >= card.x
                && area.y >= card.y
                && area.right() <= card.right()
                && area.bottom() <= card.bottom();
            if !on_it {
                break;
            }
            if moves {
                return 0;
            }
            parts += 1;
        }
        parts
    }

    /// Leaves room below the last item, for the round end of the panel.
    pub fn end_at(&mut self, height: i16) {
        self.height = self.height.max(height);
    }

    /// The line that comes to the top when other things stand on the same page
    /// all at once, as after turning to more songs.
    pub fn mark(&self) -> i16 {
        self.mark
    }

    pub fn set_mark(&mut self, y: i16) {
        self.mark = y;
    }

    /// Something did not fit. Tests treat this as a mistake.
    pub fn overflowed(&self) -> bool {
        self.overflowed
    }

    pub fn rect(&mut self, area: Area, radius: i16, color: u32, action: u32) {
        self.framed(area, radius, (color, 0), action);
    }

    /// The same with a rim.
    pub fn framed(&mut self, area: Area, radius: i16, (color, rim): (u32, u32), action: u32) {
        self.push(
            area,
            Item::Box {
                area,
                radius,
                color,
                action,
                rim,
            },
        );
    }

    pub fn text(
        &mut self,
        area: Area,
        size: u8,
        color: u32,
        align: Align,
        overflow: Overflow,
        text: fmt::Arguments,
    ) {
        let text = self.store(text);
        self.push(
            area,
            Item::Text {
                area,
                text,
                size,
                color,
                align,
                overflow,
            },
        );
    }

    pub fn image(&mut self, area: Area, path: &str, action: u32) {
        let path = self.store(format_args!("{path}"));
        self.push(area, Item::Image { area, path, action });
    }

    fn push(&mut self, area: Area, item: Item) {
        if self.count == MAX_ITEMS {
            self.overflowed = true;
            return;
        }
        self.items[self.count] = item;
        self.count += 1;
        self.height = self.height.max(area.bottom());
    }

    fn store(&mut self, text: fmt::Arguments) -> Span {
        let start = self.used;
        let _ = Store(self).write_fmt(text);
        let len = self.used - start;
        // The writer always leaves room for the zero that ends a text.
        self.text[self.used] = 0;
        self.used = (self.used + 1).min(TEXT_BYTES - 1);
        Span {
            start: start as u16,
            len: len as u16,
        }
    }
}

struct Store<'a>(&'a mut Scene);

impl Write for Store<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let scene = &mut *self.0;
        let room = TEXT_BYTES - 1 - scene.used;
        let mut len = text.len().min(room);
        while !text.is_char_boundary(len) {
            len -= 1;
        }
        scene.overflowed |= len < text.len();
        // A zero inside a text would end it early in the firmware.
        for (to, from) in scene.text[scene.used..]
            .iter_mut()
            .zip(&text.as_bytes()[..len])
        {
            *to = if *from == 0 { b' ' } else { *from };
        }
        scene.used += len;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_items_texts_and_height() {
        let mut scene = Scene::new();
        scene.set_title(format_args!("Music"));
        scene.rect(Area::new(8, 10, 196, 84), 28, 0x222222, 7);
        scene.text(
            Area::new(22, 20, 168, 32),
            26,
            0xffffff,
            Align::Left,
            Overflow::Dots,
            format_args!("Song {}", 3),
        );
        assert_eq!((scene.title(), scene.items().len()), ("Music", 2));
        assert_eq!(scene.height(), 94);
        let Item::Text { text, .. } = scene.items()[1] else {
            panic!("second item")
        };
        assert_eq!(scene.str(text), "Song 3");
        assert_eq!(scene.text[usize::from(text.start) + 6], 0);
        assert_eq!(scene.c_str(text), scene.str(text).as_ptr());
        scene.clear();
        assert_eq!(
            (scene.items().len(), scene.height(), scene.title()),
            (0, 0, "")
        );
    }

    #[test]
    fn knows_what_lies_on_a_box() {
        let mut scene = Scene::new();
        let text = |scene: &mut Scene, y, h, overflow| {
            scene.text(
                Area::new(22, y, 180, h),
                20,
                0,
                Align::Left,
                overflow,
                format_args!("text"),
            );
        };
        scene.rect(Area::new(8, 0, 196, 84), 28, 0x222222, 7); // 0: two texts
        text(&mut scene, 10, 34, Overflow::Dots);
        text(&mut scene, 57, 27, Overflow::Dots);
        text(&mut scene, 84, 27, Overflow::Dots); // stands on its own
        scene.rect(Area::new(8, 120, 196, 84), 28, 0x222222, 7); // 4: none, a box follows
        scene.rect(Area::new(8, 210, 196, 84), 28, 0x222222, 7); // 5: one moves
        text(&mut scene, 220, 34, Overflow::Dots);
        text(&mut scene, 254, 34, Overflow::Slide);
        scene.rect(Area::new(8, 300, 196, 40), 28, 0x222222, 7); // 8: one is too high
        text(&mut scene, 306, 40, Overflow::Wrap);
        scene.rect(Area::new(8, 350, 196, 84), 28, 0x222222, 7); // 10: a text and an icon,
        text(&mut scene, 360, 34, Overflow::Dots);
        scene.image(Area::new(160, 360, 32, 32), "/icon", NONE);
        scene.image(Area::new(20, 396, 32, 32), "/icon", 9); // and a button that is none
        let on = |number| scene.parts_on(number);
        assert_eq!([0, 1, 4, 5, 8, 9, 10, 99].map(on), [2, 0, 0, 0, 0, 0, 2, 0]);
        scene.clear();
        assert!(!scene.scrolls());
        scene.end_at(HEIGHT - TOP);
        assert!(!scene.scrolls());
        scene.end_at(HEIGHT - TOP + 1);
        assert!(scene.scrolls());
    }

    #[test]
    fn too_much_is_dropped_and_reported() {
        let mut scene = Scene::new();
        for _ in 0..=MAX_ITEMS {
            scene.rect(Area::new(0, 0, 1, 1), 0, 0, NONE);
        }
        assert!(scene.overflowed());
        scene.clear();
        for _ in 0..TEXT_BYTES {
            scene.text(
                Area::new(0, 0, 1, 1),
                20,
                0,
                Align::Left,
                Overflow::Wrap,
                format_args!("静候\0"),
            );
        }
        assert!(scene.overflowed());
        let last = scene.items()[MAX_ITEMS - 1];
        let Item::Text { text, .. } = last else {
            panic!()
        };
        assert!(!scene.str(text).contains('\0'));
    }
}
