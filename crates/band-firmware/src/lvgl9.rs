//! What of the drawing code depends on LVGL's version: LVGL 9, on all bands but the 9 Pro.

use core::ffi::c_void;

use crate::screen::Object;

/// What `lv_obj_send_event` hands to a callback.
#[repr(C)]
pub struct Event {
    /// The widget whose callback runs.
    pub target: *mut Object,
    _origin: *mut Object,
    code: u16,
    pub data: *const c_void,
}

impl Event {
    pub fn code(&self) -> u32 {
        self.code.into()
    }
}

/// Style properties, as in LVGL 9.0. The firmware's own setters pass the same numbers to
/// `lv_obj_set_local_style_prop`.
pub mod style {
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
    pub const ANY_PROPERTY: u32 = 0xFF;
}

/// A color as a style wants it: red, green and blue.
pub const fn color(rgb: u32) -> usize {
    (rgb & 0xff_ffff) as usize
}

/// `lv_font_t::line_height`, the word at 12 that the label code adds up.
///
/// # Safety
/// `font` must come from [`create_font`](crate::screen::create_font).
pub unsafe fn line_height(font: *mut c_void) -> i32 {
    unsafe { font.cast::<i32>().add(3).read() }
}

/// Where a label keeps how it treats long texts, and an image the path of its file.
pub(crate) const LABEL_MODE: usize = 0x6C;
pub(crate) const IMAGE_FILE: usize = 0x34;

/// Runs the constructors of a new widget. A zero in the first byte of the options leaves out the
/// band's theme; the firmware does that itself at 0x0C40B556.
pub(crate) unsafe fn without_theme(object: *mut Object) {
    static NO_THEME: u32 = 0;
    call!(
        INITIALIZE,
        unsafe extern "C" fn(*mut Object, *const u32),
        object,
        &NO_THEME
    )
}

/// A picture file with 32 bits a pixel begins with what the phone sends and the icons have: LVGL
/// 9's own 12 bytes.
pub fn picture_head(_head: &[u8; 12]) -> Option<[u8; 4]> {
    None
}

/// LVGL 9 keeps a picture in the middle of its widget by itself.
///
/// # Safety
/// None is needed here.
pub unsafe fn picture_margins(_image: *mut Object, _width: i32, _height: i32) -> Option<Margins> {
    None
}

/// Style properties with the numbers of pixels to leave free at each side.
pub type Margins = [(u32, usize); 4];
