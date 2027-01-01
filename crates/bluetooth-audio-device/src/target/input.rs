//! The one buffer between the song's file and the decoder.

use core::mem::size_of;
use core::sync::atomic::{AtomicPtr, Ordering};

use band10_firmware::{bt_alloc, bt_free};
use canopus_bluetooth_audio_core::audio_input::AudioInput;

use super::runtime::ERR_MEDIA_ALLOC;

pub type Buffer = AudioInput<{ 16 * 1024 }>;

static BUFFER: AtomicPtr<Buffer> = AtomicPtr::new(core::ptr::null_mut());

/// Once, before anything else here. It stays until the band restarts.
pub fn make() -> Result<(), i32> {
    if !BUFFER.load(Ordering::Acquire).is_null() {
        return Ok(()); // An earlier activation got this far.
    }
    let made = unsafe { bt_alloc(size_of::<Buffer>() as u32) }.cast::<Buffer>();
    if made.is_null() {
        return Err(ERR_MEDIA_ALLOC);
    }
    // SAFETY: fresh memory that nobody else knows, and large enough.
    unsafe { Buffer::initialize_at(made) };
    let first = core::ptr::null_mut();
    if BUFFER
        .compare_exchange(first, made, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        unsafe { bt_free(made.cast()) };
    }
    Ok(())
}

pub fn buffer() -> &'static Buffer {
    // SAFETY: `activate` makes it before any callback or page can get here.
    unsafe { &*BUFFER.load(Ordering::Acquire) }
}
