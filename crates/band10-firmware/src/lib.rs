//! The functions of firmware 3.1.33 that the player needs: Bluetooth, files, clock, drivers,
//! tasks and the touch chip.
//!
//! Ask [`is_this_firmware`] first. On any other firmware these addresses hold something
//! else. Callbacks that are published here stay until the band restarts.
//!
//! The form follows `canopus-target-private` of Canopus (AGPL-3.0), which has such a layer for
//! other bands. Unlike that one, this has nothing for the screen: pages come from Canopus.
#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
#![allow(non_camel_case_types)]
#![allow(clippy::missing_safety_doc)]

mod addresses;

use addresses as fw;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
pub use fw::{file_operations, is_this_firmware, stock_timespec_t};

/// What Canopus calls this firmware.
pub const TARGET_ID: &str = "xiaomi-band-10-3.1.33";
const ERR_UNSUPPORTED: i32 = -38;

macro_rules! call {
    ($symbol:ident, $ty:ty $(, $arg:expr)*) => {{
        #[allow(unused_unsafe)] // Some callers are already inside an unsafe block.
        // SAFETY: the address holds a function of this type, see `addresses`.
        unsafe {
            let function: $ty = core::mem::transmute(fw::$symbol);
            function($($arg),*)
        }
    }};
}

/// Discovery result of this firmware. The name comes before the class and the
/// signal strength, unlike on the Band 10 Pro and Band 11.
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct DiscoveryResult {
    pub address: [u8; 6],
    pub name: [u8; DISCOVERY_NAME_FIELD],
    pub class_of_device: u32,
    pub rssi: i8,
    pub reserved: [u8; 3],
}
const DISCOVERY_NAME_FIELD: usize = 66;
const DISCOVERY_NAME_MAX: usize = 64;
const _: () = {
    assert!(core::mem::offset_of!(DiscoveryResult, name) == 6);
    assert!(core::mem::offset_of!(DiscoveryResult, class_of_device) == 72);
    assert!(core::mem::offset_of!(DiscoveryResult, rssi) == 76);
    assert!(core::mem::size_of::<DiscoveryResult>() == 80);
};

/// The advertised name. `capacity` is the size of the whole record as the
/// caller knows it; this layout is fixed, so only its own field is read.
pub unsafe fn discovery_name<'a>(result: *const DiscoveryResult, _capacity: usize) -> &'a [u8] {
    if result.is_null() {
        return &[];
    }
    let name = unsafe { core::ptr::addr_of!((*result).name).cast::<u8>() };
    let mut length = 0;
    while length < DISCOVERY_NAME_MAX && unsafe { *name.add(length) } != 0 {
        length += 1;
    }
    unsafe { core::slice::from_raw_parts(name, length) }
}

pub type AdapterStateCallback = unsafe extern "C" fn(*mut core::ffi::c_void, i32);
pub type DiscoveryStateCallback = unsafe extern "C" fn(*mut core::ffi::c_void, i32);
pub type DiscoveryResultCallback =
    unsafe extern "C" fn(*mut core::ffi::c_void, *const DiscoveryResult);
pub type PairRequestCallback = unsafe extern "C" fn(*mut core::ffi::c_void, *const u8);
pub type PairDisplayCallback =
    unsafe extern "C" fn(*mut core::ffi::c_void, *const u8, i32, i32, u32);
pub type BondStateCallback = unsafe extern "C" fn(*mut core::ffi::c_void, *const u8, i32, i32);

pub const ADAPTER_STATE_ON: i32 = 4;
pub const DISCOVERY_STOPPED: i32 = 0;
pub const BOND_STATE_NONE: u32 = 0;
pub const BOND_STATE_BONDED: u32 = 2;
pub const CLASSIC_TRANSPORT: u32 = 1;
pub const CALLBACK_WORDS: usize = 17;
pub const CALLBACK_ADAPTER_STATE: usize = 0;
pub const CALLBACK_DISCOVERY_STATE: usize = 1;
pub const CALLBACK_DISCOVERY_RESULT: usize = 2;
pub const CALLBACK_PAIR_REQUEST: usize = 5;
pub const CALLBACK_PAIR_DISPLAY: usize = 6;
pub const CALLBACK_BOND_STATE: usize = 9;
/// The stock table of this firmware ends after the link-mode slot.
pub const STOCK_CALLBACK_WORDS: usize = 15;
pub const STOCK_CALLBACK_PAIR_REQUEST_SLOT: usize = 5;
pub const CREATE_BOND_ADAPTER_NOT_READY: i32 = 2;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum PairRequestFilterError {
    Policy,
    DescriptorUnavailable,
    DescriptorMismatch,
    PairSlotMismatch,
    Allocation,
    Registration,
}

#[derive(Copy, Clone, Debug)]
pub struct PairRequestFilter {
    pub allocation: usize,
    pub registration: u32,
}

pub unsafe fn bt_adapter_get_instance() -> *mut c_void {
    unsafe { core::ptr::read_volatile(fw::BT_SHARED_ADAPTER as *const *mut c_void) }
}
pub unsafe fn bt_adapter_register(adapter: *mut c_void, callbacks: *const u32) -> u32 {
    call!(
        BT_ADAPTER_REGISTER,
        unsafe extern "C" fn(*mut c_void, *const u32) -> u32,
        adapter,
        callbacks
    )
}
/// Returns 1 while other registrations remain, 0 when nothing was left.
pub unsafe fn bt_adapter_unregister(adapter: *mut c_void, registration: u32) -> i32 {
    call!(
        BT_ADAPTER_UNREGISTER,
        unsafe extern "C" fn(*mut c_void, u32) -> i32,
        adapter,
        registration
    )
}

// ---------------------------------------------------------------------------
// Requests to the Bluetooth service
//
// The client belongs to the program "miwear_bluetooth". On this band pages run
// in another program, "miwear", and the Bluetooth owner in a third one,
// "bluetoothd". Open files belong to a program, so the firmware's own request
// function, which sends by file number, fails from both: the emulated 3.1.33
// answers "failed" and every state reads as off. This version looks the file up
// in the owning program and sends through the socket itself. The rest follows
// the firmware's function: one request at a time under the client's lock, and
// the answer wakes the caller through the client's semaphore.
// ---------------------------------------------------------------------------
const CLIENT_LOCK: usize = 0x08;
const CLIENT_ANSWERED: usize = 0x20;
const CLIENT_FILE: usize = 0x2c;
const CLIENT_PACKET: usize = 0x44;
const CLIENT_PROGRAM: &[u8] = b"miwear_bluetooth\0";
const TASK_GROUP: usize = 0x08;
const TASK_NAME: usize = 0x98;
/// The file table: a row count, then the rows of eight files each.
const GROUP_FILES: usize = 0x58;
const FILE_INODE: usize = 0x10;
const FILE_PRIVATE: usize = 0x14;
const INODE_FLAGS: usize = 0x0e;
const INODE_SOCKET: u16 = 9;
const REQUEST_WORDS: usize = 612 / 4;
const REQUEST_PAYLOAD: usize = 44;
const ANSWER: usize = 4;
const STATUS_FAILED: i32 = 1;

#[repr(C)]
struct Message {
    name: usize,
    name_length: u32,
    parts: *const [usize; 2],
    part_count: u32,
    control: usize,
    control_length: u32,
    flags: u32,
}

unsafe extern "C" fn find_client_program(task: *const u8, files: *mut c_void) {
    unsafe {
        let name = task.add(TASK_NAME);
        let same = |(at, byte): (usize, &u8)| name.add(at).read() == *byte;
        if CLIENT_PROGRAM.iter().enumerate().all(same) {
            let group = task.add(TASK_GROUP).cast::<usize>().read();
            if group != 0 {
                files.cast::<usize>().write_volatile(group + GROUP_FILES);
            }
        }
    }
}

unsafe fn send_to_service(client: *const u8, packet: *const u32) -> bool {
    unsafe {
        let mut files = 0usize;
        call!(
            NXSCHED_FOREACH,
            unsafe extern "C" fn(unsafe extern "C" fn(*const u8, *mut c_void), *mut c_void) -> (),
            find_client_program,
            (&raw mut files).cast()
        );
        let files = core::ptr::read_volatile(&raw const files);
        let number = client.add(CLIENT_FILE).cast::<i32>().read_volatile();
        if files == 0 || number < 0 || number >= i32::from((files as *const u8).read()) * 8 {
            return false;
        }
        let file = call!(
            FILES_GETFILEP,
            unsafe extern "C" fn(usize, i32) -> *mut u8,
            files,
            number
        );
        if file.is_null() {
            return false;
        }
        let inode = file.add(FILE_INODE).cast::<*const u8>().read();
        let socket = file.add(FILE_PRIVATE).cast::<*mut c_void>().read();
        let mut sent = -1;
        if !inode.is_null()
            && !socket.is_null()
            && inode.add(INODE_FLAGS).cast::<u16>().read() & 0xf == INODE_SOCKET
        {
            let part = [packet as usize, REQUEST_WORDS * 4];
            let message = Message {
                name: 0,
                name_length: 0,
                parts: &raw const part,
                part_count: 1,
                control: 0,
                control_length: 0,
                flags: 0,
            };
            sent = call!(
                PSOCK_SENDMSG,
                unsafe extern "C" fn(*mut c_void, *const Message, i32) -> i32,
                socket,
                &raw const message,
                0
            );
        }
        call!(FS_PUTFILEP, unsafe extern "C" fn(*mut u8) -> i32, file);
        sent > 0
    }
}

/// One request; `read` takes the answer out of the packet, where it arrives. `None` when it could
/// not be sent. Never from a callback of the client: its task is the one that brings the answer.
unsafe fn ask<T>(code: u16, payload: &[u8], read: impl FnOnce(*const u8) -> T) -> Option<T> {
    let client = unsafe { bt_adapter_get_instance() }.cast::<u8>();
    if client.is_null() {
        return None;
    }
    let mut packet = [0u32; REQUEST_WORDS];
    unsafe {
        let start = packet.as_mut_ptr().cast::<u8>();
        start.cast::<u16>().write(code);
        core::ptr::copy_nonoverlapping(payload.as_ptr(), start.add(REQUEST_PAYLOAD), payload.len());
        let (lock, slot) = (
            client.add(CLIENT_LOCK),
            client.add(CLIENT_PACKET).cast::<*mut u8>(),
        );
        call!(UV_MUTEX_LOCK, unsafe extern "C" fn(*mut u8) -> (), lock);
        slot.write_volatile(start);
        let sent = send_to_service(client, packet.as_ptr());
        if sent {
            call!(
                UV_SEM_WAIT,
                unsafe extern "C" fn(*mut u8) -> (),
                client.add(CLIENT_ANSWERED)
            );
        }
        slot.write_volatile(core::ptr::null_mut());
        call!(UV_MUTEX_UNLOCK, unsafe extern "C" fn(*mut u8) -> (), lock);
        // The client's reader fills in the answer behind the compiler's back, so `read` reads volatile.
        sent.then(|| read(start.cast_const()))
    }
}
/// The same with a one-byte answer.
unsafe fn request(code: u16, payload: &[u8]) -> Option<u8> {
    unsafe { ask(code, payload, |answer| answer.add(ANSWER).read_volatile()) }
}
unsafe fn status(code: u16, payload: &[u8]) -> i32 {
    unsafe { request(code, payload) }.map_or(STATUS_FAILED, i32::from)
}
/// Requests about one device: its address, then up to two more bytes.
unsafe fn about(address: *const u8, first: u8, second: u8) -> [u8; 8] {
    let mut payload = [0u8; 8];
    unsafe { core::ptr::copy_nonoverlapping(address, payload.as_mut_ptr(), 6) };
    payload[6] = first;
    payload[7] = second;
    payload
}

const REQUEST_STATE: u16 = 27;
const REQUEST_START_SEARCH: u16 = 30;
const REQUEST_STOP_SEARCH: u16 = 31;
const REQUEST_SET_VISIBILITY: u16 = 37;
const REQUEST_GET_VISIBILITY: u16 = 38;
/// These three as in the firmware's own functions 0x0c4c70fc, 0x0c51bb08 and 0x0c4c72fa.
const REQUEST_BONDED: u16 = 45;
const REQUEST_NAME: u16 = 76;
const REQUEST_CLASS: u16 = 77;
const REQUEST_BOND_STATE: u16 = 87;
const REQUEST_PAIR: u16 = 89;
const REQUEST_UNPAIR: u16 = 90;
const REQUEST_ANSWER_PAIRING: u16 = 92;
const REQUEST_CONFIRM_PAIRING: u16 = 93;

pub unsafe fn bt_adapter_get_state(_adapter: *mut c_void) -> i32 {
    unsafe { request(REQUEST_STATE, &[]) }.map_or(0, i32::from)
}
pub unsafe fn bt_discovery_start(_adapter: *mut c_void, timeout: i32) -> i32 {
    unsafe { status(REQUEST_START_SEARCH, &timeout.to_le_bytes()) }
}
pub unsafe fn bt_discovery_stop(_adapter: *mut c_void) -> i32 {
    unsafe { status(REQUEST_STOP_SEARCH, &[]) }
}
/// The firmware always asks for "bondable"; anything else cannot be expressed.
pub unsafe fn bt_adapter_set_scan_mode(scan_mode: i32, bondable: i32) -> i32 {
    if bondable != 1 || !(0..=2).contains(&scan_mode) {
        return ERR_UNSUPPORTED;
    }
    unsafe { status(REQUEST_SET_VISIBILITY, &[scan_mode as u8, 1]) }
}
pub unsafe fn bt_adapter_get_scan_mode() -> i32 {
    unsafe { request(REQUEST_GET_VISIBILITY, &[]) }.map_or(ERR_UNSUPPORTED, i32::from)
}
pub unsafe fn bt_pair_request_reply(_adapter: *mut c_void, address: *const u8, accept: i32) -> i32 {
    unsafe {
        status(
            REQUEST_ANSWER_PAIRING,
            &about(address, accept as u8, 0)[..7],
        )
    }
}
pub unsafe fn bt_pair_display_reply(
    _adapter: *mut c_void,
    address: *const u8,
    transport: i32,
    accept: i32,
) -> i32 {
    unsafe {
        status(
            REQUEST_CONFIRM_PAIRING,
            &about(address, transport as u8, accept as u8),
        )
    }
}
/// The Classic devices that the band is paired with, the oldest first: when there are more than
/// five, the band itself forgets the first one (0x0c1d4094). Fills `out` with the newest ones and
/// answers how many; `None` if the service could not be asked.
pub unsafe fn bt_bonded_devices(out: &mut [[u8; 6]]) -> Option<usize> {
    const COUNT: usize = REQUEST_PAYLOAD + 4;
    const LIST: usize = REQUEST_PAYLOAD + 8;
    const MOST: usize = (REQUEST_WORDS * 4 - LIST) / 6;
    let read = |answer: *const u8| unsafe {
        let count = answer.add(COUNT).cast::<u32>().read_volatile() as usize;
        if answer.add(ANSWER).read_volatile() != 0 || count > MOST {
            return 0;
        }
        let taken = count.min(out.len());
        let first = answer.add(LIST + (count - taken) * 6).cast::<[u8; 6]>();
        for (n, device) in out.iter_mut().take(taken).enumerate() {
            *device = first.add(n).read_volatile();
        }
        taken
    };
    unsafe { ask(REQUEST_BONDED, &[CLASSIC_TRANSPORT as u8], read) }
}
/// The Classic address of the phone that the band belongs to; zeros without one. The firmware calls
/// it `bonded_bt_addr` (save_bond_info, 0x0c1d3980) and keeps it from one start to the next.
pub unsafe fn bt_bound_phone() -> [u8; 6] {
    const BOUND_PHONE: usize = 0x2009_cd42;
    unsafe { (BOUND_PHONE as *const [u8; 6]).read_volatile() }
}
/// What kind of device that is. 0 if the band does not know, and that is so for headphones that it
/// has called since they were paired: only who calls the band tells it.
pub unsafe fn bt_device_class(address: &[u8; 6]) -> u32 {
    let read = |answer: *const u8| unsafe { answer.add(ANSWER).cast::<u32>().read_volatile() };
    unsafe { ask(REQUEST_CLASS, address, read) }.unwrap_or(0)
}
/// The name it had when it was paired. Answers the length.
pub unsafe fn bt_device_name(address: &[u8; 6], out: &mut [u8]) -> usize {
    const NAME: usize = REQUEST_PAYLOAD + 6;
    let read = |answer: *const u8| unsafe {
        let mut length = 0;
        for to in out.iter_mut().take(DISCOVERY_NAME_MAX) {
            *to = answer.add(NAME + length).read_volatile();
            if *to == 0 {
                break;
            }
            length += 1;
        }
        length
    };
    unsafe { ask(REQUEST_NAME, address, read) }.unwrap_or(0)
}
unsafe fn bond_state(address: *const u8, transport: u32) -> u32 {
    if address.is_null() || transport > 1 {
        return BOND_STATE_NONE;
    }
    unsafe { request(REQUEST_BOND_STATE, &about(address, transport as u8, 0)[..7]) }
        .map_or(BOND_STATE_NONE, u32::from)
}
pub unsafe fn bt_get_bond_state(address: *const u8) -> u32 {
    unsafe { bond_state(address, CLASSIC_TRANSPORT) }
}
pub unsafe fn bt_get_pairing_state(address: *const u8, transport: u32) -> u32 {
    unsafe { bond_state(address, transport) }
}
pub unsafe fn bt_create_bond(address: *const u8, transport: u32) -> i32 {
    unsafe { status(REQUEST_PAIR, &about(address, transport as u8, 0)[..7]) }
}
pub unsafe fn bt_remove_bond(address: *const u8, transport: u32) -> i32 {
    unsafe { status(REQUEST_UNPAIR, &about(address, transport as u8, 0)[..7]) }
}

/// Replaces the stock pair-request registration with a resident copy whose
/// pair-request slot is `replacement`. Once a phone is bound, the stock
/// callback refuses every other address, headphones included. Registration and
/// removal go through the firmware's own list functions.
pub unsafe fn bt_install_pair_request_filter(
    replacement: PairRequestCallback,
) -> Result<Option<PairRequestFilter>, PairRequestFilterError> {
    let adapter = unsafe { bt_adapter_get_instance() };
    let handle_ptr = fw::CORE_BT_REGISTRATION_HANDLE as *mut u32;
    let original_handle = unsafe { core::ptr::read_volatile(handle_ptr) };
    if adapter.is_null() || original_handle == 0 {
        return Ok(None);
    }
    let node = original_handle as usize as *const u32;
    let cookie = unsafe { core::ptr::read_volatile(node) };
    let live = unsafe { core::ptr::read_volatile(node.add(1)) } as usize;
    if live == 0 {
        return Err(PairRequestFilterError::DescriptorUnavailable);
    }
    let stock = fw::STOCK_BT_CALLBACK_DESCRIPTOR as *const u32;
    if cookie != 0 || live != stock as usize {
        return Err(PairRequestFilterError::DescriptorMismatch);
    }
    let original = fw::CORE_BT_PAIR_REQUEST_CALLBACK as u32;
    if unsafe { core::ptr::read_volatile(stock.add(STOCK_CALLBACK_PAIR_REQUEST_SLOT)) } != original
    {
        return Err(PairRequestFilterError::PairSlotMismatch);
    }
    let mirror = unsafe { bt_alloc((CALLBACK_WORDS * 4) as u32) }.cast::<u32>();
    if mirror.is_null() {
        return Err(PairRequestFilterError::Allocation);
    }
    unsafe {
        core::ptr::write_bytes(mirror, 0, CALLBACK_WORDS);
        core::ptr::copy_nonoverlapping(stock, mirror, STOCK_CALLBACK_WORDS);
        *mirror.add(STOCK_CALLBACK_PAIR_REQUEST_SLOT) = replacement as *const () as usize as u32;
    }
    let mirror_handle = unsafe { bt_adapter_register(adapter, mirror) };
    if mirror_handle == 0 {
        unsafe { bt_free(mirror.cast()) };
        return Err(PairRequestFilterError::Registration);
    }
    if unsafe { bt_adapter_unregister(adapter, original_handle) } == 0 {
        // Nothing is left in the list, so the copy is unused and can go.
        unsafe { bt_free(mirror.cast()) };
        return Err(PairRequestFilterError::Registration);
    }
    // The stock client unregisters whatever this word names when it shuts down.
    unsafe { core::ptr::write_volatile(handle_ptr, mirror_handle) };
    Ok(Some(PairRequestFilter {
        allocation: mirror as usize,
        registration: mirror_handle,
    }))
}
pub unsafe fn bt_forward_pair_request(cookie: *mut c_void, address: *const u8) -> i32 {
    call!(
        CORE_BT_PAIR_REQUEST_CALLBACK,
        unsafe extern "C" fn(*mut c_void, *const u8),
        cookie,
        address
    );
    0
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub struct StockBuffer {
    pub total: u16,
    pub offset: u16,
    pub route: u32,
    pub type_: u8,
    pub tag: u8,
}
pub unsafe fn stock_buffer_payload_mut(buffer: *mut StockBuffer) -> *mut u8 {
    if buffer.is_null() {
        return core::ptr::null_mut();
    }
    unsafe { buffer.cast::<u8>().add(4 + (*buffer).offset as usize) }
}
pub const CONNECT_REQUEST_SIZE: usize = 68;
pub const CONNECT_PSM_OFFSET: usize = 2;
pub const CONNECT_FLAGS_OFFSET: usize = 8;
pub const CONNECT_CALLBACK_OFFSET: usize = 12;
pub const CONNECT_ADDRESS_OFFSET: usize = 16;
pub const CONNECT_CONFIG_OFFSET: usize = 52;
pub const CONNECT_OPTIONS_OFFSET: usize = 54;
pub const CONNECT_OPTION_LOCAL_MTU: u16 = 1;
pub const AVDTP_SIGNALING_PSM: u16 = 0x0019;
pub const AVCTP_CONTROL_PSM: u16 = 0x0017;
pub const AVCTP_LOCAL_RX_MTU: u16 = 0x0200;
pub const AVDTP_LOCAL_RX_MTU: u16 = 0x0400;

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub struct DisconnectRequest {
    pub private_cid: u16,
    pub caller_tag: u16,
}
pub const EVENT_CONNECTION_CONFIRM: u32 = 2;
pub const EVENT_CONNECTION_COMPLETE: u32 = 3;
pub const EVENT_CHANNEL_STATUS_4: u32 = 4;
pub const EVENT_CHANNEL_STATUS_5: u32 = 5;
pub const EVENT_DISCONNECTION_COMPLETE: u32 = 6;
pub const EVENT_DATA: u32 = 7;
pub const EVENT_FLOW_STATUS: u32 = 8;
// 0c3c44b8 allocates a separate 120-byte completion event. Remote config
// is copied to +44 (MTU at +28); CID is copied from channel+116 to event+108.
pub const EVENT_COMPLETE_MTU_OFFSET: usize = 72;
pub const EVENT_COMPLETE_CID_OFFSET: usize = 108;

pub unsafe fn configure_avdtp_connect_request(request: *mut u8) {
    unsafe {
        core::ptr::write_unaligned(
            request.add(CONNECT_PSM_OFFSET).cast::<u16>(),
            AVDTP_SIGNALING_PSM.to_le(),
        );
        core::ptr::write_unaligned(
            request.add(CONNECT_CONFIG_OFFSET).cast::<u16>(),
            AVDTP_LOCAL_RX_MTU.to_le(),
        );
        core::ptr::write_unaligned(
            request.add(CONNECT_OPTIONS_OFFSET).cast::<u16>(),
            CONNECT_OPTION_LOCAL_MTU.to_le(),
        );
    }
}

/// Installs the exact-target AVCTP policy in a zeroed stock connect request.
///
/// # Safety
/// `request` must point to a writable [`CONNECT_REQUEST_SIZE`]-byte allocation.
pub unsafe fn configure_avctp_connect_request(request: *mut u8) {
    unsafe {
        core::ptr::write_unaligned(
            request.add(CONNECT_PSM_OFFSET).cast::<u16>(),
            AVCTP_CONTROL_PSM.to_le(),
        );
        core::ptr::write_unaligned(
            request.add(CONNECT_CONFIG_OFFSET).cast::<u16>(),
            AVCTP_LOCAL_RX_MTU.to_le(),
        );
        core::ptr::write_unaligned(
            request.add(CONNECT_OPTIONS_OFFSET).cast::<u16>(),
            CONNECT_OPTION_LOCAL_MTU.to_le(),
        );
    }
}
pub unsafe fn bt_buffer_new(length: u16, headroom: u16) -> *mut StockBuffer {
    call!(
        BT_BUFFER_NEW,
        unsafe extern "C" fn(u16, u16) -> *mut StockBuffer,
        length,
        headroom
    )
}
/// Marks a request on its way to the owner; no other owner work uses this number.
const CONNECT_EVENT: u8 = 15;
extern "C" fn connect_in_owner(_owner: i32, event: i32, request: *mut c_void) -> i32 {
    unsafe {
        let queued = event == i32::from(CONNECT_EVENT)
            && call!(
                BT_L2CAP_CONNECT,
                unsafe extern "C" fn(*const c_void) -> u32,
                request
            ) != 0;
        if !queued {
            bt_free(request);
        }
    }
    0
}
/// Asks the Bluetooth owner to open a channel, from any task. The firmware's
/// own entry adds to the owner's private queue: it takes no lock and does not
/// wake the owner. Called from a page, the request could damage that queue and
/// would wait until some other Bluetooth activity came along.
pub unsafe fn bt_l2cap_connect(request: *mut c_void) -> u32 {
    let owner = unsafe { bt_l2cap_owner() };
    if owner.is_null() || request.is_null() {
        return 0;
    }
    unsafe {
        bt_queue_external(
            owner,
            connect_in_owner,
            bt_queue_free_addr(),
            request,
            CONNECT_EVENT,
        )
    };
    1
}
/// Only from the Bluetooth owner: see [`bt_l2cap_connect`].
pub unsafe fn bt_l2cap_disconnect(request: *const DisconnectRequest) -> i32 {
    call!(
        BT_L2CAP_DISCONNECT,
        unsafe extern "C" fn(*const DisconnectRequest) -> i32,
        request
    )
}
/// Only from the Bluetooth owner: see [`bt_l2cap_connect`].
pub unsafe fn bt_l2cap_submit_cid(buffer: *mut StockBuffer, cid: u16) -> i32 {
    call!(
        BT_L2CAP_SUBMIT_CID,
        unsafe extern "C" fn(*mut StockBuffer, u16) -> i32,
        buffer,
        cid
    )
}
pub unsafe fn bt_alloc(size: u32) -> *mut c_void {
    call!(BT_ALLOC, unsafe extern "C" fn(u32) -> *mut c_void, size)
}
pub unsafe fn bt_free(allocation: *mut c_void) {
    call!(BT_FREE, unsafe extern "C" fn(*mut c_void) -> (), allocation)
}

// ---------------------------------------------------------------------------
// Timers
// ---------------------------------------------------------------------------
//
// The firmware has Bluetooth timers of its own (0x0c4e5650), but those are late
// just when it matters. Each is a POSIX timer that ends with a call of a
// function (0x0c3c19e0), which only passes the call on to the Bluetooth owner.
// The system makes such calls on its low-priority worker, "lpwork" (90), and
// that one gets no turn while the UI task (102) draws: every page that opened
// held up the music by 0.2 to 0.5 s. "hpwork" (224) takes the same kind of
// jobs. So timers are kept here, end there, and are passed on the same way.

/// Queues a job for "hpwork" with `work_queue`, which has 67 callers. The delay
/// counts ticks of 100 us: drivers divide their interval in us by 100, as at
/// 0x0c0f480c. A job that still waits is taken back first. The job's record is
/// 32 bytes, all zero in the beginning; the function to call is at 0x18.
unsafe fn queue_job(
    job: *mut [u32; 8],
    run: extern "C" fn(*mut c_void),
    argument: *mut c_void,
    delay_ms: u32,
) {
    const WORK_QUEUE: usize = 0x0C0E_A02C;
    const HPWORK: i32 = 0;
    const TICKS_PER_MS: u64 = 10;
    type Run = extern "C" fn(*mut c_void);
    let queue: unsafe extern "C" fn(i32, *mut [u32; 8], Run, *mut c_void, u64) -> i32 =
        unsafe { core::mem::transmute(fw::code(WORK_QUEUE)) };
    let ticks = u64::from(delay_ms) * TICKS_PER_MS;
    // It answers 0 whatever happens.
    unsafe { queue(HPWORK, job, run, argument, ticks) };
}

/// One call to come. Whoever takes the handle out owns the argument. The PC
/// tests read this from memory.
#[repr(C)]
struct Timer {
    /// The system links these records into its own lists, also from interrupts.
    job: UnsafeCell<[u32; 8]>,
    /// 0 while free, [`CHANGING`] for a moment, otherwise the handle: a serial
    /// number, and in the lowest byte the place in [`TIMERS`], counted from 1.
    handle: AtomicU32,
    owner: AtomicPtr<c_void>,
    run: AtomicPtr<c_void>,
    argument: AtomicPtr<c_void>,
    event: AtomicU32,
}

// SAFETY: `job` is only passed on to the system, which guards it; the rest is
// atomic.
unsafe impl Sync for Timer {}

/// The module never has more than about ten at a time.
const TIMERS_MAX: usize = 24;
const CHANGING: u32 = 0xff;
static TIMERS: [Timer; TIMERS_MAX] = [const {
    Timer {
        job: UnsafeCell::new([0; 8]),
        handle: AtomicU32::new(0),
        owner: AtomicPtr::new(null_mut()),
        run: AtomicPtr::new(null_mut()),
        argument: AtomicPtr::new(null_mut()),
        event: AtomicU32::new(0),
    }
}; TIMERS_MAX];
static SERIAL: AtomicU32 = AtomicU32::new(0);

fn timer(handle: u32) -> Option<&'static Timer> {
    TIMERS.get((handle as usize & 0xff).wrapping_sub(1))
}

/// Ends a timer. None if somebody else already did.
fn take(handle: u32) -> Option<(*mut c_void, *mut c_void)> {
    let timer = timer(handle)?;
    timer
        .handle
        .compare_exchange(handle, CHANGING, Ordering::AcqRel, Ordering::Acquire)
        .ok()?;
    let run = timer.run.load(Ordering::Relaxed);
    let argument = timer.argument.load(Ordering::Relaxed);
    timer.handle.store(0, Ordering::Release);
    Some((run, argument))
}

/// On "hpwork": the time is up.
extern "C" fn timer_ended(handle: *mut c_void) {
    let Some(timer) = timer(handle as usize as u32) else {
        return;
    };
    let owner = timer.owner.load(Ordering::Acquire);
    let event = timer.event.load(Ordering::Acquire) as u8;
    // If it was cancelled just now, the owner will find nothing under the handle.
    unsafe {
        if owner == bt_l2cap_owner() {
            let dropped = timer_dropped as *const () as *mut c_void;
            bt_queue_external(owner, timer_call, dropped, handle, event);
        } else {
            timer_dropped(0, 0, handle);
        }
    }
}

/// In the Bluetooth owner.
extern "C" fn timer_call(owner: i32, event: i32, handle: *mut c_void) -> i32 {
    let Some((run, argument)) = take(handle as usize as u32) else {
        return 0;
    };
    // SAFETY: `bt_timer_add` was given a function of this type.
    let run: QueueWork = unsafe { core::mem::transmute(run) };
    run(owner, event, argument)
}

/// Bluetooth was switched off in between. The firmware drops its own timers
/// then, too: it frees the argument and calls nobody.
extern "C" fn timer_dropped(_owner: i32, _event: i32, handle: *mut c_void) -> i32 {
    if let Some((_, argument)) = take(handle as usize as u32) {
        unsafe { bt_free(argument) };
    }
    0
}

/// Calls `run` once in the Bluetooth owner, with the owner, the event and the
/// argument, which must be NULL or come from [`bt_alloc`]. Answers a handle, or
/// 0 if that is not possible; then the argument still belongs to the caller.
pub unsafe fn bt_timer_add(
    owner: *mut c_void,
    delay_ms: u32,
    event: u8,
    run: *mut c_void,
    argument: *mut c_void,
    _tag: *const u8,
    _flags: u32,
) -> u32 {
    if owner.is_null() {
        return 0;
    }
    let free = |(_, timer): &(usize, &Timer)| {
        let claim = timer
            .handle
            .compare_exchange(0, CHANGING, Ordering::AcqRel, Ordering::Relaxed);
        claim.is_ok()
    };
    let Some((place, timer)) = TIMERS.iter().enumerate().find(free) else {
        return 0;
    };
    let handle = SERIAL.fetch_add(1, Ordering::Relaxed) << 8 | (place as u32 + 1);
    timer.owner.store(owner, Ordering::Relaxed);
    timer.run.store(run, Ordering::Relaxed);
    timer.argument.store(argument, Ordering::Relaxed);
    timer.event.store(event.into(), Ordering::Relaxed);
    timer.handle.store(handle, Ordering::Release);
    // Callers rely on it: never before this function has returned.
    let delay_ms = delay_ms.max(1);
    unsafe {
        queue_job(
            timer.job.get(),
            timer_ended,
            handle as usize as *mut c_void,
            delay_ms,
        )
    };
    handle
}

/// Takes a timer back, frees its argument and clears the handle.
pub unsafe fn bt_timer_cancel(handle: *mut u32) -> i32 {
    let canceled = unsafe { handle.replace(0) };
    if let Some((_, argument)) = take(canceled) {
        unsafe { bt_free(argument) };
    }
    0
}
pub type QueueWork = extern "C" fn(i32, i32, *mut core::ffi::c_void) -> i32;
pub unsafe fn bt_queue_external(
    owner: *mut c_void,
    run: QueueWork,
    cancel: *mut c_void,
    argument: *mut c_void,
    event: u8,
) -> i32 {
    call!(
        BT_QUEUE_EXTERNAL,
        unsafe extern "C" fn(*mut c_void, QueueWork, *mut c_void, *mut c_void, u8) -> i32,
        owner,
        run,
        cancel,
        argument,
        event
    )
}
pub fn bt_queue_free_addr() -> *mut c_void {
    fw::BT_QUEUE_FREE as *mut c_void
}
pub unsafe fn bt_l2cap_owner() -> *mut c_void {
    unsafe { core::ptr::read_volatile(fw::BT_L2CAP_OWNER as *const *mut c_void) }
}
pub type BtGapTransportReceive = extern "C" fn(*mut core::ffi::c_void, *mut u8, i32) -> i32;
/// Offset of the pointer to the receive cell inside the host state.
const GAP_STATE_RECEIVE_CELL: usize = 0x28;
/// The word that holds the receive handler, once Bluetooth has set it up.
unsafe fn gap_receive_cell() -> Option<*mut u32> {
    unsafe {
        let owner = core::ptr::read_volatile(fw::GAP_HOST_OWNER as *const *const usize);
        if owner.is_null() {
            return None;
        }
        let state = core::ptr::read_volatile(owner);
        if state == 0 {
            return None;
        }
        let cell = core::ptr::read_volatile((state + GAP_STATE_RECEIVE_CELL) as *const *mut u32);
        (!cell.is_null()).then_some(cell)
    }
}
/// Whether another module already handles incoming packets. Reads only.
pub unsafe fn bt_gap_receive_taken(hook: BtGapTransportReceive) -> bool {
    unsafe {
        gap_receive_cell().is_some_and(|cell| {
            let current = core::ptr::read_volatile(cell) as usize;
            current != hook as usize && current != fw::GAP_HOST_STOCK_RECEIVE
        })
    }
}
pub unsafe fn bt_gap_install_receive_hook(hook: BtGapTransportReceive) -> bool {
    unsafe {
        let Some(cell) = gap_receive_cell() else {
            return false;
        };
        let replacement = hook as usize as u32;
        let current = core::ptr::read_volatile(cell);
        if current != replacement && current as usize != fw::GAP_HOST_STOCK_RECEIVE {
            return false;
        }
        core::ptr::write_volatile(cell, replacement);
        core::ptr::read_volatile(cell) == replacement
    }
}
pub unsafe fn bt_gap_stock_receive(state: *mut c_void, packet: *mut u8, length: i32) -> i32 {
    call!(
        GAP_HOST_STOCK_RECEIVE,
        unsafe extern "C" fn(*mut c_void, *mut u8, i32) -> i32,
        state,
        packet,
        length
    )
}

pub struct SdpSourceRecord;

impl SdpSourceRecord {
    pub const ATTRIBUTES: [(u16, &'static [u8]); 6] = [
        // ServiceClassIDList: AudioSource
        (0x0001, ALIGNED_SERVICE_CLASS.as_slice()),
        // ProtocolDescriptorList: L2CAP(0x0100) + AVDTP(0x0019, 0x0103)
        (0x0004, ALIGNED_PROTOCOL.as_slice()),
        // BrowseGroupList: PublicBrowseRoot
        (0x0005, ALIGNED_BROWSE.as_slice()),
        // BluetoothProfileDescriptorList: AVDTP 1.3
        (0x0009, ALIGNED_PROFILE.as_slice()),
        // ServiceName
        (0x0100, ALIGNED_SERVICE_NAME.as_slice()),
        // SupportedFeatures: streaming
        (0x0311, ALIGNED_FEATURES.as_slice()),
    ];
}

/// AVRCP Controller/Target SDP record advertised alongside the A2DP source.
pub struct SdpAvrcpControllerRecord;

impl SdpAvrcpControllerRecord {
    pub const ATTRIBUTES: [(u16, &'static [u8]); 6] = [
        (0x0001, ALIGNED_AVRCP_SERVICE_CLASS.as_slice()),
        (0x0004, ALIGNED_AVRCP_PROTOCOL.as_slice()),
        (0x0005, ALIGNED_BROWSE.as_slice()),
        (0x0009, ALIGNED_AVRCP_PROFILE.as_slice()),
        (0x0100, ALIGNED_AVRCP_SERVICE_NAME.as_slice()),
        (0x0311, ALIGNED_AVRCP_FEATURES.as_slice()),
    ];
}

// Each SDP encoded value lives in a 4-byte-aligned static. With function
// sections merged (lean module link), separate byte arrays otherwise abut inside
// one `.rodata`, and a window spanning the tail of one value and the `0x25 0x0c`
// ServiceName header forms an accidental 0x0cXXXXXX word that the verifier
// (CAN-P1-011) flags as an unapproved embedded address. Alignment inserts zero
// padding between values, keeping every aligned 4-byte word safe.
#[repr(align(4))]
struct AlignedValue<const N: usize>([u8; N]);
impl<const N: usize> AlignedValue<N> {
    const fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

const ALIGNED_SERVICE_CLASS: AlignedValue<5> = AlignedValue([0x35, 0x03, 0x19, 0x11, 0x0a]);
const ALIGNED_PROTOCOL: AlignedValue<18> = AlignedValue([
    0x35, 0x10, 0x35, 0x06, 0x19, 0x01, 0x00, 0x09, 0x00, 0x19, 0x35, 0x06, 0x19, 0x11, 0x0d, 0x09,
    0x01, 0x03,
]);
const ALIGNED_BROWSE: AlignedValue<5> = AlignedValue([0x35, 0x03, 0x19, 0x10, 0x02]);
const ALIGNED_PROFILE: AlignedValue<10> =
    AlignedValue([0x35, 0x08, 0x35, 0x06, 0x19, 0x11, 0x0d, 0x09, 0x01, 0x03]);
const ALIGNED_SERVICE_NAME: AlignedValue<14> = AlignedValue([
    0x25, 0x0c, b'A', b'u', b'd', b'i', b'o', b' ', b'S', b'o', b'u', b'r', b'c', b'e',
]);
const ALIGNED_FEATURES: AlignedValue<3> = AlignedValue([0x09, 0x00, 0x01]);
const ALIGNED_AVRCP_SERVICE_CLASS: AlignedValue<11> = AlignedValue([
    0x35, 0x09, 0x19, 0x11, 0x0e, 0x19, 0x11, 0x0f, 0x19, 0x11, 0x0c,
]);
const ALIGNED_AVRCP_PROTOCOL: AlignedValue<18> = AlignedValue([
    0x35, 0x10, 0x35, 0x06, 0x19, 0x01, 0x00, 0x09, 0x00, 0x17, 0x35, 0x06, 0x19, 0x00, 0x17, 0x09,
    0x01, 0x04,
]);
const ALIGNED_AVRCP_PROFILE: AlignedValue<10> =
    AlignedValue([0x35, 0x08, 0x35, 0x06, 0x19, 0x11, 0x0e, 0x09, 0x01, 0x06]);
const ALIGNED_AVRCP_SERVICE_NAME: AlignedValue<23> = AlignedValue([
    0x25, 0x15, b'V', b'e', b'l', b'a', b' ', b'M', b'e', b'd', b'i', b'a', b' ', b'C', b'o', b'n',
    b't', b'r', b'o', b'l', b'l', b'e', b'r',
]);
const ALIGNED_AVRCP_FEATURES: AlignedValue<3> = AlignedValue([0x09, 0x00, 0x01]);

/// Announces a service with these attributes and answers its handle, or 0 if that failed. If the
/// band announces exactly this already, that record stays the only one: some bands keep their
/// records when Bluetooth goes off. Only on the task that owns Bluetooth.
pub unsafe fn sdp_announce(attributes: &[(u16, &[u8])]) -> u32 {
    unsafe {
        if let Some(handle) = sdp_find(attributes) {
            return handle;
        }
        // The firmware also has a builder, but it starts from the serial-port
        // template and keeps the length of values it replaces. The module supplies
        // every attribute, so start from an empty list. The list has a four-byte
        // ownership prefix, followed by two words.
        let allocation = bt_alloc(12).cast::<u8>();
        if allocation.is_null() {
            return 0;
        }
        core::ptr::write_bytes(allocation, 0, 12);
        let builder = allocation.add(4).cast();
        for (id, value) in attributes {
            sdp_set_raw_attribute(builder, *id, 0, value.len() as u16, value.as_ptr().cast());
        }
        sdp_commit(builder)
    }
}

/// The handle of a record that has all of these attributes. The word at `SDP_RECORDS` leads to
/// the list. Records and attributes each have the address of the next one right before them; an
/// attribute is its number, its length and its value, number 0 the record's handle.
unsafe fn sdp_find(attributes: &[(u16, &[u8])]) -> Option<u32> {
    /// More than any band has; only for the case that the list is not what it should be.
    const MOST: usize = 64;
    const SDP_RECORDS: usize = 0x200B_7890;
    let table = memory_word(memory_word(SDP_RECORDS).filter(|list| *list != 0)?)?;
    let mut record = memory_word(table + 8)?;
    for _ in 0..MOST {
        if record == 0 {
            break;
        }
        let (mut same, mut handle) = (0, 0);
        let mut attribute = memory_word(record)?;
        for _ in 0..MOST {
            if attribute == 0 {
                break;
            }
            let head = memory_word(attribute)?;
            // SAFETY: the firmware keeps the value right behind number and length.
            let value =
                unsafe { core::slice::from_raw_parts((attribute + 4) as *const u8, head >> 16) };
            match (head as u16, value) {
                (0, [0x0A, number @ ..]) if number.len() == 4 => {
                    handle = number
                        .iter()
                        .fold(0, |all, byte| all << 8 | u32::from(*byte));
                }
                known => same += usize::from(attributes.contains(&known)),
            }
            attribute = memory_word(attribute - 4)?;
        }
        if same == attributes.len() && handle != 0 {
            return Some(handle);
        }
        record = memory_word(record - 4)?;
    }
    None
}

unsafe fn sdp_set_raw_attribute(
    builder: *mut c_void,
    id: u16,
    prefix: u16,
    length: u16,
    value: *const c_void,
) -> *mut u8 {
    call!(
        SDP_SET_RAW_ATTRIBUTE,
        unsafe extern "C" fn(*mut c_void, u16, u16, u16, *const c_void) -> *mut u8,
        builder,
        id,
        prefix,
        length,
        value
    )
}
unsafe fn sdp_commit(builder: *mut c_void) -> u32 {
    call!(
        SDP_COMMIT,
        unsafe extern "C" fn(*mut c_void) -> u32,
        builder
    )
}
pub unsafe fn sdp_unregister(handle: u32) -> i32 {
    call!(SDP_UNREGISTER, unsafe extern "C" fn(u32) -> (), handle);
    0
}

pub const O_RDONLY: i32 = 1;
pub const O_RDWR: i32 = 3;
pub unsafe fn nuttx_open(path: *const u8, flags: i32) -> i32 {
    call!(
        OPEN,
        unsafe extern "C" fn(*const u8, i32) -> i32,
        path,
        flags
    )
}
pub unsafe fn nuttx_create(path: *const u8, flags: i32, mode: u32) -> i32 {
    call!(
        OPEN,
        unsafe extern "C" fn(*const u8, i32, u32) -> i32,
        path,
        flags,
        mode
    )
}
pub unsafe fn nuttx_close(fd: i32) -> i32 {
    call!(CLOSE, unsafe extern "C" fn(i32) -> i32, fd)
}
pub unsafe fn nuttx_read(fd: i32, buffer: *mut c_void, count: u32) -> i32 {
    call!(
        READ,
        unsafe extern "C" fn(i32, *mut c_void, u32) -> i32,
        fd,
        buffer,
        count
    )
}
pub unsafe fn nuttx_write(fd: i32, buffer: *const c_void, count: u32) -> i32 {
    call!(
        WRITE,
        unsafe extern "C" fn(i32, *const c_void, u32) -> i32,
        fd,
        buffer,
        count
    )
}
pub unsafe fn nuttx_lseek(fd: i32, offset: i64, whence: i32) -> i64 {
    call!(
        LSEEK,
        unsafe extern "C" fn(i32, i64, i32) -> i64,
        fd,
        offset,
        whence
    )
}
/// Null when the folder cannot be opened.
pub unsafe fn nuttx_opendir(path: *const u8) -> *mut c_void {
    call!(
        OPENDIR,
        unsafe extern "C" fn(*const u8) -> *mut c_void,
        path
    )
}
/// The next entry: its kind in the first byte, then its zero-terminated name.
/// Null at the end; valid until the next call.
pub unsafe fn nuttx_readdir(folder: *mut c_void) -> *const u8 {
    call!(
        READDIR,
        unsafe extern "C" fn(*mut c_void) -> *const u8,
        folder
    )
}
pub unsafe fn nuttx_closedir(folder: *mut c_void) -> i32 {
    call!(CLOSEDIR, unsafe extern "C" fn(*mut c_void) -> i32, folder)
}
/// What `statfs` tells about a file system; `blocks` and `available` count
/// blocks of `block` bytes. The layout is what the firmware's two functions for
/// the phone use, 0x0c3df232 ("totalstorage") and 0x0c3df296
/// ("availablestorage"): they multiply the words at 8 and 16, and at 8 and 32.
/// The function itself clears 64 bytes.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct StorageInfo {
    _kind: [u32; 2],
    pub block: u32,
    _gap: u32,
    pub blocks: u64,
    pub free: u64,
    pub available: u64,
    _files: [u64; 3],
}
/// 0 if it worked. Names itself: it asserts with "vfs/fs_statfs.c". Not among
/// the generated symbols yet.
pub unsafe fn nuttx_statfs(path: *const u8, out: *mut StorageInfo) -> i32 {
    const STATFS: usize = 0x0C39_59F4;
    let statfs: unsafe extern "C" fn(*const u8, *mut StorageInfo) -> i32 =
        unsafe { core::mem::transmute(fw::code(STATFS)) };
    unsafe { statfs(path, out) }
}
/// Whether files on /data can be used now without waiting for another task.
///
/// All of yaffs is behind one mutex, at 0x2008ead4. Every operation takes it at
/// 0x0c39c574 (with `nxmutex_lock`, 0x0c118a24) and gives it back at 0x0c39c584.
/// Its first half-word counts like a semaphore: 1 while nobody holds it, less
/// otherwise. The firmware does not lift the priority of a task that holds it:
/// `nxsem_wait` (0x0c0e89c0) knows no holders. So a low task that is stopped in the
/// middle of its file work keeps everybody waiting. In the emulator the band's log
/// service (100) did so nearly every time the screen woke up and the UI task (102)
/// drew.
///
/// A task that sees `true` and goes on at once can only be overtaken by one of a
/// higher priority.
pub fn nuttx_storage_is_free() -> bool {
    const YAFFS_MUTEX: usize = 0x2008_EAD4;
    // SAFETY: a word of the firmware's own data, there since it started.
    unsafe { core::ptr::read_volatile(YAFFS_MUTEX as *const i16) > 0 }
}

/// A word of the band's own memory, or `None` if there is no memory at this address.
fn memory_word(address: usize) -> Option<usize> {
    let memory = (0x2000_0000..0x2018_0000).contains(&address)
        || (0x3C00_0000..0x3D00_0000).contains(&address);
    // SAFETY: always readable, and a whole word of it.
    (memory && address & 3 == 0)
        .then(|| unsafe { core::ptr::read_volatile(address as *const u32) } as usize)
}

/// How many bytes are free in the band's store for pictures, all pieces together.
///
/// The drawing code has a heap of 6 MB for them. The function that hands out its memory
/// (0x0c2a1404, "lv_nuttx_image_cache.c") finds it through the word at 0x200a2508: that leads
/// to a pointer, that one to a record, and the record's word at 8 to the heap. A heap has its
/// size in the word at 0x10 and what is in use in the word at 0x18, where `mm_malloc`
/// (0x0c121ba4) counts. If it is full, the band throws icons away and reads them again later.
///
/// Only from the UI task, which alone draws.
pub fn lvgl_free_picture_memory() -> u32 {
    const STORE: usize = 0x200A_2508;
    let free = || {
        let record = memory_word(memory_word(STORE)?)?;
        let heap = memory_word(record.checked_add(8)?)?;
        Some(memory_word(heap + 0x10)?.saturating_sub(memory_word(heap + 0x18)?))
    };
    free().map_or(0, |free| free as u32)
}

/// How many packets the radio chip still holds for the radio link with this number.
///
/// The Bluetooth program keeps a record for each link. It finds one by its number at
/// 0x0c3bba44: the first is in the word at 0x10 of the object that the pointer at 0x200b7610
/// leads to, the next one 8 bytes before each. The number is the half-word at 8, the kind the
/// byte at 0xc (1: classic Bluetooth, which carries the music). The half-word at 0x10 grows
/// with every piece handed to the chip (0x0c3b97bc) and shrinks when the chip reports pieces
/// as sent (0x0c3bbfc2, the event "Number Of Completed Packets").
///
/// Only from the task that runs the Bluetooth program, because nobody else changes the records.
/// `None` if there is no such link.
pub fn bt_packets_in_radio(link: u16) -> Option<u16> {
    const PROGRAM: usize = 0x200B_7610;
    let word = memory_word;
    let mut record = word(word(word(PROGRAM)?)? + 0x10)?;
    // The band never has so many links.
    for _ in 0..16 {
        if word(record + 8)? as u16 == link && word(record + 0xC)? as u8 == 1 {
            return Some(word(record + 0x10)? as u16);
        }
        record = word(record.checked_sub(8)?)?;
    }
    None
}

/// Gives the calling task another priority and answers the one it had.
///
/// `nxsched_set_param` (0x0c0e86cc) is what `sched_setparam` (0x0c0e8708) and the
/// firmware's own `pthread_setschedparam` end in. For process 0 it takes the running
/// task, whose record is at 0x20093a80 (priority: byte 0x10), and changes it with
/// `nxsched_set_priority` (0x0c0e8550, "sched/sched_setpriority.c").
///
/// # Safety
/// Only from a task, not from an interrupt.
pub unsafe fn nuttx_set_own_priority(priority: u8) -> u8 {
    const NXSCHED_SET_PARAM: usize = 0x0C0E_86CC;
    unsafe {
        let set: unsafe extern "C" fn(i32, *const i32) -> i32 =
            core::mem::transmute(fw::code(NXSCHED_SET_PARAM));
        let before = own_priority();
        let wanted = i32::from(priority);
        let _ = set(0, &wanted);
        before
    }
}

/// The running task's priority.
unsafe fn own_priority() -> u8 {
    const THIS_TASK: usize = 0x2009_3A80;
    const PRIORITY: usize = 0x10;
    unsafe {
        let task = core::ptr::read_volatile(THIS_TASK as *const *const u8);
        core::ptr::read_volatile(task.add(PRIORITY))
    }
}

// ---------------------------------------------------------------------------
// The touch chip
// ---------------------------------------------------------------------------
//
// The firmware's driver of the I2C buses ("chip/bes_i2c.c", 0x0c11f31c) waits for an answer
// by reading the chip's status again and again, until the chip's clock, 16384 a second, has
// counted 16000. For these 977 ms nobody below its priority gets a turn. The touch chip is
// asked by three tasks:
//
// - the display's task (104), about 20 times whenever the screen comes on. The power
//   manager calls it with interrupts held back (0x0c0f1f14), so if this one waits, the
//   whole band stands still, whatever priority the others have;
// - "hpwork" (224) for every touch. The timers of the music end there, too;
// - "lpwork" (90) every 5 seconds. The driver has no lock, and a read begins with emptying
//   the receive buffer (0x0c56e1fa): a touch that comes in after this task has asked and
//   before it has fetched its answer takes that answer away.
//
// On a real band this made four holes in the music of 897 to 985 ms, all when a tap was to
// wake the screen, and the screen stayed dark for as long. One answer that did not come
// gave the same numbers in the emulator. Why it does not come there is not known.
//
// The bus object points to a table of functions, and [`touch_guard`] puts another table
// there. With it an alarm ends a wait after 20 ms, and the drivers ask again by themselves,
// as they always did after 977. Should the chip need more time, a touch and the display get
// twice as much at each new try. Interrupts are let through for the alarm; only a touch still
// has to wait if the task held it back. And a task that asks has a higher priority than all
// others that do for as long as its question takes, about 0.3 ms: so they take turns.

/// `{transfer, reset, 0, 0}` in the flash; only this driver has it.
const BUS_TABLE: u32 = 0x2C64_2D00;
const BUS_TRANSFER: usize = 0x0C11_F31C;
const BUS_RESET: usize = 0x0C11_F2E8;
/// In the bus object: its number. Buses that are made of plain pins have 255.
const BUS_NUMBER: usize = 0x10;
/// One entry of 12 bytes for each of the chip's eight buses; it begins with the address of
/// the registers.
const BUS_CHIPS: usize = 0x0C79_2A28;
/// The two touch drivers in the firmware, for chips by Hynitron and Zinitix: the word that
/// points to the driver's record if the band has that chip, and where in the record its job
/// for "hpwork" is.
const TOUCH_DRIVERS: [(usize, usize); 2] = [(0x2009_679C, 0x58), (0x2009_6CDC, 0x80)];
const TOUCH_BUS: usize = 0x44;
/// "hpwork", the highest task that asks the touch chip, and one above it.
const TOUCH_TASK: u8 = 224;
const TOUCH_FIRST: u8 = 225;
const CHIP_CLOCK_HZ: u32 = 16_384;
/// Who asks: a touch, the display when the screen comes on, the check every 5 seconds. The
/// letters stand on the player's page.
const TOUCH: usize = 0;
const SCREEN: usize = 1;
const CHECK: usize = 2;
const LETTERS: [u8; 3] = *b"TSC";
/// An answer takes less than a millisecond. Each time a wait had to be ended, the next
/// question of the same kind may take twice as long, up to the second value; an answer ends
/// that. The check asks several times in a row, and with the guard above everybody else. If
/// the chip stays mute for longer, that must not cost the music anything.
const PATIENCE_MS: u32 = 20;
const MOST_PATIENCE_MS: [u32; 3] = [320, 320, 40];

type BusTransfer = unsafe extern "C" fn(*mut c_void, *mut BusMessage, i32) -> i32;
type BusReset = unsafe extern "C" fn(*mut c_void) -> i32;

/// What a driver hands to the bus: bytes to write, or room for an answer.
#[repr(C)]
struct BusMessage {
    hertz: u32,
    _address_and_flags: u32,
    _bytes: *mut u8,
    length: i32,
}
const _: () =
    assert!(core::mem::size_of::<usize>() != 4 || core::mem::size_of::<BusMessage>() == 16);

#[repr(C)]
struct BusTable(BusTransfer, BusReset, u32, u32);
static TOUCH_TABLE: BusTable = BusTable(touch_transfer, touch_reset, 0, 0);

/// One of the system's own timers ("wdog"): it calls its function in an interrupt.
#[repr(C, align(8))]
struct Alarm(UnsafeCell<[u32; 6]>);
// SAFETY: only the system uses what is in it, and it guards that itself.
unsafe impl Sync for Alarm {}
static TOUCH_ALARM: Alarm = Alarm(UnsafeCell::new([0; 6]));
static ALARM_IS_SET: AtomicU32 = AtomicU32::new(0);

/// The registers of the touch chip's bus, and the driver's job for "hpwork".
static TOUCH_REGISTERS: AtomicU32 = AtomicU32::new(0);
static TOUCH_JOB: AtomicU32 = AtomicU32::new(0);
/// When a task began to wait for the chip, by its clock; 0 while nobody does.
static ASKED_AT: AtomicU32 = AtomicU32::new(0);
/// The last question that was given up, by the same time.
static GIVEN_UP: AtomicU32 = AtomicU32::new(0);
/// How long the next question of each kind may take, without the time for its bytes, and
/// the present one.
static PATIENCE: [AtomicU32; 3] = [const { AtomicU32::new(PATIENCE_MS) }; 3];
static LIMIT: AtomicU32 = AtomicU32::new(PATIENCE_MS);

static TOUCHES_HELD: AtomicU32 = AtomicU32::new(0);
static WAITS_ENDED: AtomicU32 = AtomicU32::new(0);
static LONGEST_WAIT: AtomicU32 = AtomicU32::new(0);
/// Who asks now, and who asked when a wait was ended last: a letter.
static WHO_ASKS: AtomicU32 = AtomicU32::new(0);
static WHO_WAITED: AtomicU32 = AtomicU32::new(0);

/// What the guard has seen since [`touch_report_anew`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TouchReport {
    /// The guard is in place. If not, the numbers say nothing.
    pub guarded: bool,
    /// Touches that came in while another task asked the chip. Without the guard each of
    /// them could have taken that task's answer away.
    pub held: u32,
    /// Waits that the alarm had to end, and the letter of the task that waited last: `T` for
    /// a touch, `S` for the screen, `C` for the check every 5 seconds; 0 if there was none.
    pub ended: u32,
    pub who: u8,
    /// The longest that a task waited for the chip.
    pub longest_ms: u32,
}

pub fn touch_report() -> TouchReport {
    let longest = LONGEST_WAIT.load(Ordering::Acquire).min(CHIP_CLOCK_HZ * 60);
    TouchReport {
        guarded: TOUCH_JOB.load(Ordering::Acquire) != 0,
        held: TOUCHES_HELD.load(Ordering::Acquire),
        ended: WAITS_ENDED.load(Ordering::Acquire),
        who: WHO_WAITED.load(Ordering::Acquire) as u8,
        longest_ms: (longest * 1000).div_ceil(CHIP_CLOCK_HZ),
    }
}

pub fn touch_report_anew() {
    for number in [&TOUCHES_HELD, &WAITS_ENDED, &LONGEST_WAIT, &WHO_WAITED] {
        number.store(0, Ordering::Release);
    }
}

/// Puts the guard in front of the touch chip and answers whether it is there. It leaves
/// everything alone if the driver is not one it knows, or if its table is not the
/// firmware's own.
///
/// # Safety
/// The module must never be unloaded afterwards. Only from a task.
pub unsafe fn touch_guard() -> bool {
    let is_data = |address: u32| (0x2000_0000..0x2018_0000).contains(&address) && address % 4 == 0;
    let word = |address: usize| unsafe { core::ptr::read_volatile(address as *const u32) };
    for (driver, job) in TOUCH_DRIVERS {
        let record = word(driver);
        if !is_data(record) {
            continue;
        }
        let bus = word(record as usize + TOUCH_BUS);
        if !is_data(bus) {
            continue;
        }
        let (table, own) = (bus as usize as *mut u32, &raw const TOUCH_TABLE as u32);
        let now = word(bus as usize);
        if now == own {
            return true;
        }
        let functions = [word(BUS_TABLE as usize), word(BUS_TABLE as usize + 4)];
        if now != BUS_TABLE || functions != [BUS_TRANSFER as u32 | 1, BUS_RESET as u32 | 1] {
            continue;
        }
        let number = word(bus as usize + BUS_NUMBER) & 0xff;
        let registers = match number {
            0..8 => word(BUS_CHIPS + 12 * number as usize),
            _ => 0,
        };
        TOUCH_REGISTERS.store(registers, Ordering::Release);
        TOUCH_JOB.store(record + job as u32, Ordering::Release);
        // Whoever asks right now has already read the old table and finishes with it.
        unsafe { core::ptr::write_volatile(table, own) };
        return true;
    }
    false
}

/// The clock that the driver measures its patience with. It only reads a register.
fn chip_clock() -> u32 {
    const CHIP_CLOCK: usize = 0x0C4E_0E98;
    let clock: unsafe extern "C" fn() -> u32 =
        unsafe { core::mem::transmute(fw::code(CHIP_CLOCK)) };
    unsafe { clock() }
}

/// Ticks of that clock since then. `then` may lie one tick ahead, because it is never 0.
fn ticks_since(then: u32) -> u32 {
    (chip_clock().wrapping_sub(then) as i32).max(0) as u32
}

fn in_interrupt() -> bool {
    let number: u32;
    // SAFETY: only reads the number of the interrupt that runs now.
    unsafe {
        core::arch::asm!("mrs {}, ipsr", out(reg) number, options(nomem, nostack, preserves_flags));
    }
    number != 0
}

/// Interrupts of this priority number and above are held back; 0 lets all of them through.
/// The firmware's critical sections use 0x80.
fn held_back() -> u32 {
    let level: u32;
    // SAFETY: only reads the register.
    unsafe {
        core::arch::asm!("mrs {}, basepri", out(reg) level, options(nomem, nostack, preserves_flags));
    }
    level
}

unsafe fn hold_back(level: u32) {
    unsafe {
        core::arch::asm!("msr basepri, {}", "isb", in(reg) level, options(nostack, preserves_flags));
    }
}

/// The interrupt of the pins, a touch among them: number 44, as the firmware sets it up at
/// 0x0c56cc86. What comes while it is off is not lost, it only waits.
unsafe fn let_pins_interrupt(yes: bool) {
    const SET_ENABLE: usize = 0xE000_E100;
    const CLEAR_ENABLE: usize = 0xE000_E180;
    const PINS: usize = 44;
    let register = if yes { SET_ENABLE } else { CLEAR_ENABLE } + PINS / 32 * 4;
    unsafe {
        core::ptr::write_volatile(register as *mut u32, 1 << (PINS % 32));
        core::arch::asm!("dsb", "isb", options(nostack, preserves_flags));
    }
}

/// Whether a touch waits for "hpwork" to deal with it: its job has a function at 0x18.
fn a_touch_waits() -> bool {
    let job = TOUCH_JOB.load(Ordering::Acquire) as usize;
    job != 0 && unsafe { core::ptr::read_volatile((job + 0x18) as *const u32) } != 0
}

/// Runs `ask` while no other task can ask the touch chip, but the alarm can ring. It gets to
/// know who asks.
fn in_turn(ask: impl FnOnce(usize) -> i32) -> i32 {
    // SAFETY: a task changes only itself, and everything is as before at the end. The power
    // manager's callbacks sleep in between, so its critical section is open there anyway.
    unsafe {
        let level = held_back();
        let (usual, waited) = (own_priority(), a_touch_waits());
        let who = match (level, usual) {
            (0, TOUCH_TASK..) => TOUCH,
            (0, _) => CHECK,
            _ => SCREEN,
        };
        WHO_ASKS.store(LETTERS[who].into(), Ordering::Release);
        if usual < TOUCH_TASK {
            nuttx_set_own_priority(TOUCH_FIRST);
        }
        let result = if level == 0 {
            ask(who)
        } else {
            let_pins_interrupt(false);
            hold_back(0);
            let result = ask(who);
            hold_back(level);
            let_pins_interrupt(true);
            result
        };
        if usual < TOUCH_TASK {
            if level == 0 && !waited && a_touch_waits() {
                TOUCHES_HELD.fetch_add(1, Ordering::AcqRel);
            }
            nuttx_set_own_priority(usual);
        }
        result
    }
}

/// Milliseconds that the bytes themselves need on the bus, nine bits for each.
unsafe fn time_on_the_bus(messages: *const BusMessage, count: i32) -> u32 {
    let ms = |at| {
        let message = unsafe { &*messages.add(at) };
        let bits = message.length.clamp(0, 1 << 16) as u32 * 9;
        bits * 10 / (message.hertz.max(100_000) / 100)
    };
    (0..count.clamp(0, 8) as usize).map(ms).sum()
}

unsafe extern "C" fn touch_transfer(
    bus: *mut c_void,
    messages: *mut BusMessage,
    count: i32,
) -> i32 {
    let transfer: BusTransfer = unsafe { core::mem::transmute(fw::code(BUS_TRANSFER)) };
    if in_interrupt() {
        return unsafe { transfer(bus, messages, count) };
    }
    in_turn(|who| {
        let patience = PATIENCE[who].load(Ordering::Acquire);
        let limit = patience + unsafe { time_on_the_bus(messages, count) };
        LIMIT.store(limit, Ordering::Release);
        let since = chip_clock() | 1;
        ASKED_AT.store(since, Ordering::Release);
        if ALARM_IS_SET.swap(1, Ordering::AcqRel) == 0 {
            set_alarm(limit);
        }
        let result = unsafe { transfer(bus, messages, count) };
        ASKED_AT.store(0, Ordering::Release);
        LONGEST_WAIT.fetch_max(ticks_since(since), Ordering::AcqRel);
        if result >= 0 {
            PATIENCE[who].store(PATIENCE_MS, Ordering::Release);
        } else if GIVEN_UP.load(Ordering::Acquire) == since {
            let more = (2 * patience).min(MOST_PATIENCE_MS[who]);
            PATIENCE[who].store(more, Ordering::Release);
        }
        result
    })
}

unsafe extern "C" fn touch_reset(bus: *mut c_void) -> i32 {
    let reset: BusReset = unsafe { core::mem::transmute(fw::code(BUS_RESET)) };
    if in_interrupt() {
        return unsafe { reset(bus) };
    }
    in_turn(|_| unsafe { reset(bus) })
}

/// `wd_start` (0x0c0e9ae4) counts ticks of 100 us, like `work_queue`, which uses it.
fn set_alarm(delay_ms: u32) {
    const WD_START: usize = 0x0C0E_9AE4;
    type Start = unsafe extern "C" fn(*mut [u32; 6], i64, extern "C" fn(u32), u32) -> i32;
    let start: Start = unsafe { core::mem::transmute(fw::code(WD_START)) };
    let ticks = i64::from(delay_ms) * 10;
    unsafe { start(TOUCH_ALARM.0.get(), ticks, touch_alarm, 0) };
}

/// In the timer's interrupt. The alarm stays set as long as somebody asks the chip, so
/// that it costs nothing to set it for every question.
extern "C" fn touch_alarm(_: u32) {
    const LOOK_AGAIN_MS: u32 = 5;
    let since = ASKED_AT.load(Ordering::Acquire);
    if since == 0 {
        ALARM_IS_SET.store(0, Ordering::Release);
        return;
    }
    let waited_ms = ticks_since(since) * 1000 / CHIP_CLOCK_HZ;
    let limit = LIMIT.load(Ordering::Acquire);
    if waited_ms < limit {
        set_alarm(limit - waited_ms);
        return;
    }
    if GIVEN_UP.swap(since, Ordering::AcqRel) != since {
        WAITS_ENDED.fetch_add(1, Ordering::AcqRel);
        WHO_WAITED.store(WHO_ASKS.load(Ordering::Acquire), Ordering::Release);
    }
    end_the_wait();
    set_alarm(LOOK_AGAIN_MS);
}

/// Reading more than the receive buffer holds is an error for the bus chip, and it keeps a
/// flag for that (bit 0 of 0x34). The firmware's loops look for such flags in every round
/// (0x0c56d42c, mask 0x4b), clear them and come back with an error.
fn end_the_wait() {
    const DATA: usize = 0x10;
    const RECEIVED: usize = 0x78;
    const BUFFER: u32 = 64;
    let registers = TOUCH_REGISTERS.load(Ordering::Acquire) as usize;
    if registers == 0 {
        return;
    }
    let read = |at: usize| unsafe { core::ptr::read_volatile((registers + at) as *const u32) };
    for _ in 0..BUFFER {
        let empty = read(RECEIVED) == 0;
        read(DATA);
        if empty {
            break;
        }
    }
}
pub unsafe fn nuttx_fsync(fd: i32) -> i32 {
    call!(FSYNC, unsafe extern "C" fn(i32) -> i32, fd)
}
pub unsafe fn nuttx_mkdir(path: *const u8, mode: u32) -> i32 {
    call!(
        MKDIR,
        unsafe extern "C" fn(*const u8, u32) -> i32,
        path,
        mode
    )
}
pub unsafe fn nuttx_ioctl(fd: i32, command: u32, argument: usize) -> i32 {
    call!(
        IOCTL,
        unsafe extern "C" fn(i32, u32, usize) -> i32,
        fd,
        command,
        argument
    )
}
pub unsafe fn get_errno() -> i32 {
    let p = call!(ERRNO_LOCATION, unsafe extern "C" fn() -> *const i32);
    unsafe { p.read() }
}
pub unsafe fn nuttx_unlink(path: *const u8) -> i32 {
    call!(UNLINK, unsafe extern "C" fn(*const u8) -> i32, path)
}
pub unsafe fn nuttx_rename(old: *const u8, new: *const u8) -> i32 {
    call!(
        RENAME,
        unsafe extern "C" fn(*const u8, *const u8) -> i32,
        old,
        new
    )
}

pub unsafe fn clock_gettime(clock: u32, time: *const stock_timespec_t) -> i32 {
    call!(
        CLOCK_GETTIME,
        unsafe extern "C" fn(u32, *const stock_timespec_t) -> i32,
        clock,
        time
    )
}
pub unsafe fn register_driver(
    path: *const u8,
    fops: *const c_void,
    _mode: u32,
    private: *mut c_void,
) -> i32 {
    call!(
        REGISTER_DRIVER,
        unsafe extern "C" fn(*const u8, *const c_void, *mut c_void) -> i32,
        path,
        fops,
        private
    )
}
