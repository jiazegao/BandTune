//! Fixed-size per-headset absolute-volume persistence.

use super::files::{VOLUME, VOLUME_NEW, read_all, read_back, replace, write_all};
use super::runtime::{target_load, target_matches};

const MAGIC: [u8; 4] = *b"BAV2";
const RECORDS: usize = 8;
const HEADER_SIZE: usize = 8;
const RECORD_SIZE: usize = 8;
const FILE_SIZE: usize = HEADER_SIZE + RECORDS * RECORD_SIZE + 4;

static mut SELECTED_ADDRESS: [u8; 6] = [0; 6];
static mut SELECTED_VOLUME: u8 = 0x7f;
static mut SELECTED_VALID: bool = false;
static mut PENDING_ADDRESS: [u8; 6] = [0; 6];
static mut PENDING_VOLUME: u8 = 0;
static mut PENDING_DIRTY: bool = false;

fn checksum(bytes: &[u8]) -> u32 {
    let mut value = 0x811c_9dc5u32;
    for byte in bytes {
        value ^= u32::from(*byte);
        value = value.wrapping_mul(0x0100_0193);
    }
    value
}

fn read_file(out: &mut [u8; FILE_SIZE]) -> bool {
    read_back(VOLUME, VOLUME_NEW, |fd| {
        let whole = read_all(fd, out) == FILE_SIZE as i32 && out[..4] == MAGIC && out[4] == 2;
        let (bytes, sum) = out.split_at(FILE_SIZE - 4);
        whole && checksum(bytes).to_le_bytes() == *sum
    })
}

/// The addresses of all headphones whose volume is known: those that were connected before.
pub fn known() -> [Option<[u8; 6]>; RECORDS] {
    let (mut file, mut out) = ([0; FILE_SIZE], [None; RECORDS]);
    if read_file(&mut file) {
        let records = file[HEADER_SIZE..].chunks_exact(RECORD_SIZE);
        for (to, record) in out.iter_mut().zip(records).take(file[5].into()) {
            *to = record[..6].try_into().ok();
        }
    }
    out
}

pub fn select(address: [u8; 6], fallback: u8) -> u8 {
    let volume = load(address).unwrap_or(fallback.min(0x7f));
    unsafe {
        SELECTED_ADDRESS = address;
        SELECTED_VOLUME = volume;
        SELECTED_VALID = true;
    }
    volume
}

pub fn selected(address: [u8; 6], fallback: u8) -> u8 {
    unsafe {
        if SELECTED_VALID && SELECTED_ADDRESS == address {
            SELECTED_VOLUME
        } else {
            fallback.min(0x7f)
        }
    }
}

pub fn load(address: [u8; 6]) -> Option<u8> {
    let mut file = [0u8; FILE_SIZE];
    if !read_file(&mut file) {
        return None;
    }
    let count = usize::from(file[5]).min(RECORDS);
    for index in 0..count {
        let offset = HEADER_SIZE + index * RECORD_SIZE;
        if file[offset..offset + 6] == address && file[offset + 6] <= 0x7f {
            return Some(file[offset + 6]);
        }
    }
    None
}

/// Records a callback-produced update without performing file I/O in the
/// Bluetooth owner. The page-owner refresh later calls [`flush_pending`].
pub fn mark_pending(address: [u8; 6], volume: u8) {
    // This module has one target connection. Callback and page-owner accesses are
    // serialized by the core lock before entering these functions.
    unsafe {
        SELECTED_ADDRESS = address;
        SELECTED_VOLUME = volume.min(0x7f);
        SELECTED_VALID = true;
        PENDING_ADDRESS = address;
        PENDING_VOLUME = volume.min(0x7f);
        PENDING_DIRTY = true;
    }
}

pub fn mark_target_pending(volume: u8) {
    if let Some(address) = target_load() {
        mark_pending(address, volume);
    }
}

/// The headphones' address and their volume.
pub type Volume = ([u8; 6], u8);

/// What [`write`] wrote last. For the page alone.
static mut WRITTEN: Option<Volume> = None;

/// The volume that is not in the file yet. With the core.
pub fn unsaved() -> Option<Volume> {
    let (volume, dirty) = unsafe { ((PENDING_ADDRESS, PENDING_VOLUME), PENDING_DIRTY) };
    (dirty && unsafe { WRITTEN } != Some(volume) && target_matches(volume.0)).then_some(volume)
}

/// Saves it. Without the core: another task can block the storage for a second, and
/// the music must not wait for the page. On the page's task.
pub fn write(volume: Volume) -> bool {
    if super::player_ui::forgets() {
        return true;
    }
    let done = store(volume.0, volume.1);
    if done {
        unsafe { WRITTEN = Some(volume) };
    }
    done
}

/// What these headphones told last is not written any more. With the core.
pub fn drop_unsaved(address: [u8; 6]) {
    unsafe {
        PENDING_DIRTY &= PENDING_ADDRESS != address;
    }
}

/// Takes them out of the file. Like [`write`] without the core, on the page's task.
pub fn remove(address: [u8; 6]) {
    if load(address).is_some() {
        unsafe { WRITTEN = None };
        write_records(None, address);
    }
}

fn store(address: [u8; 6], volume: u8) -> bool {
    write_records(Some(volume), address)
}

/// Writes the file anew: first these headphones, if they have a volume, then all the others.
fn write_records(volume: Option<u8>, address: [u8; 6]) -> bool {
    let mut old = [0u8; FILE_SIZE];
    let valid = read_file(&mut old);
    let old_count = if valid {
        usize::from(old[5]).min(RECORDS)
    } else {
        0
    };
    let mut file = [0u8; FILE_SIZE];
    file[..4].copy_from_slice(&MAGIC);
    file[4] = 2;
    let mut count = 0usize;
    if let Some(volume) = volume {
        file[HEADER_SIZE..HEADER_SIZE + 6].copy_from_slice(&address);
        file[HEADER_SIZE + 6] = volume.min(0x7f);
        count = 1;
    }
    for index in 0..old_count {
        if count == RECORDS {
            break;
        }
        let source = HEADER_SIZE + index * RECORD_SIZE;
        if old[source..source + 6] == address {
            continue;
        }
        let destination = HEADER_SIZE + count * RECORD_SIZE;
        file[destination..destination + RECORD_SIZE]
            .copy_from_slice(&old[source..source + RECORD_SIZE]);
        count += 1;
    }
    file[5] = count as u8;
    let sum = checksum(&file[..FILE_SIZE - 4]);
    file[FILE_SIZE - 4..].copy_from_slice(&sum.to_le_bytes());
    replace(VOLUME, VOLUME_NEW, |fd| write_all(fd, &file))
}
