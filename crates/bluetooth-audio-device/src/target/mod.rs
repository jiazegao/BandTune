//! Everything that runs on the band.
//!
//! Two tasks do the work. The **Bluetooth owner** is the firmware's own Bluetooth task: it gets
//! all callbacks, decodes the song, encodes it for the headphones and sends it. The **UI task**
//! builds the pages, carries out taps, reads and writes the small files and takes in songs from
//! the phone. They share one [`Core`], guarded by a lock: callbacks only try to get it and come
//! again later, the pages wait for a moment.
//!
//! Loading the module changes nothing but the list of apps. [`activate`] runs when the app is
//! opened for the first time; from then on the module stays until the band restarts.

use core::sync::atomic::Ordering;

use band10_firmware::*;

use canopus_bluetooth_audio_core::{ConnectionState, StreamState};

use runtime::*;

pub mod assets;
pub mod audio_stream;
pub mod bluetooth;
pub mod compatibility;
pub mod files;
pub mod gfx;
pub mod input;
pub mod pages;
pub mod peer_store;
pub mod playback;
pub mod player_ui;
pub mod rate;
pub mod runtime;
pub mod sbc_encoder;
pub mod songs;
pub mod transport;
pub mod upload;
pub mod volume_store;

/// Resets the fixed static blocks and core state machines. Called from the
/// module constructor exactly once per load.
pub fn prepare(generation: u32) {
    runtime::prepare(generation);
}

/// Connects to the band's Bluetooth. Answers 0, or an error if that is not possible; then the
/// next opening of the app tries again.
pub fn activate() -> i32 {
    if !runtime::initialized() {
        return -1;
    }
    if !is_this_firmware() {
        runtime().last_error.store(ERR_STATE, Ordering::Release);
        return ERR_STATE;
    }
    let remembered = peer_store::load();
    with_core(|core| core.controller.model.remembered = remembered);
    if let Err(error) = bluetooth::register() {
        runtime().last_error.store(error, Ordering::Release);
        return error;
    }
    // Adapter callbacks outlive activation, so unload is unsafe from this point
    // even while Bluetooth is OFF and transport initialization remains deferred.
    runtime().resident.store(true, Ordering::Release);
    // SAFETY: from here on the module stays until the band restarts, and this is a task.
    // Without a touch chip that it knows nothing changes.
    unsafe {
        touch_guard();
    }
    if bluetooth::adapter_is_on() {
        if let Err(error) = transport::schedule_initialize_if_ready() {
            // Transport setup is retried by the adapter/connection callbacks;
            // it must not prevent the local audio endpoint from being
            // registered for this activation.
            runtime().last_error.store(error, Ordering::Release);
        }
        // The ON callback and every connection operation retry hook install. A
        // freshly powered stack may report ON before it has populated the slot,
        // so this first attempt is diagnostic rather than an activation gate.
        if let Err(error) = compatibility::install() {
            runtime().last_error.store(error, Ordering::Release);
        }
    }
    if let Err(error) = input::make() {
        runtime().last_error.store(error, Ordering::Release);
        return error;
    }
    // Build the large decoder workspace during one-time activation rather than
    // after AVDTP START has already been accepted. It remains resident and is
    // reset cheaply for each subsequent stream.
    if let Err(error) = with_core(|_| audio_stream::preallocate_pipeline()) {
        runtime().last_error.store(error, Ordering::Release);
        return error;
    }
    if !with_core(playback::make_room) {
        runtime()
            .last_error
            .store(ERR_MEDIA_ALLOC, Ordering::Release);
        return ERR_MEDIA_ALLOC;
    }
    0
}

pub fn resident() -> bool {
    runtime().resident.load(Ordering::Acquire)
}

/// A few numbers for whoever asks the Supervisor about this module.
pub fn query_status() -> [u32; 8] {
    let r = runtime();
    [
        r.transport_state.load(Ordering::Acquire),
        r.media_state.load(Ordering::Acquire),
        r.adapter_state.load(Ordering::Acquire) as u32,
        r.bond_state.load(Ordering::Acquire) as u32,
        r.signaling_cid.load(Ordering::Acquire),
        r.media_cid.load(Ordering::Acquire),
        r.media_mtu.load(Ordering::Acquire),
        r.callback_dropped.load(Ordering::Relaxed),
    ]
}

/// What the callbacks could only note in passing becomes a part of the model. With the core.
fn sync_target_model(core: &mut Core) {
    let r = runtime();
    let mut changed = false;
    let error = r.last_error.load(Ordering::Acquire);
    if core.controller.model.last_error != error {
        core.controller.model.last_error = error;
        changed = true;
    }
    let transport_state = r.transport_state.load(Ordering::Acquire);
    let media_state = r.media_state.load(Ordering::Acquire);
    if transport_state == TRANSPORT_FAILED
        && core.controller.model.connection != ConnectionState::Failed
    {
        core.controller.model.connection = ConnectionState::Failed;
        // Reconnect only works once the old channels are gone.
        let _ = transport::disconnect();
        changed = true;
    }
    if media_state == MEDIA_FAILED && core.controller.model.stream != StreamState::Failed {
        core.controller.model.stream = StreamState::Failed;
        changed = true;
    }
    if changed {
        core.controller.model.touch();
    }
}
