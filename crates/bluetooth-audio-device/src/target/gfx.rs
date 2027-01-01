//! Draws a [`Scene`] with the band's own widgets: LVGL 9.0 inside firmware
//! 3.1.33 of the Band 10.
//!
//! A [`Canvas`] is the drawing of one page: a transparent container that
//! scrolls, and in it one widget for each item, in the same order. Drawing
//! again compares item by item and touches only what changed. Which widgets
//! there are is read from the container's own list of children, so no pointer
//! is kept that could outlive its widget.
//!
//! Everything here belongs to the UI task. The firmware deletes a page's
//! widgets together with the page. The container reports that, and from then on
//! the canvas is empty.
//!
//! The band draws every card and every letter as an outline, anew for each frame.
//! On a page that scrolls, the processor cannot keep up with that. So each card
//! becomes a picture of itself as soon as it has been drawn once: the box shows
//! the picture as its background, and the texts and icons on it are hidden.
//! Whoever looks cannot tell the difference. A finger on the card, or a change,
//! brings the box and everything on it back.

use core::cell::Cell;
use core::ffi::{CStr, c_void};
use core::ptr::null_mut;

use band_player_core::scene::{
    Align, Area, HEIGHT, Item, MAX_ITEMS, NONE, Overflow, RIM, Scene, TOP, WIDTH,
};

use firmware::Object;

/// Functions and data of firmware 3.1.33. Many records of this target's symbol
/// files that look right are not (`lvx_object_delete` is `strlen` there), so
/// each one was identified again by what its code does. "Names itself" means
/// that it logs its own name and source file. All were then run in the emulator.
pub mod firmware {
    use core::ffi::{c_char, c_void};

    /// Any widget: `lv_obj_t`.
    pub type Object = c_void;

    macro_rules! functions {
        ($($(#[$doc:meta])* fn $name:ident($($arg:ident: $type:ty),*) $(-> $result:ty)? = $address:literal;)*) => {$(
            $(#[$doc])*
            ///
            /// # Safety
            /// Only on the UI task, with live objects.
            pub unsafe fn $name($($arg: $type),*) $(-> $result)? {
                let address = core::ptr::with_exposed_provenance::<()>($address);
                // SAFETY: the address holds a function of this type, see above.
                let function = unsafe {
                    core::mem::transmute::<*const (), unsafe extern "C" fn($($type),*) $(-> $result)?>(address)
                };
                unsafe { function($($arg),*) }
            }
        )*};
    }

    functions! {
        /// `lv_obj_class_create_obj`. Names itself.
        fn create(class: usize, parent: *mut Object) -> *mut Object = 0x0C26_A361;
        /// `lv_obj_class_init_obj`: runs the constructors and tells the parent
        /// (events 36 and 37). A zero in the first byte of `options` leaves out
        /// the band's theme; the firmware does that itself at 0x0C40B556.
        fn initialize(object: *mut Object, options: *const u32) = 0x0C26_C615;
        /// `lv_obj_delete`. Names itself; sends event 35 first. 284 callers.
        fn delete(object: *mut Object) = 0x0C26_D961;
        /// `lv_obj_get_child`: indexes the parent's list; -1 is the last one.
        fn child(parent: *mut Object, index: i32) -> *mut Object = 0x0C26_9F09;
        /// `lv_obj_get_child_count`: the length of the same list.
        fn children(parent: *mut Object) -> u32 = 0x0C26_9F2B;
        /// `lv_obj_get_index`. Names itself.
        fn index(object: *mut Object) -> i32 = 0x0C26_A0A1;
        /// `lv_obj_add_flag`: sets bits of the word at 0x2C.
        fn add_flag(object: *mut Object, flags: u32) = 0x0C26_0EFD;
        /// `lv_obj_remove_flag`: clears them.
        fn remove_flag(object: *mut Object, flags: u32) = 0x0C26_1021;
        /// `lv_obj_set_local_style_prop`: every `lv_obj_set_style_...` ends here,
        /// and so do `lv_obj_set_pos` and `lv_obj_set_size` (1, 2, 8 and 9).
        fn set_style(object: *mut Object, property: u32, value: usize, state: u32) = 0x0C26_C9D9;
        /// `lv_obj_get_local_style_prop`, a copy for the normal state only.
        /// Answers 1 if the property is set; `lv_obj_set_x` uses it like that.
        fn get_style(object: *mut Object, property: u32, value: *mut usize) -> u32 = 0x0C4F_F8CD;
        /// `lv_obj_refresh_style`: takes up changed styles. Does nothing while
        /// [`STYLE_REFRESH`] is 0.
        fn refresh_style(object: *mut Object, part: u32, property: u32) = 0x0C26_C51D;
        /// `lv_obj_refr_size`: takes the size from the styles now instead of with
        /// the next layout, which calls it as well. Sends event 43 if it differs.
        fn refresh_size(object: *mut Object) -> u32 = 0x0C54_01E1;
        /// `lv_obj_add_event_cb`.
        fn listen(object: *mut Object, call: unsafe extern "C" fn(*const super::Event), code: u32, data: *const c_void) = 0x0C26_8965;
        /// `lv_obj_set_scroll_dir`: 4 bits at bit 6 of the attributes' halfword 0x2E.
        fn set_scroll_direction(object: *mut Object, directions: u32) = 0x0C26_8599;
        /// `lv_obj_set_scrollbar_mode`: the lowest 2 bits of the same halfword.
        fn set_scrollbar(object: *mut Object, mode: u32) = 0x0C26_C02F;
        /// `lv_obj_update_layout`: walks up to the screen, then lays it out.
        fn update_layout(object: *mut Object) = 0x0C26_D3C1;
        /// `lv_obj_get_scroll_y`: how far the page has been scrolled down.
        fn scrolled(object: *mut Object) -> i32 = 0x0C26_8CCD;
        /// `lv_obj_scroll_by`, which the next function ends with: a positive
        /// number goes up. Stops both scroll animations; knows no ends.
        fn scroll_by(object: *mut Object, right: i32, up: i32, animated: u32) = 0x0C26_C0BD;
        /// `lv_obj_readjust_scroll`: the layout calls it after a child was deleted.
        fn readjust_scroll(object: *mut Object, animated: u32) = 0x0C26_C1C1;
        /// `lv_label_set_text`: copies the text.
        fn set_text(label: *mut Object, text: *const u8) = 0x0C30_C731;
        /// `lv_label_set_long_mode`: stops both scroll animations, takes back the
        /// dots, then sets the lowest 3 bits of the byte at 0x6C. 785 callers.
        fn set_long_mode(label: *mut Object, mode: u32) = 0x0C30_D3D1;
        /// `lv_image_set_src`. Names itself. Leaves everything as it was if the
        /// file cannot be read; NULL empties the widget.
        fn set_image(image: *mut Object, path: *const u8) = 0x0C30_B8BD;
        /// `lvx_font_create`. Names itself. Never NULL: a small built-in font
        /// takes the place of one that cannot be made.
        fn create_font(family: *const c_char, pixels: i32, style: i32) -> *mut c_void = 0x0C31_59FD;
        /// Draws a widget with everything on it into a new `lv_draw_buf_t`
        /// (`lv_snapshot_take`, behind a lock that all users of it share), or
        /// answers NULL. Transparent parts of an RGB565 one are black. The
        /// firmware's own pages take 21 of their pictures in that format.
        fn take_picture(object: *mut Object, format: u32) -> *mut c_void = 0x0C46_A451;
        /// Frees such a picture, and makes the image code forget it first.
        fn free_picture(picture: *mut c_void) = 0x0C46_A4C9;
        /// `lvx_page_title_set_text`: sizes, centers and, if it is too long,
        /// slides the title that the firmware draws under the clock.
        fn set_title(title: *mut Object, text: *const u8) = 0x0C37_6BBD;
        /// Answers [`SCREEN_ON`] or something smaller. The Supervisor asks it too.
        fn screen_state() -> i32 = 0x0C47_2B21;
    }

    pub const SCREEN_ON: i32 = 2;

    /// Where the firmware keeps its constants, widget classes among them.
    pub const CONSTANTS: core::ops::Range<usize> = 0x2C0A_0000..0x2C80_0000;
    /// The widget classes. Each `lv_..._create` passes its own; their names
    /// ("obj", "label", "image") are at 0x14.
    pub const PLAIN: usize = 0x2C68_BBA0;
    pub const LABEL: usize = 0x2C6C_BD3C;
    pub const IMAGE: usize = 0x2C6A_8AF4;
    /// The class of the page title; `lvx_page_title_create` passes it.
    pub const TITLE: usize = 0x2C6D_A824;

    /// `lv_global.style_refresh`, a byte. `lv_obj_class_init_obj` clears it
    /// while it applies the theme, so that not every property is taken up alone.
    pub const STYLE_REFRESH: usize = 0x200A_234C;
}

/// Style properties and values, as in LVGL 9.0. The firmware's own setters pass
/// the same numbers to `lv_obj_set_local_style_prop`.
mod style {
    pub const WIDTH: u32 = 1;
    pub const HEIGHT: u32 = 2;
    pub const X: u32 = 8;
    pub const Y: u32 = 9;
    pub const RADIUS: u32 = 12;
    pub const PAD_BOTTOM: u32 = 17;
    pub const BG_COLOR: u32 = 28;
    pub const BG_OPACITY: u32 = 29;
    pub const BG_IMAGE: u32 = 40;
    pub const BG_IMAGE_OPACITY: u32 = 41;
    /// A line along the edge, inside the widget. Without these two there is none.
    pub const BORDER_WIDTH: u32 = 48;
    pub const BORDER_COLOR: u32 = 49;
    pub const IMAGE_OPACITY: u32 = 68;
    pub const TEXT_COLOR: u32 = 88;
    pub const TEXT_FONT: u32 = 90;
    pub const TEXT_ALIGN: u32 = 94;
    /// The state a style applies in: always, or while a finger is on the widget.
    /// The firmware sets bit 5 on event 1 and clears it on events 3 and 8.
    pub const NORMAL: u32 = 0;
    pub const PRESSED: u32 = 1 << 5;
    pub const MAIN_PART: u32 = 0;
    pub const ANY_PROPERTY: u32 = 0xFF;
}

const FLAG_HIDDEN: u32 = 1;
const FLAG_CLICKABLE: u32 = 1 << 1;
/// Focus on a tap, scrolling, its two effects, scrolling with keys, snapping:
/// what a new widget can do and an item does not need.
const FLAGS_UNUSED: u32 = 1 << 2 | 1 << 4 | 1 << 5 | 1 << 6 | 1 << 11 | 1 << 12;
/// The image widget sets it to ask for a closer look at a tap; the area is enough.
const FLAG_HIT_TEST: u32 = 1 << 16;

/// Event numbers. `lv_obj_delete` sends 35; the input code sends 1 when a finger
/// comes down, 3 when it begins to scroll or slides off, 8 when it leaves, and 7
/// after a tap that did not become a scroll.
const EVENT_PRESSED: u32 = 1;
const EVENT_PRESS_LOST: u32 = 3;
const EVENT_CLICKED: u32 = 7;
const EVENT_RELEASED: u32 = 8;
const EVENT_DELETE: u32 = 35;

/// `LV_COLOR_FORMAT_RGB565`: two bytes for a pixel, like the panel.
const RGB565: u32 = 0x12;
/// So much of the band's store for pictures has to stay free for its own icons and faces.
/// Without that a card stays as it is.
const KEEP_FREE: u32 = 1 << 20;

const SCROLL_VERTICAL: u32 = 0b1100;
const LONG_DOTS: u32 = 1;
const LONG_SLIDE: u32 = 3;

/// What `lv_obj_send_event` hands to a callback.
#[repr(C)]
pub struct Event {
    /// The widget whose callback runs.
    target: *mut Object,
    _origin: *mut Object,
    code: u16,
    data: *const c_void,
}

/// The first words of every widget.
#[repr(C)]
struct Head {
    class: usize,
    parent: *mut Object,
}

/// # Safety
/// `object` must be alive.
pub unsafe fn class_of(object: *mut Object) -> usize {
    unsafe { (*object.cast::<Head>()).class }
}

/// # Safety
/// `object` must be alive.
pub unsafe fn parent_of(object: *mut Object) -> *mut Object {
    unsafe { (*object.cast::<Head>()).parent }
}

/// Fonts are made once for each size and kept: making one reads the font file.
const FONTS: usize = 12;

struct Fonts([Cell<(u8, *mut c_void)>; FONTS]);
// SAFETY: only the UI task draws.
unsafe impl Sync for Fonts {}
static SIZES: Fonts = Fonts([const { Cell::new((0, null_mut())) }; FONTS]);

/// The band's text font in `size` pixels. If more sizes are asked for than there
/// is room for, the closest one stands in.
unsafe fn font(size: u8) -> *mut c_void {
    let size = size.max(8);
    if let Some(font) = SIZES.0.iter().find(|font| font.get().0 == size) {
        return font.get().1;
    }
    if let Some(free) = SIZES.0.iter().find(|font| font.get().0 == 0) {
        let made = unsafe { firmware::create_font(c"MiSans-Regular".as_ptr(), size.into(), 0) };
        // The stand-in for a failure lies in flash. It is used, but not kept.
        if in_ram(made) {
            free.set((size, made));
        }
        return made;
    }
    let distance = |font: &&Cell<(u8, *mut c_void)>| font.get().0.abs_diff(size);
    SIZES
        .0
        .iter()
        .min_by_key(distance)
        .map_or(null_mut(), |font| font.get().1)
}

/// `lv_font_t::line_height`, the word at 12 that the label code adds up.
unsafe fn line_height(font: *mut c_void, size: u8) -> i32 {
    let size = i32::from(size);
    if font.is_null() {
        return size * 4 / 3;
    }
    let height = unsafe { font.cast::<i32>().add(3).read() };
    if (size / 2..=size * 3).contains(&height) {
        height
    } else {
        size * 4 / 3
    }
}

/// Whether a pointer can be an object of the firmware: in SRAM or in the PSRAM
/// that holds its heap, and aligned.
pub fn in_ram(pointer: *mut c_void) -> bool {
    let address = pointer.addr();
    address.is_multiple_of(4)
        && ((0x2000_0000..0x2016_0000).contains(&address)
            || (0x3C00_0000..0x3D00_0000).contains(&address))
}

/// A widget without the band's theme, which would give it a fill, a border and
/// padding.
unsafe fn create(class: usize, parent: *mut Object) -> *mut Object {
    static NO_THEME: u32 = 0;
    let object = unsafe { firmware::create(class, parent) };
    if !object.is_null() {
        unsafe { firmware::initialize(object, &NO_THEME) };
    }
    object
}

/// Gives a widget these style properties, and one for while it is pressed. Only
/// what differs is stored, and the firmware takes all of it up at once. For each
/// property alone it would, for instance, measure a text again.
///
/// A `fresh` widget needs not even that: it is waiting for its first layout,
/// which takes everything from the styles.
unsafe fn restyle(
    object: *mut Object,
    fresh: bool,
    normal: &[(u32, usize)],
    pressed: Option<(u32, usize)>,
) {
    let refresh = core::ptr::with_exposed_provenance_mut::<u8>(firmware::STYLE_REFRESH);
    let mut changed = None;
    unsafe {
        refresh.write_volatile(0);
        for &(property, value) in normal {
            let mut old = 0;
            if firmware::get_style(object, property, &mut old) != 1 || old != value {
                firmware::set_style(object, property, value, style::NORMAL);
                // For several at once, all children would be refreshed as well.
                changed = Some(changed.map_or(property, |_| style::ANY_PROPERTY));
            }
        }
        if let Some((property, value)) = pressed {
            firmware::set_style(object, property, value, style::PRESSED);
        }
        refresh.write_volatile(1);
        if let Some(property) = changed
            && !fresh
        {
            firmware::refresh_style(object, style::MAIN_PART, property);
        }
    }
}

/// The four properties that place a widget. All are small or zero, never one of
/// LVGL's special lengths, which begin at 1 << 29.
fn place(area: Area, height: i32) -> [(u32, usize); 4] {
    [
        (style::X, i32::from(area.x) as usize),
        (style::Y, i32::from(area.y) as usize),
        (style::WIDTH, area.w.max(0) as usize),
        (style::HEIGHT, height.max(0) as usize),
    ]
}

unsafe fn set_clickable(object: *mut Object, action: u32) {
    unsafe {
        if action == NONE {
            firmware::remove_flag(object, FLAG_CLICKABLE);
        } else {
            firmware::add_flag(object, FLAG_CLICKABLE);
        }
    }
}

const fn rgb(color: u32) -> usize {
    (color & 0xff_ffff) as usize
}

/// The color of a pressed box: a good sixth of the way to white.
const fn lighter(color: u32) -> u32 {
    let mut out = 0;
    let mut shift = 0;
    while shift < 24 {
        let part = color >> shift & 0xff;
        out |= (part + (0xff - part) * 3 / 16) << shift;
        shift += 8;
    }
    out
}

/// FNV-1a over everything that is visible of an item.
struct Hash(u32);

impl Hash {
    const fn new() -> Self {
        Self(0x811C_9DC5)
    }

    fn bytes(mut self, bytes: &[u8]) -> Self {
        for byte in bytes {
            self.0 = (self.0 ^ u32::from(*byte)).wrapping_mul(0x0100_0193);
        }
        self
    }

    fn word(self, word: u32) -> Self {
        self.bytes(&word.to_le_bytes())
    }

    fn area(self, area: Area) -> Self {
        let pair = |low: i16, high: i16| u32::from(low as u16) | u32::from(high as u16) << 16;
        self.word(pair(area.x, area.y)).word(pair(area.w, area.h))
    }
}

/// Tells texts apart without keeping them.
pub fn hash_text(text: &str) -> u32 {
    Hash::new().bytes(text.as_bytes()).0
}

fn hash_item(item: &Item, scene: &Scene) -> u32 {
    let hash = Hash::new();
    match *item {
        Item::Box {
            area,
            radius,
            color,
            action,
            rim,
        } => hash
            .area(area)
            .word(radius as u16 as u32)
            .word(color)
            .word(action)
            .word(rim),
        Item::Text {
            area,
            text,
            size,
            color,
            align,
            overflow,
        } => hash
            .area(area)
            .word(u32::from(size) | (align as u32) << 8 | (overflow as u32) << 16)
            .word(color)
            .bytes(scene.str(text).as_bytes()),
        Item::Image { area, path, action } => hash
            .area(area)
            .word(action)
            .bytes(scene.str(path).as_bytes()),
    }
    .0
}

const fn class_for(item: &Item) -> usize {
    match item {
        Item::Box { .. } => firmware::PLAIN,
        Item::Text { .. } => firmware::LABEL,
        Item::Image { .. } => firmware::IMAGE,
    }
}

/// What is on the screen of an item.
#[derive(Clone, Copy)]
struct Drawn {
    hash: u32,
    action: u32,
}

/// What is kept of a box that carries texts and icons.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Card {
    /// Drawn from its parts.
    Live,
    /// The same, and it stays so until it changes: there was no picture to be had.
    Refused,
    /// Its picture is the widget's background. So many items after it are hidden, and this is
    /// what the picture shows instead of the widget.
    Kept { parts: u8, edge: Edge },
}

/// The radius of a box's corners, and whether it has a rim.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Edge {
    radius: i16,
    rim: bool,
}

/// Called for a tap: the canvas's number and the item's action.
pub type Tapped = fn(number: u32, action: u32);

/// The drawing of one page. It lives in a static, because its widgets point to it.
pub struct Canvas {
    container: Cell<*mut Object>,
    tapped: Cell<Option<(Tapped, u32)>>,
    height: Cell<i16>,
    drawn: [Cell<Drawn>; MAX_ITEMS],
    cards: [Cell<Card>; MAX_ITEMS],
    /// The number of the card under the finger.
    pressed: Cell<Option<usize>>,
}

// SAFETY: only the UI task uses canvases, and it runs one callback at a time.
unsafe impl Sync for Canvas {}

impl Default for Canvas {
    fn default() -> Self {
        Self::new()
    }
}

impl Canvas {
    pub const fn new() -> Self {
        Self {
            container: Cell::new(null_mut()),
            tapped: Cell::new(None),
            height: Cell::new(0),
            drawn: [const {
                Cell::new(Drawn {
                    hash: 0,
                    action: NONE,
                })
            }; MAX_ITEMS],
            cards: [const { Cell::new(Card::Live) }; MAX_ITEMS],
            pressed: Cell::new(None),
        }
    }

    /// Whether the page this canvas draws on is still there.
    pub fn is_alive(&self) -> bool {
        !self.container.get().is_null()
    }

    /// Whether this canvas has living widgets on the page `root`.
    ///
    /// # Safety
    /// UI task only.
    pub unsafe fn is_on(&self, root: *mut Object) -> bool {
        let container = self.container.get();
        !container.is_null() && unsafe { parent_of(container) } == root
    }

    /// Starts an empty drawing on a page. If the canvas still belongs to an
    /// earlier page that is on its way out, that one is left to the firmware.
    ///
    /// # Safety
    /// UI task only; `root` must be the living root object of a page.
    pub unsafe fn open(&'static self, root: *mut Object, number: u32, tapped: Tapped) -> bool {
        self.empty();
        self.height.set(0);
        self.tapped.set(Some((tapped, number)));
        unsafe {
            let container = create(firmware::PLAIN, root);
            if container.is_null() {
                return false;
            }
            // It stays clickable, so that a finger next to the items scrolls too.
            firmware::remove_flag(container, 1 << 2);
            firmware::set_scroll_direction(container, SCROLL_VERTICAL);
            firmware::set_scrollbar(container, 0);
            let [x, y, width, height] = place(
                Area::new(0, TOP, WIDTH, HEIGHT - TOP),
                (HEIGHT - TOP).into(),
            );
            // A label measures its first text before it can be given a font.
            let look = [x, y, width, height, (style::TEXT_FONT, font(20).addr())];
            restyle(container, true, &look, None);
            let data = core::ptr::from_ref(self).cast();
            firmware::listen(container, on_event, EVENT_DELETE, data);
            self.container.set(container);
        }
        true
    }

    /// Brings the page to what `scene` describes. Does nothing without widgets.
    ///
    /// # Safety
    /// UI task only, and not from inside a callback of one of the widgets.
    pub unsafe fn draw(&'static self, scene: &Scene) {
        let container = self.container.get();
        if container.is_null() {
            return;
        }
        let items = scene.items();
        unsafe {
            // The first item that needs another widget starts over, with all that follow.
            let have = firmware::children(container) as usize;
            let same = |(index, item): (usize, &Item)| {
                let widget = firmware::child(container, index as i32);
                widget.is_null() || class_of(widget) != class_for(item)
            };
            let limit = have.min(items.len());
            let keep = items[..limit]
                .iter()
                .enumerate()
                .position(same)
                .unwrap_or(limit);
            // Whatever happens in a hidden container needs no repainting.
            if have == 0 {
                firmware::add_flag(container, FLAG_HIDDEN);
            }
            if keep < have {
                self.thaw_card_of(container, keep);
                if self.pressed.get().is_some_and(|card| card >= keep) {
                    self.pressed.set(None); // Nobody will tell when that finger leaves.
                }
            }
            for index in (keep..have).rev() {
                self.cards[index].set(Card::Live); // Its widget frees the picture.
                firmware::delete(firmware::child(container, -1));
            }
            for (index, (item, drawn)) in items.iter().zip(&self.drawn).enumerate() {
                let hash = hash_item(item, scene);
                if index < keep && drawn.get().hash == hash {
                    continue;
                }
                self.thaw_card_of(container, index);
                let widget = if index < keep {
                    firmware::child(container, index as i32)
                } else {
                    self.add(container, class_for(item))
                };
                if widget.is_null() {
                    break; // No memory. The next drawing tries again from here.
                }
                let action = dress(widget, index >= keep, item, scene);
                drawn.set(Drawn { hash, action });
            }
            self.fit(container, scene);
            if have == 0 {
                firmware::remove_flag(container, FLAG_HIDDEN);
            }
        }
    }

    /// Scrolls until this line of the scene is at the top, or the page ends.
    ///
    /// # Safety
    /// UI task only, and not from inside a callback of one of the widgets.
    pub unsafe fn show_from(&self, y: i16) {
        let container = self.container.get();
        if container.is_null() {
            return;
        }
        unsafe {
            firmware::update_layout(container);
            let up = firmware::scrolled(container) - i32::from(y);
            firmware::scroll_by(container, 0, up, 0);
            firmware::readjust_scroll(container, 0);
        }
    }

    unsafe fn add(&'static self, container: *mut Object, class: usize) -> *mut Object {
        unsafe {
            let widget = create(class, container);
            if !widget.is_null() && class != firmware::LABEL {
                firmware::remove_flag(widget, FLAGS_UNUSED | FLAG_CLICKABLE | FLAG_HIT_TEST);
                let data = core::ptr::from_ref(self).cast();
                firmware::listen(widget, on_event, EVENT_CLICKED, data);
                if class == firmware::PLAIN {
                    for event in [EVENT_PRESSED, EVENT_PRESS_LOST, EVENT_RELEASED] {
                        firmware::listen(widget, on_event, event, data);
                    }
                    firmware::listen(widget, on_box_gone, EVENT_DELETE, core::ptr::null());
                }
            }
            widget
        }
    }

    /// No widgets any more.
    fn empty(&self) {
        self.container.set(null_mut());
        self.pressed.set(None);
        for card in &self.cards {
            card.set(Card::Live);
        }
    }

    /// Makes a picture of the next card that has none, for a page that scrolls. `scene` is what
    /// was drawn last. Answers whether there was one to make.
    ///
    /// # Safety
    /// UI task only, and not from inside a callback of one of the widgets.
    pub unsafe fn keep_next(&'static self, scene: &Scene) -> bool {
        let container = self.container.get();
        if container.is_null() || !scene.scrolls() {
            return false;
        }
        let next = (0..scene.items().len()).find_map(|index| {
            let live = self.cards[index].get() == Card::Live && self.pressed.get() != Some(index);
            let parts = if live { scene.parts_on(index) } else { 0 };
            (parts != 0).then_some((index, parts))
        });
        let Some((index, parts)) = next else {
            return false;
        };
        unsafe {
            let widget = firmware::child(container, index as i32);
            // All of it has to be there; without memory some widgets may be missing.
            if widget.is_null() || firmware::children(container) as usize <= index + parts {
                return false;
            }
            let picture = picture_of(parent_of(container), scene, index, parts);
            let Item::Box { radius, rim, .. } = scene.items()[index] else {
                return false;
            };
            if picture.is_null() {
                self.cards[index].set(Card::Refused);
                return true;
            }
            let (parts, rim) = (parts as u8, rim != 0);
            let edge = Edge { radius, rim };
            self.cards[index].set(Card::Kept { parts, edge });
            let old = replace_picture(widget, picture);
            show_card(container, index, parts, edge, true);
            if !old.is_null() {
                firmware::free_picture(old);
            }
        }
        true
    }

    /// Draws all cards from their parts again and frees the pictures, for a page that leaves the
    /// screen.
    ///
    /// # Safety
    /// UI task only, and not from inside a callback of one of the widgets.
    pub unsafe fn thaw(&self) {
        let container = self.container.get();
        for index in 0..MAX_ITEMS {
            unsafe { self.thaw_card(container, index) };
        }
    }

    /// The item with this number is about to change or to go: its card is drawn from its parts.
    unsafe fn thaw_card_of(&self, container: *mut Object, index: usize) {
        for first in (0..=index).rev() {
            match self.cards[first].get() {
                Card::Live => {}
                Card::Kept { parts, .. } if first + usize::from(parts) < index => return,
                _ => return unsafe { self.thaw_card(container, first) },
            }
            if index - first >= 16 {
                return; // No card has so much on it.
            }
        }
    }

    unsafe fn thaw_card(&self, container: *mut Object, index: usize) {
        let Card::Kept { parts, edge } = self.cards[index].replace(Card::Live) else {
            return;
        };
        unsafe {
            let widget = firmware::child(container, index as i32);
            if container.is_null() || widget.is_null() {
                return;
            }
            show_card(container, index, parts, edge, false);
            let picture = replace_picture(widget, null_mut());
            if !picture.is_null() {
                firmware::free_picture(picture);
            }
        }
    }

    /// A finger comes down on a card or leaves it. The parts show that, the picture does not.
    unsafe fn press(&self, container: *mut Object, index: usize, down: bool) {
        self.pressed.set(down.then_some(index));
        if let Some(card) = self.cards.get(index)
            && let Card::Kept { parts, edge } = card.get()
        {
            unsafe { show_card(container, index, parts, edge, !down) };
        }
    }

    /// Makes the page scroll exactly as far as the scene is high.
    unsafe fn fit(&self, container: *mut Object, scene: &Scene) {
        let lowest = scene.items().iter().map(|item| match item {
            Item::Box { area, .. } | Item::Text { area, .. } | Item::Image { area, .. } => {
                area.bottom()
            }
        });
        let below = scene.height() - lowest.max().unwrap_or(0).max(0);
        unsafe {
            restyle(
                container,
                false,
                &[(style::PAD_BOTTOM, below.max(0) as usize)],
                None,
            );
            if scene.height() < self.height.replace(scene.height()) {
                // Without this a page that was scrolled down could show nothing.
                firmware::update_layout(container);
                firmware::readjust_scroll(container, 0);
            }
        }
    }
}

/// Draws a card with everything on it into a picture, or answers NULL.
unsafe fn picture_of(root: *mut Object, scene: &Scene, index: usize, parts: usize) -> *mut c_void {
    let items = &scene.items()[index..=index + parts];
    let Item::Box { area: card, .. } = items[0] else {
        return null_mut();
    };
    if band10_firmware::lvgl_free_picture_memory() < KEEP_FREE {
        return null_mut();
    }
    unsafe {
        // The same widgets once more, on a sheet that is never seen.
        let sheet = create(firmware::PLAIN, root);
        if sheet.is_null() {
            return null_mut();
        }
        firmware::add_flag(sheet, FLAG_HIDDEN);
        let at = |area: Area| Area::new(area.x - card.x, area.y - card.y, area.w, area.h);
        restyle(sheet, true, &place(at(card), card.h.into()), None);
        let mut whole = true;
        for item in items {
            let widget = create(class_for(item), sheet);
            if widget.is_null() {
                whole = false;
                break;
            }
            let mut item = *item;
            match &mut item {
                Item::Box { area, action, .. } => (*area, *action) = (at(*area), NONE),
                Item::Text { area, .. } | Item::Image { area, .. } => *area = at(*area),
            }
            dress(widget, true, &item, scene);
        }
        let picture = if whole {
            firmware::take_picture(sheet, RGB565)
        } else {
            null_mut()
        };
        firmware::delete(sheet);
        picture
    }
}

/// Sets the widget's background picture and answers the one it had.
unsafe fn replace_picture(widget: *mut Object, picture: *mut c_void) -> *mut c_void {
    let mut old = 0;
    unsafe {
        let had = firmware::get_style(widget, style::BG_IMAGE, &mut old) == 1;
        restyle(widget, false, &[(style::BG_IMAGE, picture.addr())], None);
        if had {
            core::ptr::with_exposed_provenance_mut(old)
        } else {
            null_mut()
        }
    }
}

/// Shows a card as its picture or as its parts. It has a picture either way.
unsafe fn show_card(container: *mut Object, index: usize, parts: u8, edge: Edge, picture: bool) {
    let (box_opacity, radius, picture_opacity, rim) = if picture {
        (0, 0, 0xff, 0)
    } else {
        (0xff, edge.radius.max(0) as usize, 0, RIM as usize)
    };
    let look = [
        (style::BG_OPACITY, box_opacity),
        (style::RADIUS, radius),
        (style::BG_IMAGE_OPACITY, picture_opacity),
        (style::BORDER_WIDTH, rim),
    ];
    let look = if edge.rim { &look[..] } else { &look[..3] };
    unsafe {
        restyle(firmware::child(container, index as i32), false, look, None);
        for part in index + 1..=index + usize::from(parts) {
            let part = firmware::child(container, part as i32);
            if part.is_null() || class_of(part) == firmware::PLAIN {
                continue;
            }
            if picture {
                firmware::add_flag(part, FLAG_HIDDEN);
            } else {
                firmware::remove_flag(part, FLAG_HIDDEN);
            }
        }
    }
}

/// A box takes its picture with it, also if its canvas belongs to another page by now.
unsafe extern "C" fn on_box_gone(event: *const Event) {
    if let Some(event) = unsafe { event.as_ref() } {
        let mut picture = 0;
        unsafe {
            if firmware::get_style(event.target, style::BG_IMAGE, &mut picture) == 1 && picture != 0
            {
                firmware::set_style(event.target, style::BG_IMAGE, 0, style::NORMAL);
                firmware::free_picture(core::ptr::with_exposed_provenance_mut(picture));
            }
        }
    }
}

/// Gives a widget the look of its item. Answers the item's action.
unsafe fn dress(widget: *mut Object, fresh: bool, item: &Item, scene: &Scene) -> u32 {
    match *item {
        Item::Box {
            area,
            radius,
            color,
            action,
            rim,
        } => {
            let [x, y, width, height] = place(area, area.h.into());
            let look = [
                (style::RADIUS, radius.max(0) as usize),
                (style::BG_COLOR, rgb(color)),
                (style::BG_OPACITY, 0xff),
                x,
                y,
                width,
                height,
            ];
            let pressed = (style::BG_COLOR, rgb(lighter(color)));
            unsafe {
                restyle(widget, fresh, &look, (action != NONE).then_some(pressed));
                // Hardly any box has a rim, so the others do without the two properties.
                if rim != 0 || firmware::get_style(widget, style::BORDER_WIDTH, &mut 0) == 1 {
                    let wide = if rim == 0 { 0 } else { RIM as usize };
                    let line = [
                        (style::BORDER_WIDTH, wide),
                        (style::BORDER_COLOR, rgb(rim)),
                    ];
                    restyle(widget, fresh, &line, None);
                }
                set_clickable(widget, action);
            }
            action
        }
        Item::Text {
            area,
            text,
            size,
            color,
            align,
            overflow,
        } => {
            let font = unsafe { font(size) };
            let line = unsafe { line_height(font, size) };
            let (mode, lines) = match overflow {
                Overflow::Slide if !scene.str(text).contains('\n') => (LONG_SLIDE, line),
                Overflow::Slide | Overflow::Dots => (LONG_DOTS, line),
                // Whole lines only, and dots if that is not all of it.
                Overflow::Wrap => (LONG_DOTS, line.max(area.h.into())),
            };
            let [x, y, width, height] = place(area, lines);
            let align = match align {
                Align::Left => 1,
                Align::Center => 2,
                Align::Right => 3,
            };
            let look = [
                (style::TEXT_FONT, font.addr()),
                (style::TEXT_COLOR, rgb(color)),
                (style::TEXT_ALIGN, align),
                x,
                y,
                width,
                height,
            ];
            unsafe {
                restyle(widget, fresh, &look, None);
                // With the right width the text has to be measured only once.
                firmware::refresh_size(widget);
                // Setting the mode also puts a sliding text back to its start.
                let current = widget.cast::<u8>().add(0x6C).read() & 7;
                if mode == LONG_SLIDE || u32::from(current) != mode {
                    firmware::set_long_mode(widget, mode);
                }
                firmware::set_text(widget, scene.c_str(text));
            }
            NONE
        }
        Item::Image { area, path, action } => {
            unsafe {
                let pressed = (style::IMAGE_OPACITY, 0x90);
                restyle(
                    widget,
                    fresh,
                    &place(area, area.h.into()),
                    (action != NONE).then_some(pressed),
                );
                show_image(widget, scene, path);
                set_clickable(widget, action);
            }
            action
        }
    }
}

/// Loads an image file, or shows nothing if there is no such file. The widget
/// keeps its picture in the middle, whatever its size.
unsafe fn show_image(widget: *mut Object, scene: &Scene, path: band_player_core::scene::Span) {
    let wanted = scene.str(path);
    // `lv_image_t::src`: the widget's own copy of the path.
    let shows_it = || unsafe {
        let current = widget
            .cast::<*const core::ffi::c_char>()
            .byte_add(0x34)
            .read();
        !current.is_null() && CStr::from_ptr(current).to_bytes() == wanted.as_bytes()
    };
    // Anything that does not begin like a path would be taken for something else.
    if wanted.starts_with('/') {
        if shows_it() {
            return;
        }
        unsafe { firmware::set_image(widget, scene.c_str(path)) };
        if shows_it() {
            return;
        }
    }
    unsafe { firmware::set_image(widget, core::ptr::null()) };
}

unsafe extern "C" fn on_event(event: *const Event) {
    let Some(event) = (unsafe { event.as_ref() }) else {
        return;
    };
    // SAFETY: `listen` was given a canvas, and those are never freed.
    let Some(canvas) = (unsafe { event.data.cast::<Canvas>().as_ref() }) else {
        return;
    };
    let container = canvas.container.get();
    match u32::from(event.code) {
        EVENT_DELETE if event.target == container => canvas.empty(),
        EVENT_PRESSED | EVENT_PRESS_LOST | EVENT_RELEASED
            if unsafe { parent_of(event.target) } == container =>
        {
            let index = unsafe { firmware::index(event.target) } as usize;
            unsafe { canvas.press(container, index, u32::from(event.code) == EVENT_PRESSED) };
        }
        // A page on its way out may still get taps; its widgets are not in the container.
        EVENT_CLICKED if unsafe { parent_of(event.target) } == container => {
            let index = unsafe { firmware::index(event.target) };
            let action = canvas
                .drawn
                .get(index as usize)
                .map_or(NONE, |drawn| drawn.get().action);
            if let Some((tapped, number)) = canvas.tapped.get()
                && action != NONE
            {
                tapped(number, action);
            }
        }
        _ => {}
    }
}
