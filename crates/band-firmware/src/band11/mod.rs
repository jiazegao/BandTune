//! The Xiaomi Smart Band 11, with and without NFC.
//!
//! Most of this is from `band11.rs` in Canopus's `canopus-target-private` (AGPL-3.0). The player
//! has never run on such a band.

use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering};

use super::*;

#[cfg(feature = "target-xiaomi-band-11-4-100-179")]
#[path = "v4_100_179.rs"]
mod addresses;
#[cfg(feature = "target-xiaomi-band-11-4-100-211")]
#[path = "v4_100_211.rs"]
mod addresses;
pub mod screen;

pub use addresses::*;

/// The large memory. It holds the heap.
pub(crate) const PSRAM: core::ops::Range<usize> = 0x3C00_0000..0x3D00_0000;

/// What a search has found. The name follows right after it.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub struct DiscoveryResult {
    pub address: [u8; 6],
    pub rssi: i8,
    pub reserved: u8,
    pub class_of_device: u32,
}
const _: () = {
    assert!(core::mem::offset_of!(DiscoveryResult, rssi) == 6);
    assert!(core::mem::offset_of!(DiscoveryResult, class_of_device) == 8);
    assert!(core::mem::size_of::<DiscoveryResult>() == 12);
};

/// The advertised name. `capacity` is the size of the whole record as the caller knows it.
pub unsafe fn discovery_name<'a>(result: *const DiscoveryResult, capacity: usize) -> &'a [u8] {
    let header = core::mem::size_of::<DiscoveryResult>();
    if result.is_null() || capacity <= header {
        return &[];
    }
    let name = unsafe { result.cast::<u8>().add(header) };
    let mut length = 0;
    while length < capacity - header && unsafe { *name.add(length) } != 0 {
        length += 1;
    }
    unsafe { core::slice::from_raw_parts(name, length) }
}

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

// The numbers of the requests for the devices that the band is paired with, their names and their
// kinds are not known for this band. The player then offers only those it has paired itself.
pub unsafe fn bt_bonded_devices(_out: &mut [[u8; 6]]) -> Option<usize> {
    None
}
pub unsafe fn bt_device_class(_address: &[u8; 6]) -> u32 {
    0
}
pub unsafe fn bt_device_name(_address: &[u8; 6], _out: &mut [u8]) -> usize {
    0
}
/// The address of the phone that the band belongs to. Where it is, is not known for this band.
pub unsafe fn bt_bound_phone() -> [u8; 6] {
    [0; 6]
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

/// The word that holds the receive handler. On this band it has a fixed place.
pub(crate) unsafe fn gap_receive_cell() -> Option<*mut u32> {
    let cell = GAP_HOST_RECEIVE_SLOT as *mut u32;
    (unsafe { cell.read_volatile() } != 0).then_some(cell)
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

// ---- the touch chip ----
//
// The Band 10 waits up to a second for its touch chip. Whether this band does is not known, so
// everything is left alone here.

/// See the Band 10: there something ends long waits for the touch chip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TouchReport {
    pub guarded: bool,
    pub held: u32,
    pub ended: u32,
    pub who: u8,
    pub longest_ms: u32,
}
pub fn touch_report() -> TouchReport {
    TouchReport::default()
}
pub fn touch_report_anew() {}
/// # Safety
/// None is needed here.
pub unsafe fn touch_guard() -> bool {
    false
}

/// Widget classes as [`screen::make`] has seen them, 0 until then.
static CLASSES: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];

fn class_of_kind(kind: Kind) -> usize {
    CLASSES[kind as usize].load(Ordering::Relaxed) as usize
}
