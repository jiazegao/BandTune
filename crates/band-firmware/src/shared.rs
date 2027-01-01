//! Bluetooth and tasks, as far as they are the same on every band.

use super::*;

pub type AdapterStateCallback = unsafe extern "C" fn(*mut core::ffi::c_void, i32);
pub type DiscoveryStateCallback = unsafe extern "C" fn(*mut core::ffi::c_void, i32);

pub type DiscoveryResultCallback =
    unsafe extern "C" fn(*mut core::ffi::c_void, *const DiscoveryResult);

/// The name in a search result, without the zero at its end.
///
/// # Safety
/// `result` must be what the firmware hands to a callback, or NULL.
pub unsafe fn discovery_name<'a>(result: *const DiscoveryResult) -> &'a [u8] {
    const LONGEST: usize = 64;
    let Some(result) = (unsafe { result.as_ref() }) else {
        return &[];
    };
    let name = &result.name[..LONGEST];
    let end = name.iter().position(|letter| *letter == 0);
    &name[..end.unwrap_or(LONGEST)]
}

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

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub struct StockBuffer {
    pub total: u16,
    pub offset: u16,
    pub route: u32,
    pub type_: u8,
    pub tag: u8,
}

/// A packet for L2CAP.
pub unsafe fn bt_buffer_new(length: u16, headroom: u16) -> *mut StockBuffer {
    call!(
        BT_BUFFER_NEW,
        unsafe extern "C" fn(u16, u16) -> *mut StockBuffer,
        length,
        headroom
    )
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
    // SAFETY: a word of the firmware's own data, there since it started.
    unsafe { core::ptr::read_volatile(fw::YAFFS_MUTEX as *const i16) > 0 }
}

/// Whether a pointer can be an object of the firmware: in SRAM or in the PSRAM that holds its
/// heap, and aligned.
pub fn in_ram(pointer: *mut c_void) -> bool {
    let address = pointer.addr();
    address.is_multiple_of(4)
        && ((0x2000_0000..0x2016_0000).contains(&address) || fw::PSRAM.contains(&address))
}

/// A word of the band's own memory, or `None` if there is no memory at this address.
pub(crate) fn memory_word(address: usize) -> Option<usize> {
    let memory = (0x2000_0000..0x2018_0000).contains(&address) || fw::PSRAM.contains(&address);
    // SAFETY: always readable, and a whole word of it.
    (memory && address & 3 == 0)
        .then(|| unsafe { core::ptr::read_volatile(address as *const u32) } as usize)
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
    let word = memory_word;
    let mut record = word(word(word(fw::RADIO_LINKS)?)? + 0x10)?;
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
/// task, whose record is at 0x20093a80, and changes it with
/// `nxsched_set_priority` (0x0c0e8550, "sched/sched_setpriority.c").
///
/// # Safety
/// Only from a task, not from an interrupt.
pub unsafe fn nuttx_set_own_priority(priority: u8) -> u8 {
    let before = unsafe { own_priority() };
    let wanted = i32::from(priority);
    call!(
        NXSCHED_SET_PARAM,
        unsafe extern "C" fn(i32, *const i32) -> i32,
        0,
        &wanted
    );
    before
}

/// The running task's priority.
pub(crate) unsafe fn own_priority() -> u8 {
    unsafe {
        let task = core::ptr::read_volatile(fw::THIS_TASK as *const *const u8);
        core::ptr::read_volatile(task.add(fw::TASK_PRIORITY))
    }
}

/// How many bytes are free in the band's store for pictures, all pieces together.
///
/// The drawing code has a heap of 6 MB for them. The function that hands out its memory
/// (0x0c2a1404, "lv_nuttx_image_cache.c") finds it through the word at 0x200a2508: that leads
/// to a pointer, that one to a record, and a word in the record to the heap. A heap has its
/// size in the word at 0x10 and what is in use in the word at 0x18, where `mm_malloc`
/// (0x0c121ba4) counts. If it is full, the band throws icons away and reads them again later.
///
/// Only from the UI task, which alone draws.
pub fn lvgl_free_picture_memory() -> u32 {
    let free = || {
        let record = memory_word(memory_word(fw::STORE)?)?;
        let heap = memory_word(record.checked_add(fw::STORE_HEAP)?)?;
        Some(memory_word(heap + 0x10)?.saturating_sub(memory_word(heap + 0x18)?))
    };
    free().map_or(0, |free| free as u32)
}
