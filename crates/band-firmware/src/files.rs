//! Files, folders and the clock.

use super::*;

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

#[repr(C, packed(4))]
#[derive(Copy, Clone, Debug)]
pub struct stock_timespec_t {
    pub tv_sec: i64,
    pub tv_nsec: i32,
}

pub unsafe fn clock_gettime(clock: u32, time: *const stock_timespec_t) -> i32 {
    call!(
        CLOCK_GETTIME,
        unsafe extern "C" fn(u32, *const stock_timespec_t) -> i32,
        clock,
        time
    )
}

/// What `statfs` tells about a file system; `blocks` and `available` count blocks of `block`
/// bytes. The layout is what two functions of the Band 10's firmware for the phone use, 0x0c3df232
/// ("totalstorage") and 0x0c3df296 ("availablestorage"), and its `df`, 0x0c3961bc.
#[repr(C)]
#[derive(Default)]
struct StorageInfo {
    _kind: [u32; 2],
    block: u32,
    _gap: u32,
    blocks: u64,
    free: u64,
    available: u64,
    _files: [u64; 3],
}

/// How many bytes are free on /data, or the number of an error, above 0.
pub unsafe fn free_storage() -> Result<u64, i32> {
    let mut info = StorageInfo::default();
    let result = call!(
        STATFS,
        unsafe extern "C" fn(*const u8, *mut StorageInfo) -> i32,
        c"/data".as_ptr().cast(),
        &mut info
    );
    if result != 0 {
        return Err(unsafe { get_errno() });
    }
    Ok(info.available.min(info.blocks) * u64::from(info.block))
}
