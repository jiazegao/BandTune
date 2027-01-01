//! What of the drawing code depends on LVGL's version: this band has LVGL 8.3. The functions are
//! the same as on the other bands, most of the numbers are not.

use core::ffi::c_void;

use crate::screen::Object;

/// What `lv_event_send` hands to a callback.
#[repr(C)]
pub struct Event {
    _origin: *mut Object,
    /// The widget whose callback runs.
    pub target: *mut Object,
    code: u8,
    pub data: *const c_void,
}

impl Event {
    pub fn code(&self) -> u32 {
        // The highest bit tells that the callback comes before the widget's own.
        (self.code & 0x7f).into()
    }
}

/// Style properties, as in LVGL 8.3. The firmware's own setters, from 0x0c242eca on, pass the same
/// numbers to `lv_obj_set_local_style_prop`.
pub mod style {
    pub const WIDTH: u32 = 1;
    pub const HEIGHT: u32 = 4;
    pub const X: u32 = 7;
    pub const Y: u32 = 8;
    pub const RADIUS: u32 = 11;
    pub const PAD_BOTTOM: u32 = 17;
    pub const BG_COLOR: u32 = 32;
    pub const BG_OPACITY: u32 = 33;
    pub const BG_IMAGE: u32 = 40;
    pub const BG_IMAGE_OPACITY: u32 = 41;
    /// A line along the edge, inside the widget. Without these two there is none.
    pub const BORDER_WIDTH: u32 = 50;
    pub const BORDER_COLOR: u32 = 48;
    pub const IMAGE_OPACITY: u32 = 70;
    pub const TEXT_COLOR: u32 = 85;
    pub const TEXT_FONT: u32 = 87;
    pub const TEXT_ALIGN: u32 = 91;
    pub const ANY_PROPERTY: u32 = 0xFFFF;
}

/// A color as a style wants it: a pixel, with its opacity in the highest byte.
pub const fn color(rgb: u32) -> usize {
    (0xff00_0000 | rgb & 0xff_ffff) as usize
}

/// `lv_font_t::line_height`, the half-word after the two functions.
///
/// # Safety
/// `font` must come from [`create_font`](crate::screen::create_font).
pub unsafe fn line_height(font: *mut c_void) -> i32 {
    i32::from(unsafe { font.cast::<i16>().add(4).read() })
}

/// Where a label keeps how it treats long texts, and an image the path of its file.
pub(crate) const LABEL_MODE: usize = 0x50;
pub(crate) const IMAGE_FILE: usize = 0x24;

/// Runs the constructors of a new widget. Here they always bring the band's theme along, so its
/// styles are taken off again.
pub(crate) unsafe fn without_theme(object: *mut Object) {
    /// Every part and every state.
    const ANY: u32 = 0x0f_ffff;
    call!(INITIALIZE, unsafe extern "C" fn(*mut Object), object);
    call!(
        REMOVE_STYLE,
        unsafe extern "C" fn(*mut Object, *const c_void, u32),
        object,
        core::ptr::null(),
        ANY
    )
}

/// What a picture file with 32 bits a pixel begins with on this band, `lv_img_header_t`, in place
/// of LVGL 9's 12 bytes. The pixels are the same.
pub fn picture_head(head: &[u8; 12]) -> Option<[u8; 4]> {
    const TRUE_COLOR_ALPHA: u32 = 5;
    let [_, _, _, _, w0, w1, h0, h1, ..] = *head;
    let side = |low, high| u32::from(u16::from_le_bytes([low, high])) & 0x7ff;
    Some((TRUE_COLOR_ALPHA | side(w0, w1) << 10 | side(h0, h1) << 21).to_le_bytes())
}

/// LVGL 8 fills a widget that is larger than its picture with more copies of it, as far as the
/// padding lets it. So the padding has to leave just the middle. Answers what to set for a widget
/// of this size, or `None` if it shows nothing.
///
/// # Safety
/// `image` must be a living image.
pub unsafe fn picture_margins(image: *mut Object, width: i32, height: i32) -> Option<Margins> {
    const PAD_TOP: u32 = 16;
    const PAD_BOTTOM: u32 = 17;
    const PAD_LEFT: u32 = 18;
    const PAD_RIGHT: u32 = 19;
    /// `lv_img_t`: the size of the picture.
    const SIZE: usize = 0x2C;
    let [wide, high] = unsafe { image.byte_add(SIZE).cast::<[i16; 2]>().read() }.map(i32::from);
    if wide <= 0 || high <= 0 {
        return None;
    }
    let (across, down) = ((width - wide).max(0), (height - high).max(0));
    let (left, top) = (across / 2, down / 2);
    Some([
        (PAD_LEFT, left as usize),
        (PAD_RIGHT, (across - left) as usize),
        (PAD_TOP, top as usize),
        (PAD_BOTTOM, (down - top) as usize),
    ])
}

/// Style properties with the numbers of pixels to leave free at each side.
pub type Margins = [(u32, usize); 4];
