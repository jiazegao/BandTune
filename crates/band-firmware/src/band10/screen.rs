//! What the player draws with: LVGL 9.0 inside firmware 3.1.33.
//!
//! Many records of this target's symbol files that look right are not (`lvx_object_delete` is
//! `strlen` there), so each one was identified again by what its code does. "Names itself" means
//! that it logs its own name and source file. All were then run in the emulator.

use core::ffi::{CStr, c_char, c_void};

use crate::Kind;

/// Any widget: `lv_obj_t`.
pub type Object = c_void;

/// What `lv_obj_send_event` hands to a callback.
#[repr(C)]
pub struct Event {
    /// The widget whose callback runs.
    pub target: *mut Object,
    _origin: *mut Object,
    pub code: u16,
    pub data: *const c_void,
}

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
    fn listen(object: *mut Object, call: unsafe extern "C" fn(*const Event), code: u32, data: *const c_void) = 0x0C26_8965;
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
    /// Answers 2 when the screen is on, or something smaller. The Supervisor asks it too.
    fn screen_state() -> i32 = 0x0C47_2B21;
}

/// A new widget without the band's theme, which would give it a fill, a border and padding.
///
/// # Safety
/// Only on the UI task; `parent` must be alive.
pub unsafe fn make(kind: Kind, parent: *mut Object) -> *mut Object {
    static NO_THEME: u32 = 0;
    let object = unsafe { create(class_for(kind), parent) };
    if !object.is_null() {
        unsafe { initialize(object, &NO_THEME) };
    }
    object
}

/// Whether `make` made the widget as one of this kind.
///
/// # Safety
/// `object` must be alive.
pub unsafe fn is(object: *mut Object, kind: Kind) -> bool {
    unsafe { class_of(object) == class_for(kind) }
}

const fn class_for(kind: Kind) -> usize {
    match kind {
        Kind::Plain => PLAIN,
        Kind::Label => LABEL,
        Kind::Image => IMAGE,
    }
}

/// The first words of every widget.
#[repr(C)]
struct Head {
    class: usize,
    parent: *mut Object,
}

/// # Safety
/// `object` must be alive.
unsafe fn class_of(object: *mut Object) -> usize {
    unsafe { (*object.cast::<Head>()).class }
}

/// # Safety
/// `object` must be alive.
pub unsafe fn parent_of(object: *mut Object) -> *mut Object {
    unsafe { (*object.cast::<Head>()).parent }
}

/// Whether there is a widget at this address.
///
/// # Safety
/// Only on the UI task.
pub unsafe fn is_widget(object: *mut Object) -> bool {
    crate::in_ram(object) && CONSTANTS.contains(&unsafe { class_of(object) })
}

/// The title of a page, if it has one.
///
/// # Safety
/// `record` must be what the Supervisor keeps of a page, and `root` the page's widget.
pub unsafe fn title_of(record: *mut *mut Object, root: *mut Object) -> *mut Object {
    unsafe {
        let title = record.add(2).read();
        if is_widget(title) && class_of(title) == TITLE && parent_of(title) == root {
            title
        } else {
            core::ptr::null_mut()
        }
    }
}

/// The Supervisor makes a new drawing for each page, and keeps it until the page closes.
pub const TITLE_EVERY_TIME: bool = false;

/// How a label treats a text that is too long.
///
/// # Safety
/// `label` must be a living label.
pub unsafe fn long_mode(label: *mut Object) -> Option<u32> {
    Some(u32::from(
        unsafe { label.cast::<u8>().add(0x6C).read() } & 7,
    ))
}

/// Whether an image shows this file: `lv_image_t::src`, the widget's own copy of the path.
///
/// # Safety
/// `image` must be a living image.
pub unsafe fn shows(image: *mut Object, path: &[u8]) -> bool {
    unsafe {
        let current = image.cast::<*const c_char>().byte_add(0x34).read();
        !current.is_null() && CStr::from_ptr(current).to_bytes() == path
    }
}

/// Whether the screen is on, and not only the clock that is always there.
pub fn is_lit() -> bool {
    const ON: i32 = 2;
    unsafe { screen_state() == ON }
}

/// So that not every property is taken up alone, see [`STYLE_REFRESH`].
///
/// # Safety
/// Only on the UI task, and back on before anything else happens.
pub unsafe fn refresh_styles(on: bool) {
    let refresh = core::ptr::with_exposed_provenance_mut::<u8>(STYLE_REFRESH);
    unsafe { refresh.write_volatile(on.into()) };
}

/// The number of the event that a widget is deleted.
pub const DELETED: u32 = 35;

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
