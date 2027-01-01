//! Metadata for the reconnect button. All file I/O runs on the module/page owner.

use super::files::{self, HEADPHONES, HEADPHONES_NEW, read_all, read_back, replace, write_all};
use canopus_abi::ContextV1;
use canopus_bluetooth_audio_core::{Peer, peer};
use core::{
    ffi::c_void,
    sync::atomic::{AtomicPtr, Ordering},
};

static mut SAVED: Option<[u8; peer::RECORD_SIZE]> = None;
static CONTEXT: AtomicPtr<ContextV1> = AtomicPtr::new(core::ptr::null_mut());

pub fn bind_context(ctx: *const ContextV1) {
    CONTEXT.store(ctx.cast_mut(), Ordering::Release);
}

/// Pairing may finish after the user leaves the page. Queue persistence on
/// the UI owner so it does not depend on the headphones page staying open.
pub fn schedule_flush() {
    let ctx = CONTEXT.load(Ordering::Acquire);
    let _ = canopus_runtime::ui::post(ctx.cast(), flush_task, core::ptr::null_mut());
}

unsafe extern "C" fn flush_task(_ctx: *const ContextV1, _argument: *mut c_void) {
    let Some(remembered) = super::runtime::try_with_core(|core| core.controller.model.remembered)
    else {
        schedule_flush();
        return;
    };
    if !flush(remembered) {
        super::runtime::runtime()
            .last_error
            .store(super::runtime::ERRNO_EIO, Ordering::Release);
    }
}

pub fn load() -> Option<Peer> {
    unsafe { SAVED = None };
    let (mut bytes, mut found) = ([0; peer::RECORD_SIZE], None);
    read_back(HEADPHONES, HEADPHONES_NEW, |fd| {
        found = (read_all(fd, &mut bytes) == bytes.len() as i32)
            .then(|| peer::decode(&bytes))
            .flatten();
        found.is_some()
    });
    if found.is_some() {
        unsafe { SAVED = Some(bytes) };
    }
    found
}

/// Nobody is remembered any more, also after the next restart.
pub fn clear() {
    unsafe { SAVED = None };
    files::delete(HEADPHONES);
    files::delete(HEADPHONES_NEW);
}

pub fn flush(remembered: Option<Peer>) -> bool {
    let Some(remembered) = remembered else {
        return true;
    };
    let bytes = peer::encode(&remembered);
    if unsafe { SAVED == Some(bytes) } || super::player_ui::forgets() {
        return true;
    }
    let done = replace(HEADPHONES, HEADPHONES_NEW, |fd| write_all(fd, &bytes));
    if done {
        unsafe { SAVED = Some(bytes) };
    }
    done
}
