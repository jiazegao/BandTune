//! The Xiaomi Smart Band 10 with firmware 3.1.33.

use super::*;

mod addresses;
pub mod screen;
mod touch;

pub use addresses::*;
pub use touch::*;

/// Only the Band 10 Pro has these two.
pub(crate) const BT_ADAPTER_GET_INSTANCE: usize = 0;
pub(crate) const SDP_BUILDER_CREATE: usize = 0;
pub(crate) const TIMERS_HAVE_NAMES: bool = false;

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

/// The stock table of this firmware ends after the link-mode slot.
pub const STOCK_CALLBACK_WORDS: usize = 15;
pub const STOCK_CALLBACK_PAIR_REQUEST_SLOT: usize = 5;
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
    const BOUND_PHONE: usize = 0x2009_CD42;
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

pub unsafe fn bt_buffer_new(length: u16, headroom: u16) -> *mut StockBuffer {
    call!(
        BT_BUFFER_NEW,
        unsafe extern "C" fn(u16, u16) -> *mut StockBuffer,
        length,
        headroom
    )
}

/// Offset of the pointer to the receive cell inside the host state.
const GAP_STATE_RECEIVE_CELL: usize = 0x28;

/// The word that holds the receive handler, once Bluetooth has set it up.
pub(crate) unsafe fn gap_receive_cell() -> Option<*mut u32> {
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
