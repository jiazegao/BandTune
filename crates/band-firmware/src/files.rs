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

/// How many bytes are free on /data, or the number of an error, above 0.
///
/// Without `statfs` the firmware still tells it in the file that its command `df` shows: a line
/// for each file system with the size of a block, how many there are, how many are used, how many
/// are free, and where it is.
pub unsafe fn free_storage() -> Result<u64, i32> {
    if fw::STATFS != 0 {
        return unsafe { statfs() };
    }
    let mut text = [0u8; 1024];
    let mut length = 0;
    unsafe {
        let file = nuttx_open(c"/proc/fs/blocks".as_ptr().cast(), O_RDONLY);
        if file < 0 {
            return Err(get_errno());
        }
        while let Some(room) = text.get_mut(length..).filter(|room| !room.is_empty()) {
            let read = nuttx_read(file, room.as_mut_ptr().cast(), room.len() as u32);
            if read <= 0 {
                break;
            }
            length += read as usize;
        }
        nuttx_close(file);
    }
    free_in(text.get(..length).unwrap_or(&[]), b"/data").ok_or(ERR_UNSUPPORTED.abs())
}

/// Finds a file system in that text and answers its free bytes.
fn free_in(text: &[u8], place: &[u8]) -> Option<u64> {
    let number = |word: &[u8]| {
        word.iter().try_fold(0u64, |sum, digit| {
            let digit = digit.wrapping_sub(b'0');
            (digit < 10).then(|| sum.checked_mul(10)?.checked_add(digit.into()))?
        })
    };
    text.split(|byte| *byte == b'\n').find_map(|line| {
        let mut words = line
            .split(|byte| *byte == b' ')
            .filter(|word| !word.is_empty());
        let mut next = || words.next();
        let (size, blocks, _, free, at) = (next()?, next()?, next()?, next()?, next()?);
        if at != place {
            return None;
        }
        number(free)?
            .min(number(blocks)?)
            .checked_mul(number(size)?)
    })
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

unsafe fn statfs() -> Result<u64, i32> {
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

#[cfg(test)]
mod tests {
    use super::free_in;

    /// As `df` of firmware 3.1.33 writes it.
    const TEXT: &[u8] = b"  Block    Number\n  Size     Blocks       Used   Available Mounted on\n     0          0          0           0 /bin\n  2048      65536      41214       24322 /system\n  2048     196608      27648      168960 /data\n   512       1000        900         100 /data/sub\n";

    #[test]
    fn finds_the_free_bytes_of_a_file_system() {
        assert_eq!(free_in(TEXT, b"/data"), Some(168_960 * 2048));
        assert_eq!(free_in(TEXT, b"/system"), Some(24_322 * 2048));
        assert_eq!(free_in(TEXT, b"/bin"), Some(0));
        assert_eq!(free_in(TEXT, b"/dat"), None);
        assert_eq!(free_in(b"", b"/data"), None);
        // Only a part of the file was read.
        assert_eq!(free_in(&TEXT[..TEXT.len() - 60], b"/data"), None);
        // Never more than there are.
        assert_eq!(free_in(b"1024 10 0 4000000000 /data", b"/data"), Some(10 * 1024));
        assert_eq!(free_in(b"1024 x 0 5 /data", b"/data"), None);
        assert_eq!(free_in(b"99999999999999999999 1 0 1 /data", b"/data"), None);
    }
}
