//! What the Canopus Supervisor sees: the module's descriptor and its entry points.

use band10_firmware::{TARGET_ID, is_this_firmware};
use band10_firmware::{nuttx_close, nuttx_open, nuttx_write};
use canopus_abi::*;
use canopus_runtime::{status_put_u32, status_writer_publish};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::target::{self, peer_store, player_ui, runtime};

const MAGIC: u32 = 0x4241_5531; // "BAU1"
static ACTIVE: AtomicBool = AtomicBool::new(false);
static LAST_ERROR: AtomicU32 = AtomicU32::new(0);
static LOAD_GENERATION: AtomicU32 = AtomicU32::new(0);

const fn pack<const N: usize>(value: &[u8]) -> [u8; N] {
    let mut out = [0; N];
    let mut i = 0;
    while i < value.len() && i < N {
        out[i] = value[i];
        i += 1;
    }
    out
}

const MODULE_ID: &[u8] = b"bandtune";
const BUILD_ID: &[u8] = concat!("bandtune-", env!("PLAYER_VERSION")).as_bytes();
const MODULE_VERSION: &[u8] = env!("PLAYER_VERSION").as_bytes();

/// Starts a new life of everything static. Callbacks that a former one left behind know its
/// number and do nothing. Never 0.
fn prepare() {
    let next = || {
        LOAD_GENERATION
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1)
    };
    let generation = match next() {
        0 => next(),
        generation => generation,
    };
    target::prepare(generation);
}

#[unsafe(no_mangle)]
pub extern "C" fn canopus_mod_prepare(_ctx: *const ContextV1) -> i32 {
    ACTIVE.store(false, Ordering::Release);
    LAST_ERROR.store(0, Ordering::Release);
    prepare();
    0
}

/// Only puts the app into the band's list. Bluetooth is left alone until the app is opened
/// for the first time; from then on the module stays until the band restarts.
#[unsafe(no_mangle)]
pub extern "C" fn canopus_mod_activate(ctx: *const ContextV1) -> i32 {
    peer_store::bind_context(ctx);
    if !runtime::initialized() {
        prepare();
    }
    // SAFETY: the Supervisor's own context.
    let result = unsafe { player_ui::publish(ctx) };
    if result == 0 {
        ACTIVE.store(true, Ordering::Release);
    } else {
        LAST_ERROR.store(result as u32, Ordering::Release);
    }
    result
}

#[unsafe(no_mangle)]
pub extern "C" fn canopus_mod_deactivate(_ctx: *const ContextV1) -> i32 {
    if target::resident() {
        return RESULT_REBOOT_REQUIRED as i32;
    }
    ACTIVE.store(false, Ordering::Release);
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn canopus_mod_stop(ctx: *const ContextV1) -> i32 {
    canopus_mod_deactivate(ctx)
}

#[allow(clippy::not_unsafe_ptr_arg_deref)]
#[unsafe(no_mangle)]
pub extern "C" fn canopus_mod_query(writer: *mut StatusWriterV1) -> i32 {
    // SAFETY: the Supervisor's own writer, or nothing.
    let Some(writer) = (unsafe { writer.as_mut() }) else {
        return -1;
    };
    let own = [
        MAGIC,
        ACTIVE.load(Ordering::Acquire) as u32,
        target::resident() as u32,
        LAST_ERROR.load(Ordering::Acquire),
    ];
    for value in own.into_iter().chain(target::query_status()) {
        if !unsafe { status_put_u32(writer, value) } {
            return -1;
        }
    }
    status_writer_publish(writer);
    0
}

#[unsafe(no_mangle)]
pub static canopus_module_descriptor: ModuleDescriptorV1 = ModuleDescriptorV1 {
    struct_size: core::mem::size_of::<ModuleDescriptorV1>() as u32,
    abi_major: ABI_MAJOR,
    abi_minor: ABI_MINOR,
    flags: 0,
    module_id: pack(MODULE_ID),
    module_version: pack(MODULE_VERSION),
    build_id: pack(BUILD_ID),
    target_id: pack(TARGET_ID.as_bytes()),
    prepare: Some(canopus_mod_prepare),
    activate: Some(canopus_mod_activate),
    deactivate: Some(canopus_mod_deactivate),
    stop: Some(canopus_mod_stop),
    query: Some(canopus_mod_query),
    publish_native_app: None,
    publish_native_app_stage: None,
};

#[repr(C)]
struct ModuleRegistrationV1 {
    magic: u32,
    descriptor: u32,
    module_id: [u8; 32],
}

const REGISTRATION_MAGIC: u32 = 0x3152_4d43; // "CMR1"
const CANOPUS_DEVICE_PATH: &[u8] = b"/dev/canopus\0";

/// Called by the module's constructor. Nothing happens on any firmware but the right one.
#[unsafe(no_mangle)]
pub extern "C" fn canopus_register_module_descriptor() -> i32 {
    if !is_this_firmware() {
        return -1;
    }
    let registration = ModuleRegistrationV1 {
        magic: REGISTRATION_MAGIC,
        descriptor: core::ptr::addr_of!(canopus_module_descriptor) as usize as u32,
        module_id: pack(MODULE_ID),
    };
    const BYTES: u32 = core::mem::size_of::<ModuleRegistrationV1>() as u32;
    let fd = unsafe { nuttx_open(CANOPUS_DEVICE_PATH.as_ptr(), 2) };
    if fd < 0 {
        return fd;
    }
    let written = unsafe { nuttx_write(fd, core::ptr::addr_of!(registration).cast(), BYTES) };
    let close = unsafe { nuttx_close(fd) };
    if written != BYTES as i32 {
        return if written < 0 { written } else { -1 };
    }
    close
}

#[unsafe(no_mangle)]
pub extern "C" fn canopus_module_descriptor_ptr() -> *const ModuleDescriptorV1 {
    &canopus_module_descriptor
}
