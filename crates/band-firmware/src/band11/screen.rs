//! What the player draws with: LVGL 9.1 inside the firmware of the Band 11.
//!
//! The names are those of the Band 10. Where this firmware has no function of the same kind, the
//! widgets themselves are read: their first words are the class, the parent and a record with the
//! list of children (word 0), how far the widget is scrolled (word 9) and how many children there
//! are (the half-word at 48).

use core::ffi::{c_char, c_void};
use core::ptr::null_mut;
use core::sync::atomic::Ordering;

use super::{CLASSES, class_of_kind};
use crate::{Kind, fw, in_ram};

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
    /// `lv_obj_delete`.
    fn delete(object: *mut Object) = DELETE;
    /// `lv_obj_add_flag`.
    fn add_flag(object: *mut Object, flags: u32) = ADD_FLAG;
    /// `lv_obj_remove_flag`.
    fn remove_flag(object: *mut Object, flags: u32) = REMOVE_FLAG;
    /// `lv_obj_set_local_style_prop`.
    fn set_style(object: *mut Object, property: u32, value: usize, state: u32) = SET_STYLE;
    /// `lv_obj_refresh_style`.
    fn refresh_style(object: *mut Object, part: u32, property: u32) = REFRESH_STYLE;
    /// `lv_obj_update_layout`.
    fn update_layout(object: *mut Object) = UPDATE_LAYOUT;
    /// `lv_obj_set_scroll_dir`.
    fn set_scroll_direction(object: *mut Object, directions: u32) = SET_SCROLL_DIRECTION;
    /// `lv_obj_set_scrollbar_mode`.
    fn set_scrollbar(object: *mut Object, mode: u32) = SET_SCROLLBAR;
    /// `lv_obj_scroll_by`: a positive number goes up; it knows no ends.
    fn scroll_by(object: *mut Object, right: i32, up: i32, animated: u32) = SCROLL_BY;
    /// `lv_label_set_text`: copies the text.
    fn set_text(label: *mut Object, text: *const u8) = SET_TEXT;
    /// `lv_label_set_long_mode`.
    fn set_long_mode(label: *mut Object, mode: u32) = SET_LONG_MODE;
    /// `lv_image_set_src`.
    fn set_image(image: *mut Object, path: *const u8) = SET_IMAGE;
    /// Makes a font: the same three arguments as on the Band 10.
    fn create_font(family: *const c_char, pixels: i32, style: i32) -> *mut c_void = CREATE_FONT;
    /// Draws a widget with everything on it into a new picture, or answers NULL.
    fn take_picture(object: *mut Object, format: u32) -> *mut c_void = TAKE_PICTURE;
}

/// `lv_obj_add_event_cb`.
///
/// # Safety
/// Only on the UI task, with live objects.
pub unsafe fn listen(
    object: *mut Object,
    call: unsafe extern "C" fn(*const Event),
    code: u32,
    data: *const c_void,
) {
    type Call = unsafe extern "C" fn(*const Event);
    call!(
        LISTEN,
        unsafe extern "C" fn(*mut Object, Call, u32, *const c_void) -> *mut c_void,
        object,
        call,
        code,
        data
    );
}

/// Frees a picture, once the graphics chip has drawn everything that shows it.
///
/// # Safety
/// Only on the UI task; `picture` must come from [`take_picture`].
pub unsafe fn free_picture(picture: *mut c_void) {
    call!(GPU_FINISH, unsafe extern "C" fn() -> i32);
    call!(FREE_PICTURE, unsafe extern "C" fn(*mut c_void), picture)
}

/// The value of a property that counts now, whoever set it: for what the player sets, and for
/// what it leaves alone, that comes to the same. Always answers 1.
///
/// # Safety
/// Only on the UI task, with live objects.
pub unsafe fn get_style(object: *mut Object, property: u32, value: *mut usize) -> u32 {
    let now = call!(
        GET_STYLE,
        unsafe extern "C" fn(*mut Object, u32, u32) -> usize,
        object,
        0,
        property
    );
    unsafe { value.write(now) };
    1
}

/// The next layout finds the size.
///
/// # Safety
/// None is needed here.
pub unsafe fn refresh_size(_object: *mut Object) -> u32 {
    0
}

/// The record behind a widget with its children, or NULL while it has none.
unsafe fn record_of(object: *mut Object) -> *mut u8 {
    unsafe { object.cast::<*mut u8>().add(2).read() }
}

unsafe fn children_of<'a>(parent: *mut Object) -> &'a [*mut Object] {
    unsafe {
        let record = record_of(parent);
        if record.is_null() {
            return &[];
        }
        let (list, count) = (
            record.cast::<*const *mut Object>().read(),
            record.add(48).cast::<u16>().read(),
        );
        if list.is_null() {
            return &[];
        }
        core::slice::from_raw_parts(list, count.into())
    }
}

/// `lv_obj_get_child`: -1 is the last one.
///
/// # Safety
/// `parent` must be alive.
pub unsafe fn child(parent: *mut Object, index: i32) -> *mut Object {
    let all = unsafe { children_of(parent) };
    let place = if index < 0 {
        all.len().wrapping_sub(index.unsigned_abs() as usize)
    } else {
        index as usize
    };
    all.get(place).copied().unwrap_or(null_mut())
}

/// # Safety
/// `parent` must be alive.
pub unsafe fn children(parent: *mut Object) -> u32 {
    unsafe { children_of(parent) }.len() as u32
}

/// The place among the parent's children, -1 if there is none.
///
/// # Safety
/// `object` must be alive.
pub unsafe fn index(object: *mut Object) -> i32 {
    unsafe {
        let parent = parent_of(object);
        if parent.is_null() {
            return -1;
        }
        let place = children_of(parent).iter().position(|one| *one == object);
        place.map_or(-1, |place| place as i32)
    }
}

/// How far the page has been scrolled down.
///
/// # Safety
/// `object` must be alive.
pub unsafe fn scrolled(object: *mut Object) -> i32 {
    unsafe {
        let record = record_of(object);
        if record.is_null() {
            0
        } else {
            -record.add(36).cast::<i32>().read()
        }
    }
}

/// Brings a page back that is scrolled beyond its end. `lv_obj_scroll_to_y` stays inside.
///
/// # Safety
/// Only on the UI task, with live objects.
pub unsafe fn readjust_scroll(object: *mut Object, animated: u32) {
    call!(
        SCROLL_TO_Y,
        unsafe extern "C" fn(*mut Object, i32, u32),
        object,
        scrolled(object),
        animated
    )
}

/// A new widget without the band's theme, which would give it a fill, a border and padding.
///
/// # Safety
/// Only on the UI task; `parent` must be alive.
pub unsafe fn make(kind: Kind, parent: *mut Object) -> *mut Object {
    // A related firmware reads options from a second argument, so there is always one.
    type Create = unsafe extern "C" fn(*mut Object, *const c_void) -> *mut Object;
    let none = core::ptr::null();
    let object = match kind {
        Kind::Plain => call!(CREATE_PLAIN, Create, parent, none),
        Kind::Label => call!(CREATE_LABEL, Create, parent, none),
        Kind::Image => call!(CREATE_IMAGE, Create, parent, none),
    };
    if !object.is_null() {
        call!(REMOVE_STYLES, unsafe extern "C" fn(*mut Object), object);
        let class = unsafe { class_of(object) };
        CLASSES[kind as usize].store(class as u32, Ordering::Relaxed);
    }
    object
}

/// Whether `make` made the widget as one of this kind.
///
/// # Safety
/// `object` must be alive.
pub unsafe fn is(object: *mut Object, kind: Kind) -> bool {
    unsafe { class_of(object) == class_of_kind(kind) }
}

/// # Safety
/// `object` must be alive.
unsafe fn class_of(object: *mut Object) -> usize {
    unsafe { object.cast::<usize>().read() }
}

/// # Safety
/// `object` must be alive.
pub unsafe fn parent_of(object: *mut Object) -> *mut Object {
    unsafe { object.cast::<*mut Object>().add(1).read() }
}

/// Whether there is a widget at this address.
///
/// # Safety
/// Only on the UI task.
pub unsafe fn is_widget(object: *mut Object) -> bool {
    in_ram(object) && fw::CONSTANTS.contains(&unsafe { class_of(object) })
}

/// The title of a page, if it has one.
///
/// # Safety
/// `record` must be what the Supervisor keeps of a page, a `canopus_ui_host_view`, and `root` the
/// page's widget.
pub unsafe fn title_of(record: *mut *mut Object, root: *mut Object) -> *mut Object {
    unsafe {
        let title = record.add(6).read();
        if is_widget(title) && parent_of(title) == root {
            title
        } else {
            null_mut()
        }
    }
}

/// The Supervisor makes a new drawing each time that a page comes to the screen.
pub const TITLE_EVERY_TIME: bool = true;

/// The title is made of an icon and a label; the label is in the word at 0x38.
///
/// # Safety
/// `title` must come from [`title_of`].
pub unsafe fn set_title(title: *mut Object, text: *const u8) {
    unsafe {
        let label = title.cast::<*mut Object>().byte_add(0x38).read();
        if is_widget(label) {
            set_text(label, text);
        }
    }
}

/// Where a label keeps it is not known for this firmware.
///
/// # Safety
/// None is needed here.
pub unsafe fn long_mode(_label: *mut Object) -> Option<u32> {
    None
}

/// Whether an image shows this file. Where the widget keeps its copy of the path is not known for
/// this firmware, so it is looked for behind the part that all widgets have.
///
/// # Safety
/// `image` must be a living image.
pub unsafe fn shows(image: *mut Object, path: &[u8]) -> bool {
    (0x24..0x80).step_by(4).any(|place| unsafe {
        let text = image.cast::<*mut u8>().byte_add(place).read();
        in_ram(text.cast())
            && path
                .iter()
                .enumerate()
                .all(|(at, letter)| text.add(at).read() == *letter)
            && text.add(path.len()).read() == 0
    })
}

/// Whether the screen is on, and not only the clock that is always there.
pub fn is_lit() -> bool {
    const ON: u8 = 2;
    // SAFETY: a byte of the firmware's own data, there since it started.
    unsafe { (fw::SCREEN_STATE as *const u8).read_volatile() == ON }
}

/// So that not every property is taken up alone.
///
/// # Safety
/// Only on the UI task, and back on before anything else happens.
pub unsafe fn refresh_styles(on: bool) {
    unsafe { (fw::STYLE_REFRESH as *mut u8).write_volatile(on.into()) };
}

/// The number of the event that a widget is deleted.
pub const DELETED: u32 = 36;
