//! Where everything is kept, and small files that survive a power cut.
//!
//! What belongs to the listener lies in one folder of its own: songs, playlists, settings, the
//! headphones and their volume. Neither an update nor "Clear Env" in the Canopus app touches it.
//! Only the button at the end of the info page empties it.

use core::ffi::CStr;

use band10_firmware::*;

pub const FOLDER: &CStr = c"/data/band_player";
pub const SETTINGS: &CStr = c"/data/band_player/settings.bin";
pub const SETTINGS_NEW: &CStr = c"/data/band_player/settings.tmp";
pub const LISTS: &CStr = c"/data/band_player/lists.bin";
pub const LISTS_NEW: &CStr = c"/data/band_player/lists.tmp";
pub const HEADPHONES: &CStr = c"/data/band_player/headphones.bin";
pub const HEADPHONES_NEW: &CStr = c"/data/band_player/headphones.tmp";
pub const VOLUME: &CStr = c"/data/band_player/volume.bin";
pub const VOLUME_NEW: &CStr = c"/data/band_player/volume.tmp";
/// Where the playlists were before version 1.0.
pub const OLD_LISTS: &CStr = c"/data/band_player_lists.bin";

/// Without it nothing can be written. It is there already after the first time.
pub fn make_folder() {
    unsafe { nuttx_mkdir(FOLDER.as_ptr().cast(), 0o777) };
}

/// Writes a file so that a power cut leaves the old one or the new one, for
/// [`read_back`] to find.
pub fn replace(path: &CStr, new: &CStr, write: impl FnOnce(i32) -> bool) -> bool {
    let (path, new) = (path.as_ptr().cast(), new.as_ptr().cast());
    unsafe {
        nuttx_unlink(new);
        let fd = nuttx_create(new, 2 | 4, 0o600);
        if fd < 0 {
            return false;
        }
        let written = write(fd);
        let done = nuttx_close(fd) == 0 && written && nuttx_rename(new, path) == 0;
        if !done {
            nuttx_unlink(new);
        }
        done
    }
}

/// Reads what [`replace`] wrote; `take` answers whether the file is whole. The
/// firmware's rename removes the old file before the new one gets its name
/// (0x0c39578a). After a power cut in between, only the new one is there.
pub fn read_back(path: &CStr, new: &CStr, mut take: impl FnMut(i32) -> bool) -> bool {
    let mut look = |path: &CStr| {
        let fd = unsafe { nuttx_open(path.as_ptr().cast(), O_RDONLY) };
        if fd < 0 {
            return false;
        }
        let whole = take(fd);
        unsafe { nuttx_close(fd) };
        whole
    };
    if look(path) {
        return true;
    }
    let found = look(new);
    if found {
        unsafe { nuttx_rename(new.as_ptr().cast(), path.as_ptr().cast()) };
    }
    found
}

pub fn read_all(fd: i32, bytes: &mut [u8]) -> i32 {
    unsafe { nuttx_read(fd, bytes.as_mut_ptr().cast(), bytes.len() as u32) }
}

pub fn write_all(fd: i32, bytes: &[u8]) -> bool {
    unsafe { nuttx_write(fd, bytes.as_ptr().cast(), bytes.len() as u32) == bytes.len() as i32 }
}

/// Deletes one file of this folder. `Ok(false)`: there is none left. Only files: the folders
/// that this is used for have no others in them.
pub fn delete_one(folder: &CStr) -> Result<bool, i32> {
    let open = unsafe { nuttx_opendir(folder.as_ptr().cast()) };
    if open.is_null() {
        return Ok(false); // There is no such folder.
    }
    let mut path = [0; 96];
    let result = loop {
        let entry = unsafe { nuttx_readdir(open) };
        if entry.is_null() {
            break Ok(false);
        }
        // SAFETY: the firmware ends the name in a zero. It lies behind one byte for the kind.
        let name = unsafe { CStr::from_ptr(entry.add(1).cast()) }.to_bytes();
        if name == b"." || name == b".." {
            continue;
        }
        let whole = folder.to_bytes().iter().chain(b"/").chain(name);
        let mut length = 0;
        for (to, from) in path.iter_mut().zip(whole) {
            *to = *from;
            length += 1;
        }
        // The zero at the end has to stay.
        break if length < path.len() {
            Ok(true)
        } else {
            Err(-36)
        };
    };
    // Closed first: a folder that changes while it is being read is asking for trouble.
    unsafe { nuttx_closedir(open) };
    if result == Ok(true) && unsafe { nuttx_unlink(path.as_ptr()) } != 0 {
        return Err(-5);
    }
    result
}

/// Without an answer: there may be no such file.
pub fn delete(path: &CStr) {
    unsafe { nuttx_unlink(path.as_ptr().cast()) };
}
