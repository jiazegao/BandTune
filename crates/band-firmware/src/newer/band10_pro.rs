//! What only the Band 10 Pro has. Most of it is from `band10_pro.rs` in Canopus's
//! `canopus-target-private` (AGPL-3.0), with which the original module plays on real bands.

use super::*;

pub unsafe fn bt_adapter_get_state(adapter: *mut c_void) -> i32 {
    call!(
        BT_ADAPTER_GET_STATE,
        unsafe extern "C" fn(*mut c_void) -> i32,
        adapter
    )
}
pub unsafe fn bt_discovery_start(adapter: *mut c_void, timeout: i32) -> i32 {
    call!(
        BT_DISCOVERY_START,
        unsafe extern "C" fn(*mut c_void, i32) -> i32,
        adapter,
        timeout
    )
}
pub unsafe fn bt_discovery_stop(adapter: *mut c_void) -> i32 {
    call!(
        BT_DISCOVERY_STOP,
        unsafe extern "C" fn(*mut c_void) -> i32,
        adapter
    )
}
pub unsafe fn bt_adapter_set_scan_mode(scan_mode: i32, bondable: i32) -> i32 {
    call!(
        BT_SET_SCAN_MODE,
        unsafe extern "C" fn(i32, i32) -> i32,
        scan_mode,
        bondable
    )
}
pub unsafe fn bt_adapter_get_scan_mode() -> i32 {
    call!(BT_GET_SCAN_MODE, unsafe extern "C" fn() -> i32)
}
pub unsafe fn bt_pair_request_reply(adapter: *mut c_void, address: *const u8, accept: i32) -> i32 {
    call!(
        BT_PAIR_REQUEST_REPLY,
        unsafe extern "C" fn(*mut c_void, *const u8, i32) -> i32,
        adapter,
        address,
        accept
    )
}
pub unsafe fn bt_pair_display_reply(
    adapter: *mut c_void,
    address: *const u8,
    transport: i32,
    accept: i32,
) -> i32 {
    call!(
        BT_PAIR_DISPLAY_REPLY,
        unsafe extern "C" fn(*mut c_void, *const u8, i32, i32) -> i32,
        adapter,
        address,
        transport,
        accept
    )
}
pub unsafe fn bt_get_bond_state(address: *const u8) -> u32 {
    call!(
        BT_GET_BOND_STATE,
        unsafe extern "C" fn(*const u8) -> u32,
        address
    )
}
pub unsafe fn bt_get_pairing_state(address: *const u8, transport: u32) -> u32 {
    call!(
        BT_GET_PAIRING_STATE,
        unsafe extern "C" fn(*const u8, u32) -> u32,
        address,
        transport
    )
}
pub unsafe fn bt_create_bond(address: *const u8, transport: u32) -> i32 {
    call!(
        BT_CREATE_BOND,
        unsafe extern "C" fn(*const u8, u32) -> i32,
        address,
        transport
    )
}
pub unsafe fn bt_remove_bond(address: *const u8, transport: u32) -> i32 {
    call!(
        BT_REMOVE_BOND,
        unsafe extern "C" fn(*const u8, u32) -> i32,
        address,
        transport
    )
}

pub(crate) const TIMERS_HAVE_NAMES: bool = true;

/// The band's own callback table: one more entry than on the Band 10.
const STOCK_CALLBACK_WORDS: usize = CALLBACK_WORDS;

/// Once a phone is bound, the band's own callback refuses every other address, headphones
/// included. So it gets a copy of its table in which `replacement` answers, registered and
/// removed with the firmware's own functions.
pub unsafe fn bt_install_pair_request_filter(
    replacement: PairRequestCallback,
) -> Result<Option<PairRequestFilter>, PairRequestFilterError> {
    // Every client has its own list, and the band's own one is not that of the function.
    let adapter = unsafe { core::ptr::read_volatile(BT_SHARED_ADAPTER as *const *mut c_void) };
    let handle = CORE_BT_REGISTRATION_HANDLE as *mut u32;
    let original = unsafe { core::ptr::read_volatile(handle) };
    if adapter.is_null() || original == 0 {
        return Ok(None);
    }
    let node = original as usize as *const u32;
    let (cookie, live) = unsafe {
        (
            core::ptr::read_volatile(node),
            core::ptr::read_volatile(node.add(1)) as usize,
        )
    };
    if live == 0 {
        return Err(PairRequestFilterError::DescriptorUnavailable);
    }
    let stock = STOCK_BT_CALLBACK_DESCRIPTOR as *const u32;
    if cookie != 0 || live != stock as usize {
        return Err(PairRequestFilterError::DescriptorMismatch);
    }
    if unsafe { core::ptr::read_volatile(stock.add(CALLBACK_PAIR_REQUEST)) }
        != CORE_BT_PAIR_REQUEST_CALLBACK as u32
    {
        return Err(PairRequestFilterError::PairSlotMismatch);
    }
    unsafe {
        let copy = bt_alloc((STOCK_CALLBACK_WORDS * 4) as u32).cast::<u32>();
        if copy.is_null() {
            return Err(PairRequestFilterError::Allocation);
        }
        core::ptr::copy_nonoverlapping(stock, copy, STOCK_CALLBACK_WORDS);
        *copy.add(CALLBACK_PAIR_REQUEST) = replacement as *const () as usize as u32;
        let registration = bt_adapter_register(adapter, copy);
        if registration == 0 {
            bt_free(copy.cast());
            return Err(PairRequestFilterError::Registration);
        }
        if bt_adapter_unregister(adapter, original) == 0 {
            if bt_adapter_unregister(adapter, registration) != 0 {
                bt_free(copy.cast());
            }
            return Err(PairRequestFilterError::Registration);
        }
        // When the band's own client ends, it takes out whatever this word names.
        core::ptr::write_volatile(handle, registration);
        Ok(Some(PairRequestFilter {
            allocation: copy as usize,
            registration,
        }))
    }
}
pub unsafe fn bt_forward_pair_request(cookie: *mut c_void, address: *const u8) -> i32 {
    call!(
        CORE_BT_PAIR_REQUEST_CALLBACK,
        unsafe extern "C" fn(*mut c_void, *const u8) -> i32,
        cookie,
        address
    )
}

pub unsafe fn bt_buffer_new(length: u16, headroom: u16) -> *mut StockBuffer {
    call!(
        BT_BUFFER_NEW,
        unsafe extern "C" fn(u16, u16) -> *mut StockBuffer,
        length,
        headroom
    )
}

/// How much is left for pictures of cards is not known for this band, so there are none.
pub fn lvgl_free_picture_memory() -> u32 {
    0
}

/// How this band does what each band does in its own way.
pub(crate) mod drawing {
    use core::ffi::{c_char, c_void};
    use core::ptr::null_mut;

    use super::super::screen::{Object, child, children, is, scrolled, set_style, set_text};
    use crate::{Kind, fw, memory_word};

    /// `lv_obj_delete`.
    ///
    /// # Safety
    /// Only on the UI task, with live objects.
    pub unsafe fn delete(object: *mut Object) {
        call!(DELETE, unsafe extern "C" fn(*mut Object), object)
    }

    /// Takes the band's theme off a new widget: padding, gaps, fill, border and round corners.
    ///
    /// # Safety
    /// Only on the UI task, with live objects.
    pub unsafe fn strip(object: *mut Object) {
        const PADDING_AND_GAPS: core::ops::RangeInclusive<u32> = 16..=21;
        for property in PADDING_AND_GAPS.chain([12, 29, 48]) {
            unsafe { set_style(object, property, 0, 0) };
        }
    }

    /// # Safety
    /// Only on the UI task.
    pub unsafe fn create_font(family: *const c_char, pixels: i32, style: i32) -> *mut c_void {
        #[repr(C)]
        struct Key {
            family: *const c_char,
            pixels: u16,
            style: u16,
        }
        let key = Key {
            family,
            pixels: pixels as u16,
            style: style as u16,
        };
        let manager = memory_word(fw::UI_KIT).and_then(|kit| memory_word(kit + 28));
        let Some(manager) = manager.filter(|manager| *manager != 0) else {
            return null_mut();
        };
        call!(
            CREATE_FONT,
            unsafe extern "C" fn(usize, *const Key) -> *mut c_void,
            manager,
            &key
        )
    }

    /// Draws a widget with everything on it into a new picture, or answers NULL.
    ///
    /// # Safety
    /// Only on the UI task, with live objects.
    pub unsafe fn take_picture(object: *mut Object, format: u32) -> *mut c_void {
        // Left, top, right and bottom, the last two inside.
        let area = unsafe { object.cast::<[i32; 4]>().byte_add(28).read() };
        let (width, height) = (area[2] - area[0] + 1, area[3] - area[1] + 1);
        if width <= 0 || height <= 0 {
            return null_mut();
        }
        let picture = call!(
            CREATE_BUFFER,
            unsafe extern "C" fn(i32, i32, u32, u32) -> *mut c_void,
            width,
            height,
            format,
            0
        );
        if picture.is_null() {
            return picture;
        }
        let drawn = call!(
            TAKE_PICTURE,
            unsafe extern "C" fn(*mut Object, u32, *mut c_void) -> i32,
            object,
            format,
            picture
        );
        if drawn != 1 {
            unsafe { free_picture(picture) };
            return null_mut();
        }
        picture
    }

    /// # Safety
    /// Only on the UI task; `picture` must come from [`take_picture`].
    pub unsafe fn free_picture(picture: *mut c_void) {
        call!(FREE_PICTURE, unsafe extern "C" fn(*mut c_void), picture)
    }

    /// Brings a page back that is scrolled beyond its end. `lv_obj_scroll_to` stays inside.
    ///
    /// # Safety
    /// Only on the UI task, with live objects.
    pub unsafe fn readjust_scroll(object: *mut Object, animated: u32) {
        call!(
            SCROLL_TO,
            unsafe extern "C" fn(*mut Object, i32, i32, u32),
            object,
            0,
            scrolled(object),
            animated
        )
    }

    /// The title is made of several widgets, and its text is the first label.
    ///
    /// # Safety
    /// `title` must come from [`super::super::screen::title_of`].
    pub unsafe fn set_title(title: *mut Object, text: *const u8) {
        unsafe {
            let mut parts = (0..children(title)).map(|at| child(title, at as i32));
            if let Some(label) = parts.find(|part| is(*part, Kind::Label)) {
                set_text(label, text);
            }
        }
    }

    /// Whether the screen is on, and not only the clock that is always there.
    pub fn is_lit() -> bool {
        const ON: i32 = 2;
        call!(SCREEN_STATE, unsafe extern "C" fn() -> i32) == ON
    }
}
