//! Where things are in firmware 3.1.33 of the Xiaomi Smart Band 10, build
//! `e1fe402:nx_bestbsp_ap`, SHA-256 of its image
//! `f8d5e314c6297e43d24078c5dc1f3b7205612d9a49f8d29d2ec45a2f959b9df7`.
//!
//! Every address was read from exactly this image and belongs to no other one. None of the
//! firmware itself is in this project.

/// The address to call a function at: the lowest bit tells the processor that it is Thumb code.
pub const fn code(entry: usize) -> usize {
    entry | 1
}

// ---- functions ----

/// Calls a function for every task.
pub const NXSCHED_FOREACH: usize = code(0x0C0E_877C);
pub const CLOCK_GETTIME: usize = code(0x0C0E_A200);
/// Where the calling task finds `errno`.
pub const ERRNO_LOCATION: usize = code(0x0C11_2E00);
pub const OPENDIR: usize = code(0x0C11_2E18);
pub const CLOSEDIR: usize = code(0x0C11_2E50);
pub const READDIR: usize = code(0x0C11_2E78);
pub const BT_FREE: usize = code(0x0C11_EEE8);
/// The heap that the Bluetooth stack uses.
pub const BT_ALLOC: usize = code(0x0C12_1DC8);
pub const UV_MUTEX_LOCK: usize = code(0x0C1C_13BC);
pub const UV_MUTEX_UNLOCK: usize = code(0x0C1C_13D8);
pub const UV_SEM_WAIT: usize = code(0x0C1C_2CB8);
/// The band's own answer to a pairing request.
pub const CORE_BT_PAIR_REQUEST_CALLBACK: usize = code(0x0C1C_F520);
pub const FILES_GETFILEP: usize = code(0x0C38_F664);
pub const FS_PUTFILEP: usize = code(0x0C39_2774);
pub const CLOSE: usize = code(0x0C39_4D10);
pub const IOCTL: usize = code(0x0C39_532E);
pub const LSEEK: usize = code(0x0C39_5374);
pub const MKDIR: usize = code(0x0C39_53C0);
pub const OPEN: usize = code(0x0C39_547C);
pub const READ: usize = code(0x0C39_55DC);
pub const RENAME: usize = code(0x0C39_561C);
pub const UNLINK: usize = code(0x0C39_5AA8);
pub const WRITE: usize = code(0x0C39_5AC6);
pub const FSYNC: usize = code(0x0C39_5B0E);
/// Frees the argument of such a call that never came.
pub const BT_QUEUE_FREE: usize = code(0x0C3B_0C38);
/// A packet for L2CAP.
pub const BT_BUFFER_NEW: usize = code(0x0C3B_2BE4);
/// Has the Bluetooth task call a function.
pub const BT_QUEUE_EXTERNAL: usize = code(0x0C3B_3DA0);
/// Receives what the radio chip tells about links.
pub const GAP_HOST_STOCK_RECEIVE: usize = code(0x0C3B_4AD4);
/// Opens a channel. Only on the Bluetooth task.
pub const BT_L2CAP_CONNECT: usize = code(0x0C3C_49C8);
pub const BT_L2CAP_DISCONNECT: usize = code(0x0C3C_4A18);
pub const BT_L2CAP_SUBMIT_CID: usize = code(0x0C3C_4A40);
pub const SDP_SET_RAW_ATTRIBUTE: usize = code(0x0C3C_AE52);
/// Publishes a service record.
pub const SDP_COMMIT: usize = code(0x0C3C_B078);
pub const SDP_UNREGISTER: usize = code(0x0C3C_B190);
/// Adds a table of callbacks to the Bluetooth client.
pub const BT_ADAPTER_REGISTER: usize = code(0x0C4C_8852);
/// Takes one out again.
pub const BT_ADAPTER_UNREGISTER: usize = code(0x0C4C_88A8);
pub const PSOCK_SENDMSG: usize = code(0x0C51_07EC);
/// Adds a file to `/dev`.
pub const REGISTER_DRIVER: usize = code(0x0C52_9320);

// ---- data ----

/// The registration of the band's own callbacks.
pub const CORE_BT_REGISTRATION_HANDLE: usize = 0x2009_CBD4;
/// The client that all programs share.
pub const BT_SHARED_ADAPTER: usize = 0x2009_CEEC;
/// The state of the lowest layer of the stack.
pub const GAP_HOST_OWNER: usize = 0x200B_7610;
/// The Bluetooth task, once it runs.
pub const BT_L2CAP_OWNER: usize = 0x200B_7864;
/// The table of the band's own callbacks.
pub const STOCK_BT_CALLBACK_DESCRIPTOR: usize = 0x2C78_2CEC;

// ---- records ----

/// What a driver offers.
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct file_operations {
    pub open: *mut core::ffi::c_void,
    pub close: *mut core::ffi::c_void,
    pub read: *mut core::ffi::c_void,
    pub write: *mut core::ffi::c_void,
    pub lseek: *mut core::ffi::c_void,
    pub ioctl: *mut core::ffi::c_void,
    pub _tail: [u8; 24],
}

#[repr(C, packed(4))]
#[derive(Copy, Clone, Debug)]
pub struct stock_timespec_t {
    pub tv_sec: i64,
    pub tv_nsec: i32,
}

// ---- is it this firmware? ----

/// Whether the band runs exactly this firmware. Nothing else here may be used before.
pub fn is_this_firmware() -> bool {
    const VERSION: (usize, &[u8]) = (0x0C64_D8F9, b"3.1.33");
    const BUILD: (usize, &[u8]) = (0x0C7C_CA47, b"e1fe402:nx_bestbsp_ap");
    let same = |(address, text): (usize, &[u8])| {
        // SAFETY: both places are in the flash of every band of this model.
        let byte = |at: usize| unsafe { ((address + at) as *const u8).read_volatile() };
        text.iter()
            .enumerate()
            .all(|(at, letter)| byte(at) == *letter)
            && matches!(byte(text.len()), 0 | b'\n' | b'\r')
    };
    same(VERSION) && same(BUILD)
}
