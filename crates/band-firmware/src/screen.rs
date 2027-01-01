//! What the player draws with: LVGL 9 inside the firmware.
//!
//! Each function was identified in firmware 3.1.33 of the Band 10 by what its code does; "names
//! itself" means that it logs its own name and source file. The other firmwares have the same
//! functions in other places. All were then run in the emulator.

use core::ffi::{CStr, c_char, c_void};

use crate::{Kind, fw};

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
    ($($(#[$doc:meta])* fn $name:ident($($arg:ident: $type:ty),*) $(-> $result:ty)? = $address:ident;)*) => {$(
        $(#[$doc])*
        ///
        /// # Safety
        /// Only on the UI task, with live objects.
        pub unsafe fn $name($($arg: $type),*) $(-> $result)? {
            call!($address, unsafe extern "C" fn($($type),*) $(-> $result)? $(, $arg)*)
        }
    )*};
}

functions! {
    /// `lv_obj_class_create_obj`. Names itself.
    fn create(class: usize, parent: *mut Object) -> *mut Object = CREATE;
    /// `lv_obj_class_init_obj`: runs the constructors and tells the parent
    /// (events 36 and 37). A zero in the first byte of `options` leaves out
    /// the band's theme; the firmware does that itself at 0x0C40B556.
    fn initialize(object: *mut Object, options: *const u32) = INITIALIZE;
    /// `lv_obj_delete`. Names itself; sends the event [`DELETED`] first. 284 callers.
    fn delete(object: *mut Object) = DELETE;
    /// `lv_obj_get_child`: indexes the parent's list; -1 is the last one.
    fn child(parent: *mut Object, index: i32) -> *mut Object = CHILD;
    /// `lv_obj_get_child_count`: the length of the same list.
    fn children(parent: *mut Object) -> u32 = CHILDREN;
    /// `lv_obj_get_index`. Names itself.
    fn index(object: *mut Object) -> i32 = INDEX;
    /// `lv_obj_add_flag`: sets bits of the word at 0x2C.
    fn add_flag(object: *mut Object, flags: u32) = ADD_FLAG;
    /// `lv_obj_remove_flag`: clears them.
    fn remove_flag(object: *mut Object, flags: u32) = REMOVE_FLAG;
    /// `lv_obj_set_local_style_prop`: every `lv_obj_set_style_...` ends here,
    /// and so do `lv_obj_set_pos` and `lv_obj_set_size` (1, 2, 8 and 9).
    fn set_style(object: *mut Object, property: u32, value: usize, state: u32) = SET_STYLE;
    /// `lv_obj_refresh_style`: takes up changed styles. Does nothing while
    /// [`STYLE_REFRESH`](crate::STYLE_REFRESH) is 0.
    fn refresh_style(object: *mut Object, part: u32, property: u32) = REFRESH_STYLE;
    /// `lv_obj_refr_size`: takes the size from the styles now instead of with
    /// the next layout, which calls it as well. Sends event 43 if it differs.
    fn refresh_size(object: *mut Object) -> u32 = REFRESH_SIZE;
    /// `lv_obj_add_event_cb`.
    fn listen(object: *mut Object, call: unsafe extern "C" fn(*const Event), code: u32, data: *const c_void) = LISTEN;
    /// `lv_obj_set_scroll_dir`.
    fn set_scroll_direction(object: *mut Object, directions: u32) = SET_SCROLL_DIRECTION;
    /// `lv_obj_set_scrollbar_mode`.
    fn set_scrollbar(object: *mut Object, mode: u32) = SET_SCROLLBAR;
    /// `lv_obj_update_layout`: walks up to the screen, then lays it out.
    fn update_layout(object: *mut Object) = UPDATE_LAYOUT;
    /// `lv_obj_get_scroll_y`: how far the page has been scrolled down.
    fn scrolled(object: *mut Object) -> i32 = SCROLLED;
    /// `lv_obj_scroll_by`, which the next function ends with: a positive
    /// number goes up. Stops both scroll animations; knows no ends.
    fn scroll_by(object: *mut Object, right: i32, up: i32, animated: u32) = SCROLL_BY;
    /// `lv_obj_readjust_scroll`: the layout calls it after a child was deleted.
    fn readjust_scroll(object: *mut Object, animated: u32) = READJUST_SCROLL;
    /// `lv_label_set_text`: copies the text.
    fn set_text(label: *mut Object, text: *const u8) = SET_TEXT;
    /// `lv_label_set_long_mode`: stops both scroll animations, takes back the
    /// dots, then sets the lowest 3 bits of the byte at 0x6C. 785 callers.
    fn set_long_mode(label: *mut Object, mode: u32) = SET_LONG_MODE;
    /// `lv_image_set_src`. Names itself. Leaves everything as it was if the
    /// file cannot be read; NULL empties the widget.
    fn set_image(image: *mut Object, path: *const u8) = SET_IMAGE;
    /// `lvx_font_create`. Names itself. Never NULL: a small built-in font
    /// takes the place of one that cannot be made.
    fn create_font(family: *const c_char, pixels: i32, style: i32) -> *mut c_void = CREATE_FONT;
    /// Draws a widget with everything on it into a new `lv_draw_buf_t`
    /// (`lv_snapshot_take`, behind a lock that all users of it share), or
    /// answers NULL. Transparent parts of an RGB565 one are black. The
    /// firmware's own pages take 21 of their pictures in that format.
    fn take_picture(object: *mut Object, format: u32) -> *mut c_void = TAKE_PICTURE;
    /// Frees such a picture, and makes the image code forget it first.
    fn free_picture(picture: *mut c_void) = FREE_PICTURE;
    /// `lvx_page_title_set_text`: sizes, centers and, if it is too long,
    /// slides the title that the firmware draws under the clock.
    fn set_title(title: *mut Object, text: *const u8) = SET_TITLE;
    /// Answers 2 when the screen is on, or something smaller. The Supervisor asks it too.
    fn screen_state() -> i32 = SCREEN_STATE;
}

/// `lv_obj_get_local_style_prop`: answers 1 if the property is set on the widget itself;
/// `lv_obj_set_x` uses it like that.
///
/// # Safety
/// Only on the UI task, with live objects.
pub unsafe fn get_style(object: *mut Object, property: u32, value: *mut usize) -> u32 {
    // Most firmwares have a copy for the normal state only, and do not look at the last argument.
    const NORMAL: u32 = 0;
    call!(
        GET_STYLE,
        unsafe extern "C" fn(*mut Object, u32, *mut usize, u32) -> u32,
        object,
        property,
        value,
        NORMAL
    )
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
        Kind::Plain => fw::PLAIN,
        Kind::Label => fw::LABEL,
        Kind::Image => fw::IMAGE,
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
    crate::in_ram(object) && fw::CONSTANTS.contains(&unsafe { class_of(object) })
}

/// The title of a page, if it has one.
///
/// # Safety
/// `record` must be what the Supervisor keeps of a page, and `root` the page's widget.
pub unsafe fn title_of(record: *mut *mut Object, root: *mut Object) -> *mut Object {
    unsafe {
        let title = record.add(fw::TITLE_WORD).read();
        if is_widget(title) && class_of(title) == fw::TITLE && parent_of(title) == root {
            title
        } else {
            core::ptr::null_mut()
        }
    }
}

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

/// So that not every property is taken up alone, see [`STYLE_REFRESH`](crate::STYLE_REFRESH).
///
/// # Safety
/// Only on the UI task, and back on before anything else happens.
pub unsafe fn refresh_styles(on: bool) {
    let refresh = core::ptr::with_exposed_provenance_mut::<u8>(fw::STYLE_REFRESH);
    unsafe { refresh.write_volatile(on.into()) };
}

pub use fw::{DELETED, TITLE_EVERY_TIME};
