//! What only the Band 11 has, with and without NFC. Most of it is from `band11.rs` in Canopus's
//! `canopus-target-private` (AGPL-3.0).

use core::ptr::null_mut;

use super::*;

/// Only the Band 10 Pro has these two.
pub(crate) const BT_ADAPTER_GET_INSTANCE: usize = 0;
pub(crate) const SDP_BUILDER_CREATE: usize = 0;
pub(crate) const TIMERS_HAVE_NAMES: bool = false;
/// The large memory. It holds the heap.
pub(crate) const PSRAM: core::ops::Range<usize> = 0x3C00_0000..0x3D00_0000;

// ---- requests to the Bluetooth service ----
//
// The firmware has a function that sends one and waits for the answer. The packet has 708 bytes:
// the answer's status is the byte at 12, and what is asked begins at 60.

const REQUEST_WORDS: usize = 708 / 4;
const REQUEST_PAYLOAD: usize = 60;
const ANSWER: usize = 12;
const STATUS_FAILED: i32 = 7;

const REQUEST_SET_VISIBILITY: u32 = 37;
const REQUEST_GET_VISIBILITY: u32 = 38;
const REQUEST_BOND_STATE: u32 = 92;
const REQUEST_PAIR: u32 = 94;
const REQUEST_UNPAIR: u32 = 95;

unsafe fn request(code: u32, payload: &[u8]) -> i32 {
    let client = unsafe { bt_adapter_get_instance() };
    if client.is_null() || payload.len() > REQUEST_WORDS * 4 - REQUEST_PAYLOAD {
        return STATUS_FAILED;
    }
    let mut packet = [0u32; REQUEST_WORDS];
    let start = packet.as_mut_ptr().cast::<u8>();
    unsafe {
        core::ptr::copy_nonoverlapping(payload.as_ptr(), start.add(REQUEST_PAYLOAD), payload.len());
    }
    let result = call!(
        BT_SOCKET_CLIENT_SENDRECV,
        unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> i32,
        client,
        start,
        code
    );
    if result != 0 {
        return result;
    }
    i32::from(unsafe { start.add(ANSWER).read_volatile() })
}

/// Requests about one device: its address, then the kind of the radio link.
unsafe fn about(code: u32, address: *const u8, transport: u32) -> i32 {
    if address.is_null() || transport > 1 {
        return STATUS_FAILED;
    }
    let mut payload = [0u8; 8];
    unsafe { core::ptr::copy_nonoverlapping(address, payload.as_mut_ptr(), 6) };
    payload[6] = transport as u8;
    unsafe { request(code, &payload) }
}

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
    let payload = [scan_mode as u8, u8::from(bondable != 0)];
    unsafe { request(REQUEST_SET_VISIBILITY, &payload) }
}
pub unsafe fn bt_adapter_get_scan_mode() -> i32 {
    unsafe { request(REQUEST_GET_VISIBILITY, &[]) }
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
        unsafe extern "C" fn(*mut c_void, *const u8) -> u32,
        bt_adapter_get_instance(),
        address
    )
}
pub unsafe fn bt_get_pairing_state(address: *const u8, transport: u32) -> u32 {
    unsafe { about(REQUEST_BOND_STATE, address, transport) as u32 }
}
pub unsafe fn bt_create_bond(address: *const u8, transport: u32) -> i32 {
    unsafe { about(REQUEST_PAIR, address, transport) }
}
pub unsafe fn bt_remove_bond(address: *const u8, transport: u32) -> i32 {
    unsafe { about(REQUEST_UNPAIR, address, transport) }
}

/// This band accepts other devices by itself, so its own callback stays as it is.
pub unsafe fn bt_install_pair_request_filter(
    _replacement: PairRequestCallback,
) -> Result<Option<PairRequestFilter>, PairRequestFilterError> {
    Ok(None)
}
pub unsafe fn bt_forward_pair_request(_cookie: *mut c_void, address: *const u8) -> i32 {
    unsafe { bt_pair_request_reply(bt_adapter_get_instance(), address, 1) }
}

/// A packet for L2CAP, put together as the firmware's own function does it.
pub unsafe fn bt_buffer_new(length: u16, headroom: u16) -> *mut StockBuffer {
    let Some(offset) = headroom.checked_add(4) else {
        return null_mut();
    };
    let Some(total) = length.checked_add(offset) else {
        return null_mut();
    };
    let size = usize::from(total) + 6;
    unsafe {
        let buffer = bt_alloc(size as u32).cast::<u8>();
        if buffer.is_null() {
            return null_mut();
        }
        core::ptr::write_bytes(buffer, 0, size);
        buffer.cast::<u16>().write(total);
        buffer.add(2).cast::<u16>().write(offset);
        if offset > 7 {
            buffer.add(8).write(3);
        }
        buffer.cast()
    }
}

/// The largest free piece of the heap that pictures of cards come from. Asking this band for more
/// than that does not fail: it restarts the band.
pub fn lvgl_free_picture_memory() -> u32 {
    /// What `mm_mallinfo` tells; the largest free piece is the fourth number.
    type Info = [u32; 8];
    let mut info: Info = [0; 8];
    let Some(heap) = memory_word(HEAP).filter(|heap| *heap != 0) else {
        return 0;
    };
    call!(
        MM_MALLINFO,
        unsafe extern "C" fn(*mut Info, usize) -> *mut Info,
        &mut info,
        heap
    );
    info[3]
}

/// How this band does what each band does in its own way.
pub(crate) mod drawing {
    use core::ffi::{c_char, c_void};

    use super::super::screen::{Object, add_flag, is_widget, scrolled, set_text};
    use crate::fw;

    /// `lv_obj_delete`. The one that is known for this band does not clear the place on the
    /// screen, so the widget is hidden first. The Supervisor does the same.
    ///
    /// # Safety
    /// Only on the UI task, with live objects.
    pub unsafe fn delete(object: *mut Object) {
        const HIDDEN: u32 = 1;
        unsafe { add_flag(object, HIDDEN) };
        call!(DELETE, unsafe extern "C" fn(*mut Object), object)
    }

    /// Takes the band's theme off a new widget.
    ///
    /// # Safety
    /// Only on the UI task, with live objects.
    pub unsafe fn strip(object: *mut Object) {
        call!(REMOVE_STYLES, unsafe extern "C" fn(*mut Object), object)
    }

    /// Makes a font: the same three arguments as on the Band 10.
    ///
    /// # Safety
    /// Only on the UI task.
    pub unsafe fn create_font(family: *const c_char, pixels: i32, style: i32) -> *mut c_void {
        call!(
            CREATE_FONT,
            unsafe extern "C" fn(*const c_char, i32, i32) -> *mut c_void,
            family,
            pixels,
            style
        )
    }

    /// Draws a widget with everything on it into a new picture, or answers NULL.
    ///
    /// # Safety
    /// Only on the UI task, with live objects.
    pub unsafe fn take_picture(object: *mut Object, format: u32) -> *mut c_void {
        call!(
            TAKE_PICTURE,
            unsafe extern "C" fn(*mut Object, u32) -> *mut c_void,
            object,
            format
        )
    }

    /// Frees a picture, once the graphics chip has drawn everything that shows it.
    ///
    /// # Safety
    /// Only on the UI task; `picture` must come from [`take_picture`].
    pub unsafe fn free_picture(picture: *mut c_void) {
        call!(GPU_FINISH, unsafe extern "C" fn() -> i32);
        call!(FREE_PICTURE, unsafe extern "C" fn(*mut c_void), picture)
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

    /// Whether the screen is on, and not only the clock that is always there.
    pub fn is_lit() -> bool {
        const ON: u8 = 2;
        // SAFETY: a byte of the firmware's own data, there since it started.
        unsafe { (fw::SCREEN_STATE as *const u8).read_volatile() == ON }
    }
}
