//! Requests to the band's Bluetooth service: searching, pairing, and what the band is paired with.
//!
//! The client belongs to the program "miwear_bluetooth". Pages run in another program, "miwear",
//! and the Bluetooth owner in a third one, "bluetoothd". Open files belong to a program, so the
//! firmware's own request function, which sends by file number, fails from both: the emulated
//! 3.1.33 answers "failed" and every state reads as off. This version looks the file up in the
//! owning program and sends through the socket itself. The rest follows the firmware's function:
//! one request at a time under the client's lock, and the answer wakes the caller through the
//! client's semaphore.
//!
//! How long a request is, where things are in it and the numbers of the requests are different from
//! one generation of firmwares to the next, see `service` in the folder of each band.

use super::*;
use fw::service as its;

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

/// For the Band 9 Pro. Here the client's callbacks tell when Bluetooth goes off or on.
pub unsafe fn bt_notice_state() {}

const CLIENT_LOCK: usize = 0x08;
const CLIENT_PROGRAM: &[u8] = b"miwear_bluetooth\0";
const TASK_GROUP: usize = 0x08;
const FILE_INODE: usize = 0x10;
const FILE_PRIVATE: usize = 0x14;
const INODE_FLAGS: usize = 0x0e;
const INODE_SOCKET: u16 = 9;
const STATUS_FAILED: i32 = 1;
const ERR_UNSUPPORTED: i32 = -38;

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
        let name = task.add(fw::TASK_NAME);
        let same = |(at, byte): (usize, &u8)| name.add(at).read() == *byte;
        if CLIENT_PROGRAM.iter().enumerate().all(same) {
            let group = task.add(TASK_GROUP).cast::<usize>().read();
            if group != 0 {
                files
                    .cast::<usize>()
                    .write_volatile(group + fw::GROUP_FILES);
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
        // The file table: a row count, then the rows of eight files each.
        let files = core::ptr::read_volatile(&raw const files);
        let number = client.add(its::CLIENT_FILE).cast::<i32>().read_volatile();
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
            let part = [packet as usize, its::WORDS * 4];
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

/// One request with `question` at `place`; `read` takes the answer out of the packet, where it
/// arrives. `None` when it could not be sent. Never from a callback of the client: its task is the
/// one that brings the answer.
unsafe fn ask<T>(
    code: u32,
    place: usize,
    question: &[u8],
    read: impl FnOnce(*const u8) -> T,
) -> Option<T> {
    let client = unsafe { bt_adapter_get_instance() }.cast::<u8>();
    if client.is_null() {
        return None;
    }
    let mut packet = [0u32; its::WORDS];
    packet[0] = code;
    unsafe {
        let start = packet.as_mut_ptr().cast::<u8>();
        core::ptr::copy_nonoverlapping(question.as_ptr(), start.add(place), question.len());
        let (lock, slot) = (
            client.add(CLIENT_LOCK),
            client.add(its::CLIENT_PACKET).cast::<*mut u8>(),
        );
        call!(UV_MUTEX_LOCK, unsafe extern "C" fn(*mut u8) -> (), lock);
        slot.write_volatile(start);
        let sent = send_to_service(client, packet.as_ptr());
        if sent {
            call!(
                UV_SEM_WAIT,
                unsafe extern "C" fn(*mut u8) -> (),
                client.add(its::CLIENT_ANSWERED)
            );
        }
        slot.write_volatile(core::ptr::null_mut());
        call!(UV_MUTEX_UNLOCK, unsafe extern "C" fn(*mut u8) -> (), lock);
        // The client's reader fills in the answer behind the compiler's back, so `read` reads volatile.
        sent.then(|| read(start.cast_const()))
    }
}

/// The same with a one-byte answer.
unsafe fn request(code: u32, question: &[u8]) -> Option<u8> {
    let read = |answer: *const u8| unsafe { answer.add(its::ANSWER).read_volatile() };
    unsafe { ask(code, its::QUESTION, question, read) }
}

unsafe fn status(code: u32, question: &[u8]) -> i32 {
    unsafe { request(code, question) }.map_or(STATUS_FAILED, i32::from)
}

/// Requests about one device: its address, then up to two more bytes.
unsafe fn about(address: *const u8, first: u8, second: u8) -> [u8; 8] {
    let mut question = [0u8; 8];
    unsafe { core::ptr::copy_nonoverlapping(address, question.as_mut_ptr(), 6) };
    question[6] = first;
    question[7] = second;
    question
}

const STATE: u32 = 27;
const START_SEARCH: u32 = 30;
const STOP_SEARCH: u32 = 31;
const SET_VISIBILITY: u32 = 37;
const GET_VISIBILITY: u32 = 38;
const BONDED: u32 = 45;

pub unsafe fn bt_adapter_get_state(_adapter: *mut c_void) -> i32 {
    unsafe { request(STATE, &[]) }.map_or(0, i32::from)
}

pub unsafe fn bt_discovery_start(_adapter: *mut c_void, timeout: i32) -> i32 {
    unsafe { status(START_SEARCH, &timeout.to_le_bytes()) }
}

pub unsafe fn bt_discovery_stop(_adapter: *mut c_void) -> i32 {
    unsafe { status(STOP_SEARCH, &[]) }
}

/// The firmware always asks for "bondable"; anything else cannot be expressed.
pub unsafe fn bt_adapter_set_scan_mode(scan_mode: i32, bondable: i32) -> i32 {
    if bondable != 1 || !(0..=2).contains(&scan_mode) {
        return ERR_UNSUPPORTED;
    }
    unsafe { status(SET_VISIBILITY, &[scan_mode as u8, 1]) }
}

pub unsafe fn bt_adapter_get_scan_mode() -> i32 {
    unsafe { request(GET_VISIBILITY, &[]) }.map_or(ERR_UNSUPPORTED, i32::from)
}

pub unsafe fn bt_pair_request_reply(_adapter: *mut c_void, address: *const u8, accept: i32) -> i32 {
    unsafe { status(its::ANSWER_PAIRING, &about(address, accept as u8, 0)[..7]) }
}

pub unsafe fn bt_pair_display_reply(
    _adapter: *mut c_void,
    address: *const u8,
    transport: i32,
    accept: i32,
) -> i32 {
    unsafe {
        status(
            its::CONFIRM_PAIRING,
            &about(address, transport as u8, accept as u8),
        )
    }
}

/// The Classic devices that the band is paired with, the oldest first: when there are more than
/// five, the band itself forgets the first one (0x0c1d4094). Fills `out` with the newest ones and
/// answers how many; `None` if the service could not be asked. The firmware's own function for
/// this is 0x0c4c70fc.
pub unsafe fn bt_bonded_devices(out: &mut [[u8; 6]]) -> Option<usize> {
    const LIST: usize = its::BONDED_COUNT + 4;
    const MOST: usize = (its::WORDS * 4 - LIST) / 6;
    let read = |answer: *const u8| unsafe {
        let count = answer.add(its::BONDED_COUNT).cast::<u32>().read_volatile() as usize;
        if answer.add(its::ANSWER).read_volatile() != 0 || count > MOST {
            return 0;
        }
        let taken = count.min(out.len());
        let first = answer.add(LIST + (count - taken) * 6).cast::<[u8; 6]>();
        for (n, device) in out.iter_mut().take(taken).enumerate() {
            *device = first.add(n).read_volatile();
        }
        taken
    };
    unsafe { ask(BONDED, its::BONDED_LINK, &[CLASSIC_TRANSPORT as u8], read) }
}

/// The Classic address of the phone that the band belongs to; zeros without one. The firmware calls
/// it `bonded_bt_addr` (save_bond_info, 0x0c1d3980) and keeps it from one start to the next.
pub unsafe fn bt_bound_phone() -> [u8; 6] {
    unsafe { (fw::BOUND_PHONE as *const [u8; 6]).read_volatile() }
}

/// What kind of device that is. 0 if the band does not know, and that is so for headphones that it
/// has called since they were paired: only who calls the band tells it. Like 0x0c4c72fa.
pub unsafe fn bt_device_class(address: &[u8; 6]) -> u32 {
    let read = |answer: *const u8| unsafe { answer.add(its::ANSWER).cast::<u32>().read_volatile() };
    unsafe { ask(its::GET_CLASS, its::QUESTION, address, read) }.unwrap_or(0)
}

/// The name it had when it was paired. Answers the length. Like 0x0c51bb08.
pub unsafe fn bt_device_name(address: &[u8; 6], out: &mut [u8]) -> usize {
    const LONGEST: usize = 64;
    let read = |answer: *const u8| unsafe {
        let mut length = 0;
        for to in out.iter_mut().take(LONGEST) {
            *to = answer.add(its::NAME + length).read_volatile();
            if *to == 0 {
                break;
            }
            length += 1;
        }
        length
    };
    unsafe { ask(its::GET_NAME, its::NAME_ADDRESS, address, read) }.unwrap_or(0)
}

unsafe fn bond_state(address: *const u8, transport: u32) -> u32 {
    if address.is_null() || transport > 1 {
        return BOND_STATE_NONE;
    }
    unsafe { request(its::BOND_STATE, &about(address, transport as u8, 0)[..7]) }
        .map_or(BOND_STATE_NONE, u32::from)
}

pub unsafe fn bt_get_bond_state(address: *const u8) -> u32 {
    unsafe { bond_state(address, CLASSIC_TRANSPORT) }
}

pub unsafe fn bt_get_pairing_state(address: *const u8, transport: u32) -> u32 {
    unsafe { bond_state(address, transport) }
}

pub unsafe fn bt_create_bond(address: *const u8, transport: u32) -> i32 {
    unsafe { status(its::PAIR, &about(address, transport as u8, 0)[..7]) }
}

pub unsafe fn bt_remove_bond(address: *const u8, transport: u32) -> i32 {
    unsafe { status(its::UNPAIR, &about(address, transport as u8, 0)[..7]) }
}

/// Replaces the stock pair-request registration with a resident copy whose
/// pair-request slot is `replacement`. Once a phone is bound, the stock
/// callback refuses every other address, headphones included. Registration and
/// removal go through the firmware's own list functions.
///
/// The Band 11 accepts everybody by itself. It has 0 for the registration, and nothing is replaced.
pub unsafe fn bt_install_pair_request_filter(
    replacement: PairRequestCallback,
) -> Result<Option<PairRequestFilter>, PairRequestFilterError> {
    if fw::CORE_BT_REGISTRATION_HANDLE == 0 {
        return Ok(None);
    }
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
    if unsafe { core::ptr::read_volatile(stock.add(CALLBACK_PAIR_REQUEST)) } != original {
        return Err(PairRequestFilterError::PairSlotMismatch);
    }
    let mirror = unsafe { bt_alloc((CALLBACK_WORDS * 4) as u32) }.cast::<u32>();
    if mirror.is_null() {
        return Err(PairRequestFilterError::Allocation);
    }
    unsafe {
        core::ptr::write_bytes(mirror, 0, CALLBACK_WORDS);
        core::ptr::copy_nonoverlapping(stock, mirror, fw::STOCK_CALLBACK_WORDS);
        *mirror.add(CALLBACK_PAIR_REQUEST) = replacement as *const () as usize as u32;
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
