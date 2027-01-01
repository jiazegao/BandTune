//! AVDTP transport: L2CAP signaling and media channels, SDP registration,
//! Bluetooth timer pacing, and the SBC test tone. This is the exact port of the
//! legacy `avdtp_transport.c` production path, driving the portable core
//! `avdtp::Source` and `media::TonePacketizer`.
//!
//! Lock discipline: every function that touches the core state machines takes a
//! `&mut Core` (or is invoked while the caller already holds the core lock).
//! Firmware callbacks and timer-dispatched actions enter the core through
//! [`try_with_core`]. No transport function ever re-locks.

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use band10_firmware::*;

use canopus_bluetooth_audio_core::{
    Address, StreamState,
    avdtp::{self, State as SourceState},
    avrcp::{self, Event as AvrcpEvent},
    media,
};

use super::runtime::*;
use super::{audio_stream, bluetooth, input, volume_store};

const DISCONNECT_TIMER_EVENT: u8 = 11;
const CALLBACK_RETRY_TAG: &[u8] = b"A2DPR\0";
const CALLBACK_RETRY_DELAY_MS: u32 = 5;
const SIGNALING_CONNECT_RETRY_EVENT: u8 = 13;
const WAITING_EVENT: u8 = 16;
const VOLUME_EVENT: u8 = 17;
const PAUSE_EVENT: u8 = 18;
const SIGNALING_CONNECT_RETRY_TAG: &[u8] = b"A2DPQ\0";
const SIGNALING_CONNECT_RETRY_DELAY_MS: u32 = 800;
/// Bounded owner-timer retries for the AVDTP signaling connect. Some sinks
/// (observed on Xiaomi Buds 6) drop their ACL link right after bonding and
/// re-establish it within seconds, so the stock queue can refuse the first
/// connect requests although pairing just completed.
const SIGNALING_CONNECT_MAX_ATTEMPTS: u32 = 8;
/// Keep at most four media SDUs inside the stock L2CAP queue. Queue acceptance
/// transfers buffer ownership but is not proof that the controller consumed it;
/// event 8 releases one flow credit. Two credits left no headroom for radio
/// jitter on links without the BES mHDT high-throughput mode (Xiaomi Buds 6
/// negotiate an 895-byte MTU), so every air hiccup surfaced as audible
/// stutter; four absorb roughly 100 ms of delivery jitter.
const MAX_MEDIA_TX_OUTSTANDING: u32 = 4;

// ---------------------------------------------------------------------------
// SDP registration
// ---------------------------------------------------------------------------

/// Queues SDP registration once the Bluetooth owner exists. A null owner is a
/// transient power-state condition: the adapter ON callback or the next user
/// operation retries without making module activation fail.
pub fn schedule_initialize_if_ready() -> Result<bool, i32> {
    let r = runtime();
    if !flag(FLAG_ADAPTER_ON) {
        return Ok(false);
    }
    match r.transport_state.load(Ordering::Acquire) {
        TRANSPORT_INITIALIZING | TRANSPORT_READY => return Ok(false),
        TRANSPORT_DORMANT => {}
        _ => return Err(ERR_TRANSPORT_STATE),
    }
    let owner = unsafe { bt_l2cap_owner() };
    if owner.is_null() {
        return Ok(false);
    }
    let token = unsafe { bt_alloc(4) } as *mut u32;
    if token.is_null() {
        return Err(ERR_ALLOC);
    }
    unsafe { token.write(r.generation) };
    match r.transport_state.compare_exchange(
        TRANSPORT_DORMANT,
        TRANSPORT_INITIALIZING,
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        Ok(_) => {}
        Err(TRANSPORT_INITIALIZING | TRANSPORT_READY) => {
            unsafe { bt_free(token.cast()) };
            return Ok(false);
        }
        Err(_) => {
            unsafe { bt_free(token.cast()) };
            return Err(ERR_TRANSPORT_STATE);
        }
    }
    unsafe {
        // The return is the firmware lock-release result, not queue acceptance.
        // With a live owner, stock callers treat external insertion as infallible.
        let _ = bt_queue_external(owner, sdp_work, bt_queue_free_addr(), token.cast(), 1);
    }
    Ok(true)
}

extern "C" fn sdp_work(_unused: i32, event: i32, argument: *mut core::ffi::c_void) -> i32 {
    let r = runtime();
    if argument.is_null() {
        r.last_error.store(ERR_SDP, Ordering::Release);
        r.transport_state.store(TRANSPORT_FAILED, Ordering::Release);
        return 0;
    }
    let token = argument as *const u32;
    let generation = unsafe { token.read() };
    if generation != r.generation {
        unsafe { bt_free(argument) };
        return 0;
    }
    if event != 1 || r.transport_state.load(Ordering::Acquire) != TRANSPORT_INITIALIZING {
        r.last_error.store(ERR_SDP, Ordering::Release);
        r.transport_state.store(TRANSPORT_FAILED, Ordering::Release);
        unsafe { bt_free(argument) };
        return 0;
    }
    if !flag(FLAG_ADAPTER_ON) {
        let _ = r.transport_state.compare_exchange(
            TRANSPORT_INITIALIZING,
            TRANSPORT_DORMANT,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        unsafe { bt_free(argument) };
        return 0;
    }
    let builder = unsafe {
        sdp_builder_create(
            0,
            SdpSourceRecord::SERVICE_UUID,
            SdpSourceRecord::PROFILE_VERSION,
            0,
            SdpSourceRecord::SERVICE_NAME.as_ptr(),
        )
    };
    if builder.is_null() {
        r.last_error.store(ERR_SDP, Ordering::Release);
        r.transport_state.store(TRANSPORT_FAILED, Ordering::Release);
        unsafe { bt_free(argument) };
        return 0;
    }
    for (id, value) in SdpSourceRecord::ATTRIBUTES {
        unsafe {
            sdp_set_raw_attribute(
                builder,
                id,
                0,
                value.len() as u16,
                value.as_ptr() as *const core::ffi::c_void,
            );
        }
    }
    let handle = unsafe { sdp_commit(builder) };
    if handle == 0 {
        r.last_error.store(ERR_SDP, Ordering::Release);
        r.transport_state.store(TRANSPORT_FAILED, Ordering::Release);
        unsafe { bt_free(argument) };
        return 0;
    }
    let avrcp_builder = unsafe {
        sdp_builder_create(
            0,
            SdpAvrcpControllerRecord::SERVICE_UUID,
            SdpAvrcpControllerRecord::PROFILE_VERSION,
            0,
            SdpAvrcpControllerRecord::SERVICE_NAME.as_ptr(),
        )
    };
    if avrcp_builder.is_null() {
        unsafe { sdp_unregister(handle) };
        r.last_error.store(ERR_SDP, Ordering::Release);
        r.transport_state.store(TRANSPORT_FAILED, Ordering::Release);
        unsafe { bt_free(argument) };
        return 0;
    }
    for (id, value) in SdpAvrcpControllerRecord::ATTRIBUTES {
        unsafe {
            sdp_set_raw_attribute(
                avrcp_builder,
                id,
                0,
                value.len() as u16,
                value.as_ptr().cast(),
            );
        }
    }
    let avrcp_handle = unsafe { sdp_commit(avrcp_builder) };
    if avrcp_handle == 0 {
        unsafe { sdp_unregister(handle) };
        r.last_error.store(ERR_SDP, Ordering::Release);
        r.transport_state.store(TRANSPORT_FAILED, Ordering::Release);
    } else {
        r.sdp_handle.store(handle, Ordering::Release);
        r.avrcp_sdp_handle.store(avrcp_handle, Ordering::Release);
        r.sdp_registered.store(1, Ordering::Release);
        r.transport_state.store(TRANSPORT_READY, Ordering::Release);
    }
    unsafe { bt_free(argument) };
    0
}

// ---------------------------------------------------------------------------
// Signaling channel
// ---------------------------------------------------------------------------

fn fill_connect_request(address: &[u8; 6]) -> Result<*mut u8, i32> {
    let request = unsafe { bt_alloc(CONNECT_REQUEST_SIZE as u32) } as *mut u8;
    if request.is_null() {
        return Err(ERR_ALLOC);
    }
    unsafe {
        core::ptr::write_bytes(request, 0, CONNECT_REQUEST_SIZE);
        configure_avdtp_connect_request(request);
        // flags at CONNECT_FLAGS_OFFSET stay 0.
        core::ptr::write_unaligned(
            request.add(CONNECT_CALLBACK_OFFSET) as *mut u32,
            l2cap_callback as *const () as usize as u32,
        );
        core::ptr::copy_nonoverlapping(address.as_ptr(), request.add(CONNECT_ADDRESS_OFFSET), 6);
    }
    Ok(request)
}

/// Allocates and enqueues one signaling connect request for a transport that
/// already sits in CONNECTING. A zero return from the stock ABI means the
/// queue insertion failed and no callback can ever arrive.
fn queue_signaling_connect(address: &[u8; 6]) -> Result<(), i32> {
    let request = fill_connect_request(address)?;
    let queued = unsafe { bt_l2cap_connect(request as *mut core::ffi::c_void) };
    if queued != 0 {
        runtime()
            .signaling_connect_attempts
            .store(0, Ordering::Release);
        return Ok(());
    }
    unsafe { bt_free(request as *mut core::ffi::c_void) };
    Err(ERR_STATE)
}

fn arm_signaling_connect_retry() -> bool {
    let r = runtime();
    let attempt = r.signaling_connect_attempts.fetch_add(1, Ordering::AcqRel) + 1;
    if attempt > SIGNALING_CONNECT_MAX_ATTEMPTS {
        r.signaling_connect_attempts.store(0, Ordering::Release);
        return false;
    }
    let owner = unsafe { bt_l2cap_owner() };
    if owner.is_null() {
        r.signaling_connect_attempts.store(0, Ordering::Release);
        return false;
    }
    let token = unsafe { bt_alloc(4) } as *mut u32;
    if token.is_null() {
        r.signaling_connect_attempts.store(0, Ordering::Release);
        return false;
    }
    unsafe { token.write(r.generation) };
    if unsafe {
        bt_timer_add(
            owner,
            SIGNALING_CONNECT_RETRY_DELAY_MS,
            SIGNALING_CONNECT_RETRY_EVENT,
            signaling_connect_retry_work as *const () as *mut core::ffi::c_void,
            token.cast(),
            SIGNALING_CONNECT_RETRY_TAG.as_ptr(),
            1,
        )
    } == 0
    {
        unsafe { bt_free(token.cast()) };
        r.signaling_connect_attempts.store(0, Ordering::Release);
        return false;
    }
    true
}

extern "C" fn signaling_connect_retry_work(
    _owner_valid: i32,
    _event: i32,
    argument: *mut core::ffi::c_void,
) -> i32 {
    let r = runtime();
    if argument.is_null() {
        return 0;
    }
    let generation = unsafe { argument.cast::<u32>().read() };
    unsafe { bt_free(argument) };
    if generation != r.generation {
        return 0;
    }
    if r.transport_state.load(Ordering::Acquire) != TRANSPORT_CONNECTING {
        return 0;
    }
    let Some(address) = target_load() else {
        return 0;
    };
    if queue_signaling_connect(&address).is_ok() {
        return 0;
    }
    // Refused again: keep waiting inside CONNECTING while the budget lasts.
    if arm_signaling_connect_retry() {
        return 0;
    }
    r.last_error.store(ERR_STATE, Ordering::Release);
    let _ = r.transport_state.compare_exchange(
        TRANSPORT_CONNECTING,
        TRANSPORT_FAILED,
        Ordering::AcqRel,
        Ordering::Acquire,
    );
    0
}

fn submit_connect(address: &[u8; 6], expected: u32) -> Result<(), i32> {
    let r = runtime();
    if r.sdp_registered.load(Ordering::Acquire) == 0 {
        return Err(ERR_STATE);
    }
    let request = fill_connect_request(address)?;
    if r.transport_state
        .compare_exchange(
            expected,
            TRANSPORT_CONNECTING,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_err()
    {
        unsafe { bt_free(request as *mut core::ffi::c_void) };
        return Err(ERR_STATE);
    }
    r.signaling_cid.store(0, Ordering::Release);
    r.signaling_mtu.store(0, Ordering::Release);
    r.signaling_connect_attempts.store(0, Ordering::Release);
    r.last_error.store(0, Ordering::Release);
    let queued = unsafe { bt_l2cap_connect(request as *mut core::ffi::c_void) };
    if queued != 0 {
        return Ok(());
    }
    unsafe { bt_free(request as *mut core::ffi::c_void) };
    // The peer may still be re-establishing its ACL link right after bonding
    // (observed on Xiaomi Buds 6): retry from the owner timer before failing.
    if arm_signaling_connect_retry() {
        return Ok(());
    }
    r.last_error.store(ERR_STATE, Ordering::Release);
    let _ = r.transport_state.compare_exchange(
        TRANSPORT_CONNECTING,
        expected,
        Ordering::AcqRel,
        Ordering::Acquire,
    );
    Err(ERR_STATE)
}

/// Continues the AVDTP connection for `address` from READY (bonded) or from
/// WAIT_BOND (bond just completed).
pub fn connect(address: Address) -> Result<(), i32> {
    let r = runtime();
    if r.media_state.load(Ordering::Acquire) != MEDIA_IDLE {
        return Err(ERR_MEDIA_STATE);
    }
    let state = r.transport_state.load(Ordering::Acquire);
    match state {
        TRANSPORT_READY => submit_connect(&address.0, TRANSPORT_READY),
        TRANSPORT_WAIT_BOND if target_matches(address.0) => {
            submit_connect(&address.0, TRANSPORT_WAIT_BOND)
        }
        _ => Err(ERR_STATE),
    }
}

/// Holds the L2CAP connect until the bond completes. The address keeps the
/// signature symmetric with [`connect`]; the bond callbacks validate it.
pub fn arm_bond_wait(_address: Address) -> Result<(), i32> {
    let r = runtime();
    if r.sdp_registered.load(Ordering::Acquire) == 0
        || r.transport_state
            .compare_exchange(
                TRANSPORT_READY,
                TRANSPORT_WAIT_BOND,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
    {
        return Err(ERR_STATE);
    }
    r.signaling_cid.store(0, Ordering::Release);
    r.signaling_mtu.store(0, Ordering::Release);
    r.last_error.store(0, Ordering::Release);
    Ok(())
}

/// Returns from WAIT_BOND to READY, recording `error` when nonzero.
pub fn bond_failed(address: [u8; 6], error: i32) {
    let r = runtime();
    if r.transport_state.load(Ordering::Acquire) != TRANSPORT_WAIT_BOND || !target_matches(address)
    {
        return;
    }
    if r.transport_state
        .compare_exchange(
            TRANSPORT_WAIT_BOND,
            TRANSPORT_READY,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_ok()
        && error != 0
    {
        r.last_error.store(error, Ordering::Release);
    }
}

extern "C" fn disconnect_work(
    _owner_valid: i32,
    event: i32,
    argument: *mut core::ffi::c_void,
) -> i32 {
    if argument.is_null() {
        return 0;
    }
    let generation = unsafe { argument.cast::<u32>().read() };
    unsafe { bt_free(argument) };
    let r = runtime();
    if event != DISCONNECT_TIMER_EVENT as i32 || generation != r.generation {
        return 0;
    }
    if let Err(error) = disconnect_owned() {
        r.last_error.store(error, Ordering::Release);
        let _ = try_with_core(|core| {
            if core.controller.model.connection
                == canopus_bluetooth_audio_core::ConnectionState::Disconnecting
            {
                core.controller.model.connection =
                    canopus_bluetooth_audio_core::ConnectionState::Ready;
                core.controller.model.touch();
            }
        });
    }
    0
}

/// Dispatches teardown through the stock external-event ring, which signals the
/// Bluetooth FSM instead of waiting for unrelated radio traffic.
pub fn disconnect() -> Result<(), i32> {
    let r = runtime();
    let state = r.transport_state.load(Ordering::Acquire);
    if state != TRANSPORT_WAIT_BOND
        && ((state != TRANSPORT_CONNECTING
            && state != TRANSPORT_CONNECTED
            && state != TRANSPORT_FAILED)
            || r.signaling_cid.load(Ordering::Acquire) <= 0x3f)
    {
        return Err(ERR_STATE);
    }
    let owner = unsafe { bt_l2cap_owner() };
    if owner.is_null() {
        return Err(ERR_STATE);
    }
    let token = unsafe { bt_alloc(core::mem::size_of::<u32>() as u32) } as *mut u32;
    if token.is_null() {
        return Err(ERR_ALLOC);
    }
    unsafe { token.write(r.generation) };
    unsafe {
        let _ = bt_queue_external(
            owner,
            disconnect_work,
            bt_queue_free_addr(),
            token.cast(),
            DISCONNECT_TIMER_EVENT,
        );
    }
    Ok(())
}

fn submit_signaling_disconnect() -> Result<(), i32> {
    let r = runtime();
    if r.transport_state.load(Ordering::Acquire) != TRANSPORT_DISCONNECTING
        || r.signaling_cid.load(Ordering::Acquire) <= 0x3f
    {
        return Err(ERR_STATE);
    }
    let request = unsafe { bt_alloc(4) } as *mut DisconnectRequest;
    if request.is_null() {
        return Err(ERR_ALLOC);
    }
    unsafe {
        (*request).private_cid = r.signaling_cid.load(Ordering::Acquire) as u16;
        (*request).caller_tag = 0;
        bt_l2cap_disconnect(request);
    }
    Ok(())
}

fn submit_avrcp_disconnect() -> Result<(), i32> {
    let r = runtime();
    let cid = r.avrcp_cid.load(Ordering::Acquire);
    if cid <= 0x3f {
        return Err(ERR_AVRCP_STATE);
    }
    let request = unsafe { bt_alloc(4) } as *mut DisconnectRequest;
    if request.is_null() {
        return Err(ERR_ALLOC);
    }
    unsafe {
        (*request).private_cid = cid as u16;
        (*request).caller_tag = 0;
    }
    r.avrcp_state.store(AVRCP_DISCONNECTING, Ordering::Release);
    unsafe { bt_l2cap_disconnect(request) };
    Ok(())
}

fn continue_control_disconnect() -> Result<(), i32> {
    if runtime().avrcp_cid.load(Ordering::Acquire) > 0x3f
        && runtime().avrcp_state.load(Ordering::Acquire) != AVRCP_DISCONNECTING
    {
        submit_avrcp_disconnect()
    } else {
        submit_signaling_disconnect()
    }
}

fn disconnect_owned() -> Result<(), i32> {
    let r = runtime();
    let state = r.transport_state.load(Ordering::Acquire);
    if state == TRANSPORT_WAIT_BOND {
        if r.transport_state
            .compare_exchange(
                TRANSPORT_WAIT_BOND,
                TRANSPORT_READY,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            return Err(ERRNO_EBUSY);
        }
        if let Some(address) = target_load() {
            bluetooth::cancel_connect_pairing(address);
        }
        return Ok(());
    }
    if (state != TRANSPORT_CONNECTING && state != TRANSPORT_CONNECTED && state != TRANSPORT_FAILED)
        || r.signaling_cid.load(Ordering::Acquire) <= 0x3f
    {
        return Err(ERR_STATE);
    }
    if r.transport_state
        .compare_exchange(
            state,
            TRANSPORT_DISCONNECTING,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_err()
    {
        return Err(ERRNO_EBUSY);
    }

    // Disconnect the media channel first. Avoid asking this firmware to process
    // two L2CAP disconnect requests concurrently; the previous overlap could
    // leave one request waiting on the stack's long teardown path. The media
    // completion callback submits signaling teardown immediately afterward.
    let media_state = r.media_state.load(Ordering::Acquire);
    if r.media_cid.load(Ordering::Acquire) > 0x3f && media_state != MEDIA_DISCONNECTING {
        if let Err(error) = media_disconnect() {
            r.transport_state.store(state, Ordering::Release);
            return Err(error);
        }
        return Ok(());
    }
    if let Err(error) = continue_control_disconnect() {
        r.transport_state.store(state, Ordering::Release);
        return Err(error);
    }
    Ok(())
}

/// Reclaims a failed or stranded-park transport so a new bond attempt can
/// start without a reboot. `Ok(())` restores READY when no live L2CAP channel
/// can exist; `Err(ERRNO_EBUSY)` means a real teardown was queued or is still
/// required and the caller must retry once it completes. Runs under the core
/// lock from the bond preflight and touches only atomics and stock calls.
pub fn recover_parked() -> Result<(), i32> {
    let r = runtime();
    let state = r.transport_state.load(Ordering::Acquire);
    if state != TRANSPORT_FAILED && state != TRANSPORT_WAIT_BOND {
        return Ok(());
    }
    if state == TRANSPORT_WAIT_BOND {
        // A bond transaction genuinely in flight must not be disturbed; a
        // parked WAIT_BOND whose pending flags are clear is a stranded
        // session (for example a dropped BOND_OK dispatch).
        if flag(FLAG_BOND_PENDING | FLAG_REMOVE_PENDING) {
            return Err(ERRNO_EBUSY);
        }
        if let Some(address) = target_load() {
            bluetooth::cancel_connect_pairing(address);
        }
        r.signaling_cid.store(0, Ordering::Release);
        r.signaling_mtu.store(0, Ordering::Release);
        r.signaling_connect_attempts.store(0, Ordering::Release);
        r.last_error.store(0, Ordering::Release);
        let _ = r.transport_state.compare_exchange(
            TRANSPORT_WAIT_BOND,
            TRANSPORT_READY,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        return Ok(());
    }
    if r.signaling_cid.load(Ordering::Acquire) > 0x3f || r.media_cid.load(Ordering::Acquire) > 0x3f
    {
        // The firmware may still hold live channels. Request the same ordered
        // teardown as the user disconnect action; its completion callback
        // restores READY and resets the core state machines.
        let _ = disconnect();
        return Err(ERRNO_EBUSY);
    }
    if r.media_state.load(Ordering::Acquire) != MEDIA_IDLE {
        r.media_generation.fetch_add(1, Ordering::AcqRel);
        r.media_state.store(MEDIA_IDLE, Ordering::Release);
    }
    r.signaling_cid.store(0, Ordering::Release);
    r.signaling_mtu.store(0, Ordering::Release);
    r.signaling_connect_attempts.store(0, Ordering::Release);
    r.last_error.store(0, Ordering::Release);
    let _ = r.transport_state.compare_exchange(
        TRANSPORT_FAILED,
        TRANSPORT_READY,
        Ordering::AcqRel,
        Ordering::Acquire,
    );
    Ok(())
}

unsafe fn u16_at(p: *const u8, off: usize) -> u16 {
    unsafe { core::ptr::read_unaligned(p.add(off) as *const u16) }
}

fn send_signaling(sdu: &[u8]) -> i32 {
    let r = runtime();
    let cid = r.signaling_cid.load(Ordering::Acquire) as u16;
    send_l2cap_sdu(sdu, cid, ERR_STATE, ERR_ALLOC)
}

fn send_avrcp(sdu: &[u8]) -> i32 {
    let r = runtime();
    let cid = r.avrcp_cid.load(Ordering::Acquire) as u16;
    let result = send_l2cap_sdu(sdu, cid, ERR_AVRCP_STATE, ERR_ALLOC);
    if result == 0 {
        r.avrcp_packets_sent.fetch_add(1, Ordering::Relaxed);
    }
    result
}

fn send_l2cap_sdu(sdu: &[u8], cid: u16, state_error: i32, alloc_error: i32) -> i32 {
    if sdu.is_empty() || cid <= 0x3f {
        return state_error;
    }
    let buffer = unsafe { bt_buffer_new(sdu.len() as u16, 12) };
    if buffer.is_null() {
        return alloc_error;
    }
    let queued = unsafe {
        (*buffer).type_ = 1;
        let payload = stock_buffer_payload_mut(buffer);
        core::ptr::copy_nonoverlapping(sdu.as_ptr(), payload, sdu.len());
        bt_l2cap_submit_cid(buffer, cid)
    };
    if queued == 0 {
        unsafe { bt_free(buffer.cast()) };
        return ERR_AUDIO_QUEUE;
    }
    0
}

fn send_media(sdu: &[u8]) -> i32 {
    let r = runtime();
    let cid = r.media_cid.load(Ordering::Acquire) as u16;
    if sdu.is_empty() || cid <= 0x3f {
        return ERR_MEDIA_STATE;
    }
    let buffer = unsafe { bt_buffer_new(sdu.len() as u16, 12) };
    if buffer.is_null() {
        return ERR_MEDIA_ALLOC;
    }
    let queued = unsafe {
        (*buffer).type_ = 1;
        let payload = stock_buffer_payload_mut(buffer);
        core::ptr::copy_nonoverlapping(sdu.as_ptr(), payload, sdu.len());
        bt_l2cap_submit_cid(buffer, cid)
    };
    if queued == 0 {
        unsafe { bt_free(buffer.cast()) };
        return ERR_AUDIO_QUEUE;
    }
    0
}

pub(super) fn media_flow_available() -> bool {
    runtime().media_tx_outstanding.load(Ordering::Acquire) < MAX_MEDIA_TX_OUTSTANDING
}

fn reserve_media_flow_credit() -> bool {
    let outstanding = &runtime().media_tx_outstanding;
    let mut current = outstanding.load(Ordering::Acquire);
    loop {
        if current >= MAX_MEDIA_TX_OUTSTANDING {
            return false;
        }
        match outstanding.compare_exchange_weak(
            current,
            current + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => {
                if current == 0 {
                    // The stall clock runs from the first credit taken.
                    mark_media_flow_progress();
                }
                return true;
            }
            Err(observed) => current = observed,
        }
    }
}

fn mark_media_flow_progress() {
    if let Some(now) = audio_stream::monotonic_ms() {
        runtime()
            .media_flow_progress_ms
            .store(now, Ordering::Release);
    }
}

/// How long the media flow has gone without progress; `None` without a clock.
pub(super) fn media_flow_idle_ms() -> Option<u32> {
    let now = audio_stream::monotonic_ms()?;
    Some(now.wrapping_sub(runtime().media_flow_progress_ms.load(Ordering::Acquire)))
}

/// Most consecutive write-offs before the pump relies on flow events alone:
/// each write-off lets this many more SDUs into a stock queue that may be full.
const MAX_MEDIA_FLOW_RECLAIM_STREAK: u32 = 3;

/// Writes off every outstanding credit after the stack stopped returning them,
/// so a lost flow event cannot silence the stream for good. Bounded per streak.
pub(super) fn reclaim_media_flow_credits() -> bool {
    let r = runtime();
    if r.media_flow_reclaim_streak.load(Ordering::Acquire) >= MAX_MEDIA_FLOW_RECLAIM_STREAK {
        return false;
    }
    r.media_flow_reclaim_streak.fetch_add(1, Ordering::AcqRel);
    r.media_flow_reclaims.fetch_add(1, Ordering::Relaxed);
    r.media_tx_outstanding.store(0, Ordering::Release);
    true
}

fn return_media_flow_credit() {
    let outstanding = &runtime().media_tx_outstanding;
    let mut current = outstanding.load(Ordering::Acquire);
    while current != 0 {
        match outstanding.compare_exchange_weak(
            current,
            current - 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => break,
            Err(observed) => current = observed,
        }
    }
}

/// The radio chip took no packet for this long, and the headphones have little music left.
const RADIO_STALL_MS: u32 = 120;
const LITTLE_LEFT_MS: u32 = 250;
static RADIO_STALLED: AtomicBool = AtomicBool::new(false);

/// Whether the radio got stuck since the last call.
pub fn radio_stalled() -> bool {
    RADIO_STALLED.swap(false, Ordering::AcqRel)
}

fn release_media_flow_credit() {
    let r = runtime();
    let mut outstanding = r.media_tx_outstanding.load(Ordering::Acquire);
    while outstanding != 0 {
        match r.media_tx_outstanding.compare_exchange_weak(
            outstanding,
            outstanding - 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => {
                r.media_packets_completed.fetch_add(1, Ordering::Relaxed);
                if media_flow_idle_ms().is_some_and(|idle| idle >= RADIO_STALL_MS)
                    && audio_stream::ready_ms() < LITTLE_LEFT_MS
                {
                    RADIO_STALLED.store(true, Ordering::Release);
                }
                break;
            }
            Err(current) => outstanding = current,
        }
    }
    r.media_flow_reclaim_streak.store(0, Ordering::Release);
    mark_media_flow_progress();
}

// ---------------------------------------------------------------------------
// What the radio does with the packets
// ---------------------------------------------------------------------------
//
// The receipt for a packet comes as soon as the radio chip has taken it. The chip keeps a queue
// of its own, so a pause on the air stays unseen until that is full. The band's Bluetooth
// program counts what the chip still holds; that is where the pauses show.

/// The headphones' radio link, as every receipt names it.
static AIR_LINK: AtomicU32 = AtomicU32::new(0);
/// How many packets were handed over for them, and how many the chip has taken.
static AIR_HANDED: AtomicU32 = AtomicU32::new(0);
static AIR_TAKEN: AtomicU32 = AtomicU32::new(0);
/// How many of those had been sent off when the chip was last seen to move on, and when that was.
/// No time: it holds nothing, or nobody has looked yet.
static AIR_DONE: AtomicU32 = AtomicU32::new(0);
static AIR_SINCE_MS: AtomicU32 = AtomicU32::new(0);
/// When it was last looked at.
static AIR_SEEN_MS: AtomicU32 = AtomicU32::new(0);
/// The Bluetooth owner stood still: since when, and how many packets had been handed over by then.
/// What it learns about those afterwards may have happened right after that began.
static AIR_STILL_MS: AtomicU32 = AtomicU32::new(0);
static AIR_OLD: AtomicU32 = AtomicU32::new(0);
/// When the headphones last got a packet, or a while earlier if nobody can tell.
static AIR_LAST_MS: AtomicU32 = AtomicU32::new(0);
static AIR_LONGEST_MS: AtomicU32 = AtomicU32::new(0);
/// Whether the chip's count could be read.
static AIR_COUNTED: AtomicBool = AtomicBool::new(false);
/// If not, the most that it may hold: what it has taken since it must have been empty. And when
/// it took the last one.
static AIR_GUESS: AtomicU32 = AtomicU32::new(0);
static AIR_RECEIPT_MS: AtomicU32 = AtomicU32::new(0);

/// Since when there has been no receipt although a packet was handed over; 0: there is none
/// that waits for one. Unlike the credits, this outlives packets that were written off.
static NO_RECEIPT_SINCE_MS: AtomicU32 = AtomicU32::new(0);
/// Nothing has left for the headphones for so long that they may have fallen asleep.
static AIR_TOO_LONG: AtomicBool = AtomicBool::new(false);
/// How many packets the chip has room for, as in the emulator, and how long those last.
const CHIP_ROOM: u32 = 8;
const CHIP_QUEUE_MS: u32 = 120;
/// So many packets can wait for the chip and lie in it, with those that were written off.
const MOST_WAITING: u32 =
    CHIP_ROOM + MAX_MEDIA_TX_OUTSTANDING * (2 + MAX_MEDIA_FLOW_RECLAIM_STREAK);
/// Headphones hold no more than this.
const PLAYED_MS: u32 = 1_500;
/// While music flows, or waits for the radio, somebody looks more often than this.
const STILL_MS: u32 = 40;

fn chip_holds() -> Option<u16> {
    bt_packets_in_radio(AIR_LINK.load(Ordering::Acquire) as u16)
}

/// The media packets that have not been sent off yet: those that wait for the chip, and those
/// inside it. Only from the Bluetooth owner.
pub(super) fn packets_here() -> u32 {
    runtime().media_tx_outstanding.load(Ordering::Acquire) + chip_holds().map_or(0, u32::from)
}

/// The chip has sent all it got, or nobody can tell.
pub(super) fn chip_is_empty() -> bool {
    chip_holds().is_none_or(|held| held == 0)
}

/// The same as of the last look. From any task. After the last song nobody looks any more, and
/// where the chip cannot be asked nobody knows.
pub(super) fn packets_waiting() -> u32 {
    let seen = AIR_SEEN_MS.load(Ordering::Acquire);
    let looked = audio_stream::monotonic_ms().is_some_and(|now| now.wrapping_sub(seen) < 100);
    if !looked || !AIR_COUNTED.load(Ordering::Acquire) {
        return 0;
    }
    let done = AIR_DONE.load(Ordering::Acquire);
    let waiting = AIR_HANDED.load(Ordering::Acquire).wrapping_sub(done);
    if waiting <= MOST_WAITING { waiting } else { 0 }
}

/// Looks whether the chip has moved on. With every receipt, with every packet that is due, and
/// every now and then while the chip takes none.
pub(super) fn watch_air() {
    let Some(now) = audio_stream::monotonic_ms() else {
        return;
    };
    let counted = chip_holds();
    AIR_COUNTED.fetch_or(counted.is_some(), Ordering::AcqRel);
    let held = counted.map_or_else(|| AIR_GUESS.load(Ordering::Acquire), u32::from);
    let done = AIR_TAKEN.load(Ordering::Acquire).wrapping_sub(held);
    let seen = AIR_SEEN_MS.swap(now, Ordering::AcqRel);
    let unseen = now.wrapping_sub(seen);
    let mut since = AIR_SINCE_MS.load(Ordering::Acquire);
    if unseen >= STILL_MS {
        AIR_STILL_MS.store(seen, Ordering::Release);
        AIR_OLD.store(AIR_HANDED.load(Ordering::Acquire), Ordering::Release);
        if since != 0 {
            // That was the band, or at least nobody knows that it was the radio.
            since = since.wrapping_add(unseen).max(1);
            AIR_SINCE_MS.store(since, Ordering::Release);
        }
    }
    if since != 0 && counted.is_some() {
        AIR_LONGEST_MS.fetch_max(now.wrapping_sub(since), Ordering::AcqRel);
    }
    // The headphones do not care whether the band or the radio kept the packets from them, or
    // first the one and then the other.
    let last = AIR_LAST_MS.load(Ordering::Acquire);
    note_silence(now.wrapping_sub(last));
    // A packet that carries no music has no receipt here. It only makes `done` look smaller.
    let later = |one: u32, other: u32| one.wrapping_sub(other) as i32 > 0;
    let moved = later(done, AIR_DONE.load(Ordering::Acquire));
    if moved {
        let still = AIR_STILL_MS.load(Ordering::Acquire);
        let left = if later(done, AIR_OLD.load(Ordering::Acquire)) {
            now
        } else if later(still, last) {
            still
        } else {
            last
        };
        AIR_LAST_MS.store(left, Ordering::Release);
    }
    if held == 0 || since == 0 || moved {
        AIR_DONE.store(done, Ordering::Release);
        let since = if held == 0 { 0 } else { now.max(1) };
        AIR_SINCE_MS.store(since, Ordering::Release);
    }
}

fn note_silence(pause_ms: u32) {
    if pause_ms >= media::PacketClock::ASLEEP_MS {
        AIR_TOO_LONG.store(true, Ordering::Release);
    }
}

/// A packet is on its way to the chip.
fn chip_gets_one() {
    AIR_HANDED.fetch_add(1, Ordering::AcqRel);
    let now = audio_stream::monotonic_ms().unwrap_or(0).max(1);
    let idle_ms = now.wrapping_sub(AIR_RECEIPT_MS.load(Ordering::Acquire));
    let first = NO_RECEIPT_SINCE_MS.compare_exchange(0, now, Ordering::AcqRel, Ordering::Acquire);
    if first.is_ok() && idle_ms >= CHIP_QUEUE_MS {
        AIR_GUESS.store(0, Ordering::Release);
    }
}

/// The chip has taken a packet. How long it took none tells something, too, where its own
/// count cannot be read.
fn chip_took_one(link: u16) {
    AIR_LINK.store(link.into(), Ordering::Release);
    AIR_TAKEN.fetch_add(1, Ordering::AcqRel);
    let guess = AIR_GUESS.load(Ordering::Acquire) + 1;
    AIR_GUESS.store(guess.min(CHIP_ROOM), Ordering::Release);
    watch_air();
    let since = NO_RECEIPT_SINCE_MS.swap(0, Ordering::AcqRel);
    let Some(now) = audio_stream::monotonic_ms() else {
        return;
    };
    AIR_RECEIPT_MS.store(now, Ordering::Release);
    if since == 0 {
        return;
    }
    if chip_holds().is_none() {
        note_silence(now.wrapping_sub(since) + CHIP_QUEUE_MS);
    }
    if runtime().media_tx_outstanding.load(Ordering::Acquire) > 1 {
        NO_RECEIPT_SINCE_MS.store(now.max(1), Ordering::Release);
    }
}

/// Whether the headphones got nothing for too long since the stream was started, however much
/// music they still held.
pub(super) fn may_be_asleep() -> bool {
    AIR_TOO_LONG.load(Ordering::Acquire)
}

/// The chip has something for the headphones and sends nothing. They play on with what they hold,
/// and do not hear of a pause before that is over. After [`PLAYED_MS`] they have played it all.
pub(super) fn radio_is_stuck() -> bool {
    let Some(now) = audio_stream::monotonic_ms() else {
        return false;
    };
    let stuck = |since: u32| since != 0 && (STILL_MS..PLAYED_MS).contains(&now.wrapping_sub(since));
    stuck(NO_RECEIPT_SINCE_MS.load(Ordering::Acquire))
        || AIR_COUNTED.load(Ordering::Acquire) && stuck(AIR_SINCE_MS.load(Ordering::Acquire))
}

/// The longest time that the radio chip had music for the headphones and sent none of it. None:
/// its count cannot be read.
pub fn longest_air_pause_ms() -> Option<u32> {
    AIR_COUNTED
        .load(Ordering::Acquire)
        .then(|| AIR_LONGEST_MS.load(Ordering::Acquire))
}

/// The stream begins. What the chip did before is no pause in it.
pub(super) fn air_anew() {
    let now = audio_stream::monotonic_ms().unwrap_or(0);
    AIR_LAST_MS.store(now, Ordering::Release);
    AIR_SEEN_MS.store(now, Ordering::Release);
    AIR_SINCE_MS.store(0, Ordering::Release);
    // Of packets on a channel that is closed nobody hears any more.
    let taken = AIR_TAKEN.load(Ordering::Acquire);
    AIR_HANDED.store(taken, Ordering::Release);
    AIR_DONE.store(taken, Ordering::Release);
    NO_RECEIPT_SINCE_MS.store(0, Ordering::Release);
    AIR_TOO_LONG.store(false, Ordering::Release);
}

/// There are other headphones, or the same ones anew.
pub fn forget_air() {
    air_anew();
    PAUSE_USELESS.store(false, Ordering::Release);
    AIR_LONGEST_MS.store(0, Ordering::Release);
    AIR_COUNTED.store(false, Ordering::Release);
}

pub(super) fn reset_audio_media_flow() {
    let r = runtime();
    r.media_tx_outstanding.store(0, Ordering::Release);
    r.media_packets_queued.store(0, Ordering::Release);
    r.media_packets_completed.store(0, Ordering::Release);
    r.media_startup_silence_queued.store(0, Ordering::Release);
    r.media_flow_reclaims.store(0, Ordering::Release);
    r.media_flow_reclaim_streak.store(0, Ordering::Release);
}

pub(super) fn send_audio_media(sdu: &[u8]) -> i32 {
    let r = runtime();
    if !reserve_media_flow_credit() {
        return ERRNO_EBUSY;
    }
    let result = send_media(sdu);
    if result == 0 {
        r.media_packets_queued.fetch_add(1, Ordering::Relaxed);
        chip_gets_one();
    } else {
        return_media_flow_credit();
    }
    result
}

/// Maps the AVDTP source state into the UI model's stream state.
fn sync_stream_state(core: &mut Core, state: SourceState) {
    core.controller.model.stream = match state {
        SourceState::Discovering => StreamState::Discovering,
        SourceState::ReadingCapabilities => StreamState::ReadingCapabilities,
        SourceState::Configuring => StreamState::Configuring,
        SourceState::Opening => StreamState::Opening,
        SourceState::Open => StreamState::Open,
        SourceState::Starting => StreamState::Starting,
        SourceState::Streaming => StreamState::Streaming,
        SourceState::Suspending => StreamState::Suspending,
        SourceState::Failed => StreamState::Failed,
        SourceState::Idle => StreamState::Idle,
    };
    core.controller.model.touch();
}

// ---------------------------------------------------------------------------
// The pause between songs
// ---------------------------------------------------------------------------
//
// Real headphones (seen on AirPods Pro 2) play nothing more once the music has
// stopped without a SUSPEND, even though they accept every further packet. So
// each song ends with a SUSPEND and the next one begins with a START.

/// How much sound the headphones may still hold when the last packet leaves, in addition to the
/// music that was sent ahead.
const DRAIN_MS: u32 = 500;
/// Headphones that have not answered a SUSPEND by then are not going to.
const PAUSE_ANSWER_MS: u32 = 3000;
/// Timers of an earlier pause do nothing.
static PAUSE_ROUND: AtomicU32 = AtomicU32::new(0);
/// The timer of the last pause, until it has ended. The others would lie around
/// for 3 seconds each. Only the Bluetooth owner touches it.
static PAUSE_TIMER: AtomicU32 = AtomicU32::new(0);
/// A stream that went quiet was paused, to be started anew. Once is enough for
/// headphones that refuse it.
static PAUSE_TRIED: AtomicBool = AtomicBool::new(false);
/// They left a pause unanswered. That takes 3 seconds, so a jump does without from then on.
static PAUSE_USELESS: AtomicBool = AtomicBool::new(false);
/// How often a stream was started anew by itself since the headphones connected.
pub static RESTARTS: AtomicU32 = AtomicU32::new(0);
/// How long the headphones get between a pause and the next start, if it does not come
/// later anyway. By hand nobody is much faster, and starts by hand are what is known to
/// work with AirPods.
const REST_MS: u32 = 300;
/// When the headphones last said yes to a pause.
static PAUSED_MS: AtomicU32 = AtomicU32::new(0);

/// How much of [`REST_MS`] is left.
fn rest_left() -> Option<u32> {
    let since = audio_stream::monotonic_ms()?.wrapping_sub(PAUSED_MS.load(Ordering::Acquire));
    REST_MS.checked_sub(since).filter(|left| *left != 0)
}

/// Says whether there is a timer for it.
fn look_at_pause(delay_ms: u32) -> bool {
    let owner = unsafe { bt_l2cap_owner() };
    if owner.is_null() {
        return false;
    }
    let token = unsafe { bt_alloc(core::mem::size_of::<u32>() as u32) } as *mut u32;
    if token.is_null() {
        return false;
    }
    unsafe {
        token.write(PAUSE_ROUND.load(Ordering::Acquire));
        let handle = bt_timer_add(
            owner,
            delay_ms,
            PAUSE_EVENT,
            pause_work as *const () as *mut core::ffi::c_void,
            token.cast(),
            CALLBACK_RETRY_TAG.as_ptr(),
            1,
        );
        if handle == 0 {
            bt_free(token.cast());
        }
        let mut last = PAUSE_TIMER.swap(handle, Ordering::AcqRel);
        if last != 0 {
            let _ = bt_timer_cancel(&mut last);
        }
        handle != 0
    }
}

extern "C" fn pause_work(owner_valid: i32, _event: i32, argument: *mut core::ffi::c_void) -> i32 {
    // Its handle is worth nothing now; the firmware may give it to another timer.
    PAUSE_TIMER.store(0, Ordering::Release);
    if argument.is_null() {
        return 0;
    }
    let round = unsafe { argument.cast::<u32>().read() };
    unsafe { bt_free(argument) };
    if owner_valid != 0
        && round == PAUSE_ROUND.load(Ordering::Acquire)
        && try_with_core(pause_step).is_none()
    {
        // The page holds the core right now.
        look_at_pause(CALLBACK_RETRY_DELAY_MS);
    }
    0
}

/// Asks the headphones to pause, or gives up on ones that never answered.
fn pause_step(core: &mut Core) {
    let r = runtime();
    match core.source.state {
        SourceState::Streaming if r.media_state.load(Ordering::Acquire) == MEDIA_COMPLETE => {
            let Ok(len) = core.source.suspend(&mut core.signaling_out) else {
                return;
            };
            if send_signaling(&core.signaling_out[..len]) == 0 {
                r.media_state.store(MEDIA_SUSPENDING, Ordering::Release);
                PAUSE_ROUND.fetch_add(1, Ordering::AcqRel);
                look_at_pause(PAUSE_ANSWER_MS);
            } else {
                core.source.suspend_unanswered();
            }
        }
        SourceState::Suspending => {
            core.source.suspend_unanswered();
            PAUSE_USELESS.store(true, Ordering::Release);
            pause_settled(core);
        }
        // They have had their rest.
        SourceState::Open => start_waiting(core),
        _ => {}
    }
}

/// Between songs again. Starts the song that was asked for in the meantime.
fn pause_settled(core: &mut Core) {
    end_song(core);
    if core.source.state == SourceState::Open {
        PAUSED_MS.store(audio_stream::monotonic_ms().unwrap_or(0), Ordering::Release);
    }
    start_waiting(core);
    // The last song has been heard to its end only now.
    tell_playback(core, super::playback::status(core));
}

/// Starts the song that waits for the end of a pause, if there is one.
fn start_waiting(core: &mut Core) {
    let r = runtime();
    if r.media_flags
        .fetch_and(!MEDIA_FLAG_START_WHEN_CONNECTED, Ordering::AcqRel)
        & MEDIA_FLAG_START_WHEN_CONNECTED
        == 0
    {
        return;
    }
    core.controller.model.stream = StreamState::Starting;
    if let Err(error) = start_audio(core, input::buffer().generation()) {
        r.last_error.store(error, Ordering::Release);
        audio_stream::transport_lost();
        core.controller.model.stream = StreamState::Open;
    }
}

/// No song is playing any more; the stream itself may still be running.
fn end_song(core: &mut Core) {
    PAUSE_ROUND.fetch_add(1, Ordering::AcqRel);
    runtime()
        .media_state
        .store(MEDIA_COMPLETE, Ordering::Release);
    core.controller.model.stream = StreamState::Open;
    core.controller.model.touch();
}

/// The headphones tidied up the quiet stream: set it up again on the same link.
/// The song starts as soon as its new channel is open.
fn reopen_stream(core: &mut Core) -> Result<(), i32> {
    let r = runtime();
    if r.transport_state.load(Ordering::Acquire) != TRANSPORT_CONNECTED {
        return Err(ERR_MEDIA_STATE);
    }
    if r.media_state.load(Ordering::Acquire) != MEDIA_IDLE {
        // The old channel is still closing.
        return Err(ERRNO_EBUSY);
    }
    let len = core
        .source
        .reopen(&mut core.signaling_out)
        .map_err(|_| ERR_MEDIA_STATE)?;
    let sent = send_signaling(&core.signaling_out[..len]);
    if sent != 0 {
        core.source.stream_lost();
        return Err(sent);
    }
    r.media_flags.fetch_or(
        MEDIA_FLAG_SONG | MEDIA_FLAG_START_WHEN_CONNECTED,
        Ordering::AcqRel,
    );
    Ok(())
}

/// Handles the AVDTP stream transitions that drive the media channel.
fn handle_stream_transition(core: &mut Core, before: SourceState, after: SourceState) -> i32 {
    let r = runtime();
    match (before, after) {
        (SourceState::Opening, SourceState::Open) => media_submit_connect(),
        (SourceState::Starting, SourceState::Streaming) => {
            audio_stream::stream_started();
            if r.media_flags
                .fetch_and(!MEDIA_FLAG_CANCELLED, Ordering::AcqRel)
                & MEDIA_FLAG_CANCELLED
                != 0
            {
                end_song(core);
                pause_step(core);
                0
            } else if r.media_flags.load(Ordering::Acquire) & MEDIA_FLAG_SONG != 0 {
                audio_stream::begin(core, input::buffer().generation())
            } else {
                end_song(core);
                pause_step(core);
                0
            }
        }
        (SourceState::Open, SourceState::Streaming) => {
            // Remote START. Ensure the media channel is ready, then begin.
            let media_state = r.media_state.load(Ordering::Acquire);
            if media_state != MEDIA_CONNECTED && media_state != MEDIA_COMPLETE {
                return ERR_MEDIA_STATE;
            }
            r.media_state.store(MEDIA_STARTING, Ordering::Release);
            if r.media_flags.load(Ordering::Acquire) & MEDIA_FLAG_SONG != 0 {
                audio_stream::begin(core, input::buffer().generation())
            } else {
                end_song(core);
                pause_step(core);
                0
            }
        }
        (SourceState::Starting, SourceState::Open) => {
            // The sink refused START. Only this playback attempt fails: the
            // stream stays configured and the next play sends START again.
            let external = r.media_flags.load(Ordering::Acquire) & MEDIA_FLAG_SONG != 0;
            forget_media_flags();
            if external {
                super::playback::cut_off(core);
                audio_stream::transport_lost();
            }
            r.media_state.store(MEDIA_COMPLETE, Ordering::Release);
            r.last_error.store(ERR_REMOTE, Ordering::Release);
            0
        }
        (SourceState::Suspending, SourceState::Open | SourceState::Streaming) => {
            // Paused, or refused; either way the next song can start.
            PAUSE_USELESS.store(false, Ordering::Release);
            pause_settled(core);
            0
        }
        (SourceState::Streaming, SourceState::Open) => {
            PAUSE_USELESS.store(false, Ordering::Release);
            // SUSPEND accepted; the producer will issue START again when data is
            // available. Both media timers are generation-cancelled here.
            let external = r.media_flags.load(Ordering::Acquire) & MEDIA_FLAG_SONG != 0;
            forget_media_flags();
            audio_stream::cancel_timer();
            if external {
                r.media_flags.fetch_or(MEDIA_FLAG_SONG, Ordering::AcqRel);
                let input = input::buffer();
                input.mark_underrun(input.generation());
                // What they held is gone.
                let again = super::playback::go_back(core);
                if !again {
                    let _ = audio_stream::schedule_wake();
                }
            }
            r.media_state.store(MEDIA_COMPLETE, Ordering::Release);
            0
        }
        (_, SourceState::Idle) => {
            super::playback::cut_off(core);
            let media_cid = r.media_cid.load(Ordering::Acquire);
            if media_cid > 0x3f {
                if media_disconnect().is_err() {
                    forget_media_flags();
                    audio_stream::cancel_timer();
                    r.media_generation.fetch_add(1, Ordering::AcqRel);
                    r.media_cid.store(0, Ordering::Release);
                    r.media_mtu.store(0, Ordering::Release);
                    r.media_state.store(MEDIA_IDLE, Ordering::Release);
                }
            } else if r.media_state.load(Ordering::Acquire) != MEDIA_IDLE {
                // CLOSE/ABORT can arrive while the second L2CAP request is still
                // connecting and therefore has no CID to disconnect. Invalidate
                // that request's callback generation before allowing reconnect.
                forget_media_flags();
                audio_stream::cancel_timer();
                r.media_generation.fetch_add(1, Ordering::AcqRel);
                r.media_mtu.store(0, Ordering::Release);
                r.media_state.store(MEDIA_IDLE, Ordering::Release);
            }
            0
        }
        _ => 0,
    }
}

fn queue_owned_callback(run: QueueWork, event: u8, argument: *mut core::ffi::c_void) -> bool {
    let owner = unsafe { bt_l2cap_owner() };
    if owner.is_null() {
        return false;
    }
    // A tail-queued retry can run again before a lower-priority UI lock holder
    // is scheduled. A short one-shot timer yields the CPU and bounds the retry
    // to one attempt without ever spinning in the Bluetooth owner.
    unsafe {
        bt_timer_add(
            owner,
            CALLBACK_RETRY_DELAY_MS,
            event,
            run as *const () as *mut core::ffi::c_void,
            argument,
            CALLBACK_RETRY_TAG.as_ptr(),
            1,
        ) != 0
    }
}

pub(super) fn queue_audio_retry(
    run: QueueWork,
    event: u8,
    argument: *mut core::ffi::c_void,
) -> bool {
    queue_owned_callback(run, event, argument)
}

// ---------------------------------------------------------------------------
// Channel messages
// ---------------------------------------------------------------------------

/// Which channel a message is about; media names its connection attempt.
#[derive(Clone, Copy)]
enum Channel {
    Signaling,
    Avrcp,
    Media(u32),
}

type Message = (Channel, u32, *mut core::ffi::c_void);
const WAITING_MAX: usize = 16;

/// Messages that arrived while the page held the core, oldest first.
///
/// None may be lost or overtaken: "open" only makes sense after "number given".
/// Trying each one again by itself breaks that order: the next message may
/// arrive before a timer of 5 ms ends. Only the Bluetooth owner touches this
/// list, from channel callbacks and its timers.
struct Waiting {
    messages: [Option<Message>; WAITING_MAX],
    count: usize,
    timer: bool,
}

struct OwnerOnly(core::cell::UnsafeCell<Waiting>);
// SAFETY: see `Waiting`; there is one Bluetooth owner task.
unsafe impl Sync for OwnerOnly {}
static WAITING: OwnerOnly = OwnerOnly(core::cell::UnsafeCell::new(Waiting {
    messages: [None; WAITING_MAX],
    count: 0,
    timer: false,
}));

/// Handles one message. False when the core is busy; nothing has happened then.
fn handle((channel, event, argument): Message) -> bool {
    match channel {
        Channel::Signaling => signaling_event(event, argument),
        Channel::Avrcp => avrcp_event(event, argument),
        Channel::Media(generation) => media_event(event, argument, generation),
    }
}

fn catch_up(waiting: &mut Waiting) {
    let mut done = 0;
    while done < waiting.count && waiting.messages[done].is_none_or(handle) {
        done += 1;
    }
    waiting.messages.copy_within(done..waiting.count, 0);
    waiting.count -= done;
}

fn look_again(waiting: &mut Waiting) {
    if waiting.count != 0 && !waiting.timer {
        waiting.timer = queue_owned_callback(waiting_work, WAITING_EVENT, core::ptr::null_mut());
    }
}

extern "C" fn waiting_work(
    _owner_valid: i32,
    _event: i32,
    _argument: *mut core::ffi::c_void,
) -> i32 {
    // SAFETY: owner timers run in the Bluetooth owner, one at a time.
    let waiting = unsafe { &mut *WAITING.0.get() };
    waiting.timer = false;
    catch_up(waiting);
    look_again(waiting);
    0
}

/// Handles what still waits, for when its timer was dropped.
pub fn look_at_waiting() {
    let owner = unsafe { bt_l2cap_owner() };
    if !owner.is_null() {
        unsafe {
            let _ = bt_queue_external(
                owner,
                waiting_work,
                bt_queue_free_addr(),
                core::ptr::null_mut(),
                WAITING_EVENT,
            );
        }
    }
}

fn receive(channel: Channel, event: u32, argument: *mut core::ffi::c_void) -> i32 {
    if argument.is_null() {
        return 0;
    }
    // SAFETY: the stack calls channel callbacks in the Bluetooth owner only.
    let waiting = unsafe { &mut *WAITING.0.get() };
    catch_up(waiting);
    let message = (channel, event, argument);
    if waiting.count == 0 && handle(message) {
        return 0;
    }
    if waiting.count == WAITING_MAX {
        give_up(channel);
        unsafe { bt_free(argument) };
        return 0;
    }
    waiting.messages[waiting.count] = Some(message);
    waiting.count += 1;
    look_again(waiting);
    0
}

/// The core stayed busy for more messages than can wait.
fn give_up(channel: Channel) {
    let r = runtime();
    r.last_error.store(ERRNO_EBUSY, Ordering::Release);
    match channel {
        Channel::Signaling => r.transport_state.store(TRANSPORT_FAILED, Ordering::Release),
        Channel::Avrcp => {
            r.avrcp_error.store(ERRNO_EBUSY, Ordering::Release);
            r.avrcp_state.store(AVRCP_FAILED, Ordering::Release);
        }
        Channel::Media(_) => r.media_state.store(MEDIA_FAILED, Ordering::Release),
    }
}

extern "C" fn l2cap_callback(event: u32, argument: *mut core::ffi::c_void) -> i32 {
    receive(Channel::Signaling, event, argument)
}

fn signaling_event(event: u32, argument: *mut core::ffi::c_void) -> bool {
    let r = runtime();
    let dispatch = |core: &mut Core| {
        let packet = argument as *const u8;
        let result = (|| match event {
            EVENT_CONNECTION_CONFIRM => {
                let cid = unsafe { u16_at(packet, 0) };
                let state = r.transport_state.load(Ordering::Acquire);
                if state != TRANSPORT_CONNECTING || cid <= 0x3f {
                    return ERR_STATE;
                }
                r.signaling_cid.store(cid as u32, Ordering::Release);
                0
            }
            EVENT_CONNECTION_COMPLETE => {
                let cid = unsafe { u16_at(packet, EVENT_COMPLETE_CID_OFFSET) };
                let state = r.transport_state.load(Ordering::Acquire);
                if state != TRANSPORT_CONNECTING
                    || cid != r.signaling_cid.load(Ordering::Acquire) as u16
                {
                    return ERR_STATE;
                }
                let mtu = unsafe { u16_at(packet, EVENT_COMPLETE_MTU_OFFSET) };
                r.signaling_mtu.store(mtu as u32, Ordering::Release);
                r.transport_state
                    .store(TRANSPORT_CONNECTED, Ordering::Release);
                if let Some(address) = target_load() {
                    core.controller.connected(Address(address));
                    super::peer_store::schedule_flush();
                }
                let avrcp_result = avrcp_submit_connect();
                if avrcp_result != 0 {
                    // AVRCP is an independent optional profile. Keep A2DP usable
                    // for sinks that do not expose AVCTP PSM 23.
                    r.last_error.store(avrcp_result, Ordering::Release);
                    r.avrcp_error.store(avrcp_result, Ordering::Release);
                    r.avrcp_state.store(AVRCP_FAILED, Ordering::Release);
                }
                let result = core.source.connected(&mut core.signaling_out);
                sync_stream_state(core, core.source.state);
                match result {
                    Ok(len) if len > 0 => send_signaling(&core.signaling_out[..len]),
                    Ok(_) => 0,
                    Err(_) => ERR_PACKET,
                }
            }
            EVENT_DATA => {
                let total = unsafe { u16_at(packet, 0) } as usize;
                let offset = unsafe { u16_at(packet, 2) } as usize;
                let cid = unsafe { u16_at(packet, 4) };
                let state = r.transport_state.load(Ordering::Acquire);
                if state == TRANSPORT_DISCONNECTING {
                    // An answer that crossed our goodbye.
                    return 0;
                }
                if state != TRANSPORT_CONNECTED
                    || cid != r.signaling_cid.load(Ordering::Acquire) as u16
                    || total < offset
                {
                    return ERR_PACKET;
                }
                let input =
                    unsafe { core::slice::from_raw_parts(packet.add(4 + offset), total - offset) };
                let before = core.source.state;
                let result = core.source.receive(input, &mut core.signaling_out);
                let after = core.source.state;
                let (signal, code) = core.source.last_reject;
                r.avdtp_reject
                    .store(u32::from(signal) << 8 | u32::from(code), Ordering::Release);
                sync_stream_state(core, after);
                match result {
                    Ok(len) if len > 0 => {
                        let send = send_signaling(&core.signaling_out[..len]);
                        if send != 0 {
                            return send;
                        }
                    }
                    Err(error) => {
                        let failure = match error {
                            avdtp::Error::Rejected(_) => ERR_REMOTE,
                            avdtp::Error::Unsupported => ERR_CODEC_UNSUPPORTED,
                            avdtp::Error::State => ERR_STATE,
                            avdtp::Error::Packet | avdtp::Error::Overflow => ERR_PACKET,
                        };
                        if error == avdtp::Error::Unsupported {
                            let caps = core.source.last_codec_caps;
                            r.sbc_caps_lo.store(
                                u32::from_le_bytes([caps[0], caps[1], caps[2], caps[3]]),
                                Ordering::Release,
                            );
                            r.sbc_caps_hi.store(
                                u32::from_le_bytes([caps[4], caps[5], 0, 0]),
                                Ordering::Release,
                            );
                        }
                        core.source.state = SourceState::Failed;
                        sync_stream_state(core, SourceState::Failed);
                        r.last_error.store(failure, Ordering::Release);
                        r.transport_state.store(TRANSPORT_FAILED, Ordering::Release);
                        return failure;
                    }
                    Ok(_) => {}
                }
                handle_stream_transition(core, before, after)
            }
            EVENT_CHANNEL_STATUS_4 | EVENT_CHANNEL_STATUS_5 | EVENT_FLOW_STATUS => 0,
            EVENT_DISCONNECTION_COMPLETE => {
                let cid = unsafe { u16_at(packet, 0) };
                let mtu = unsafe { u16_at(packet, 2) };
                let state = r.transport_state.load(Ordering::Acquire);
                if (state != TRANSPORT_CONNECTING
                    && state != TRANSPORT_CONNECTED
                    && state != TRANSPORT_DISCONNECTING
                    && state != TRANSPORT_FAILED)
                    || r.signaling_cid.load(Ordering::Acquire) <= 0x3f
                    || cid != r.signaling_cid.load(Ordering::Acquire) as u16
                {
                    return ERR_STATE;
                }
                r.signaling_cid.store(0, Ordering::Release);
                r.signaling_mtu.store(mtu as u32, Ordering::Release);
                // The Band 10 gives a reason even when the listener hung up.
                if mtu != 0 && state != TRANSPORT_DISCONNECTING {
                    r.last_error.store(ERR_REMOTE, Ordering::Release);
                }
                forget_media_flags();
                audio_stream::transport_lost();
                let media_state = r.media_state.load(Ordering::Acquire);
                let media_cid = r.media_cid.load(Ordering::Acquire);
                let awaiting_media_disconnect = if media_cid > 0x3f {
                    if media_state == MEDIA_DISCONNECTING {
                        true
                    } else {
                        media_disconnect().is_ok()
                    }
                } else {
                    false
                };
                if !awaiting_media_disconnect {
                    // No live CID can produce a completion callback. Invalidate
                    // any in-flight connect callback and finish teardown here.
                    if media_state != MEDIA_IDLE {
                        r.media_generation.fetch_add(1, Ordering::AcqRel);
                    }
                    r.media_cid.store(0, Ordering::Release);
                    r.media_mtu.store(0, Ordering::Release);
                    r.media_state.store(MEDIA_IDLE, Ordering::Release);
                }
                core.source.media_connected = false;
                core.source = avdtp::Source::with_policy(r.generation, super::rate::policy());
                r.transport_state.store(TRANSPORT_READY, Ordering::Release);
                if let Some(address) = target_load() {
                    bluetooth::cancel_connect_pairing(address);
                    core.controller.disconnected(Address(address));
                }
                super::playback::link_closed(core);
                0
            }
            _ => ERR_STATE,
        })();
        if result != 0 {
            r.last_error.store(result, Ordering::Release);
            r.transport_state.store(TRANSPORT_FAILED, Ordering::Release);
            core.source.state = SourceState::Failed;
            sync_stream_state(core, SourceState::Failed);
        }
        result
    };
    // Blocking here could stop the lower-priority task that holds the core.
    if try_with_core(dispatch).is_none() {
        return false;
    }
    unsafe { bt_free(argument) };
    true
}

// ---------------------------------------------------------------------------
// AVRCP control channel
// ---------------------------------------------------------------------------

fn avrcp_submit_connect() -> i32 {
    let r = runtime();
    if r.transport_state.load(Ordering::Acquire) != TRANSPORT_CONNECTED
        || r.avrcp_state
            .compare_exchange(
                AVRCP_IDLE,
                AVRCP_CONNECTING,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
    {
        return ERR_AVRCP_STATE;
    }
    let request = unsafe { bt_alloc(CONNECT_REQUEST_SIZE as u32) } as *mut u8;
    if request.is_null() {
        r.avrcp_state.store(AVRCP_IDLE, Ordering::Release);
        return ERR_ALLOC;
    }
    let Some(address) = target_load() else {
        unsafe { bt_free(request.cast()) };
        r.avrcp_state.store(AVRCP_IDLE, Ordering::Release);
        return ERR_AVRCP_STATE;
    };
    unsafe {
        core::ptr::write_bytes(request, 0, CONNECT_REQUEST_SIZE);
        configure_avctp_connect_request(request);
        core::ptr::write_unaligned(
            request.add(CONNECT_CALLBACK_OFFSET).cast::<u32>(),
            avrcp_l2cap_callback as *const () as usize as u32,
        );
        core::ptr::copy_nonoverlapping(address.as_ptr(), request.add(CONNECT_ADDRESS_OFFSET), 6);
    }
    r.avrcp_generation.fetch_add(1, Ordering::AcqRel);
    r.avrcp_last_event.store(0, Ordering::Release);
    r.avrcp_error.store(0, Ordering::Release);
    r.avrcp_packets_sent.store(0, Ordering::Release);
    r.avrcp_packets_received.store(0, Ordering::Release);
    r.avrcp_rx_header.store(0, Ordering::Release);
    r.avrcp_rx_length.store(0, Ordering::Release);
    let volume = volume_store::selected(address, avrcp::DEFAULT_VOLUME);
    r.avrcp_volume.store(volume as u32, Ordering::Release);
    r.avrcp_cid.store(0, Ordering::Release);
    r.avrcp_mtu.store(0, Ordering::Release);
    if unsafe { bt_l2cap_connect(request.cast()) } == 0 {
        r.avrcp_state.store(AVRCP_IDLE, Ordering::Release);
        return ERR_AVRCP_STATE;
    }
    0
}

extern "C" fn avrcp_l2cap_callback(event: u32, argument: *mut core::ffi::c_void) -> i32 {
    receive(Channel::Avrcp, event, argument)
}

fn avrcp_event(event: u32, argument: *mut core::ffi::c_void) -> bool {
    let r = runtime();
    let packet = argument.cast::<u8>();
    r.avrcp_last_event.store(event, Ordering::Release);
    let dispatch = |core: &mut Core| {
        let result = (|| match event {
            EVENT_CONNECTION_CONFIRM => {
                let cid = unsafe { u16_at(packet, 0) };
                if r.avrcp_state.load(Ordering::Acquire) != AVRCP_CONNECTING || cid <= 0x3f {
                    return ERR_AVRCP_STATE;
                }
                r.avrcp_cid.store(cid as u32, Ordering::Release);
                0
            }
            EVENT_CONNECTION_COMPLETE => {
                let cid = unsafe { u16_at(packet, EVENT_COMPLETE_CID_OFFSET) };
                if r.avrcp_state.load(Ordering::Acquire) != AVRCP_CONNECTING
                    || cid != r.avrcp_cid.load(Ordering::Acquire) as u16
                {
                    return ERR_AVRCP_STATE;
                }
                r.avrcp_mtu.store(
                    unsafe { u16_at(packet, EVENT_COMPLETE_MTU_OFFSET) } as u32,
                    Ordering::Release,
                );
                r.avrcp_state.store(AVRCP_CONNECTED, Ordering::Release);
                VOLUME_KNOWN.store(false, Ordering::Release);
                let volume = r
                    .avrcp_volume
                    .load(Ordering::Acquire)
                    .min(avrcp::MAX_VOLUME as u32) as u8;
                let synced = core.avrcp.connected_for_volume_sync(volume);
                core.avrcp.offer_playback(super::playback::status(core));
                match synced {
                    Ok(()) => match core.avrcp.register_volume_notification(&mut core.avrcp_out) {
                        Ok(len) => send_avrcp(&core.avrcp_out[..len]),
                        Err(_) => ERR_AVRCP_STATE,
                    },
                    Err(_) => ERR_AVRCP_STATE,
                }
            }
            EVENT_DATA => {
                let total = unsafe { u16_at(packet, 0) } as usize;
                let offset = unsafe { u16_at(packet, 2) } as usize;
                let cid = unsafe { u16_at(packet, 4) };
                if r.avrcp_state.load(Ordering::Acquire) == AVRCP_DISCONNECTING {
                    return 0;
                }
                if r.avrcp_state.load(Ordering::Acquire) != AVRCP_CONNECTED
                    || cid != r.avrcp_cid.load(Ordering::Acquire) as u16
                    || total < offset
                {
                    return ERR_AVRCP_PACKET;
                }
                let input =
                    unsafe { core::slice::from_raw_parts(packet.add(4 + offset), total - offset) };
                let mut header = [0u8; 4];
                let header_len = input.len().min(header.len());
                header[..header_len].copy_from_slice(&input[..header_len]);
                r.avrcp_rx_header
                    .store(u32::from_le_bytes(header), Ordering::Release);
                r.avrcp_rx_length
                    .store(input.len() as u32, Ordering::Release);
                r.avrcp_packets_received.fetch_add(1, Ordering::Relaxed);
                match core.avrcp.receive(input, &mut core.avrcp_out) {
                    Ok(AvrcpEvent::Volume(volume)) => {
                        // Until now this was the volume from the last time.
                        let before = r.avrcp_volume.swap(volume as u32, Ordering::AcqRel) as u8;
                        volume_store::mark_target_pending(volume);
                        let first = !VOLUME_KNOWN.swap(true, Ordering::AcqRel);
                        let limit = GENTLE_VOLUME.max(before);
                        if first && volume > limit {
                            send_volume(core, limit)
                        } else if core.avrcp.state == avrcp::State::Ready {
                            match core.avrcp.register_volume_notification(&mut core.avrcp_out) {
                                Ok(len) => send_avrcp(&core.avrcp_out[..len]),
                                Err(_) => ERR_AVRCP_STATE,
                            }
                        } else {
                            0
                        }
                    }
                    Ok(AvrcpEvent::Reregister) => {
                        let volume = core.avrcp.volume;
                        r.avrcp_volume.store(volume as u32, Ordering::Release);
                        volume_store::mark_target_pending(volume);
                        match core.avrcp.register_volume_notification(&mut core.avrcp_out) {
                            Ok(len) => send_avrcp(&core.avrcp_out[..len]),
                            Err(_) => ERR_AVRCP_STATE,
                        }
                    }
                    Ok(AvrcpEvent::PeerVolume {
                        volume,
                        response_len,
                    }) => {
                        r.avrcp_volume.store(volume as u32, Ordering::Release);
                        volume_store::mark_target_pending(volume);
                        send_avrcp(&core.avrcp_out[..response_len])
                    }
                    Ok(AvrcpEvent::PeerControl {
                        control,
                        response_len,
                    }) => {
                        let sent = send_avrcp(&core.avrcp_out[..response_len]);
                        super::playback::remote(core, control);
                        sent
                    }
                    Ok(AvrcpEvent::PeerCommand(len)) => send_avrcp(&core.avrcp_out[..len]),
                    Ok(AvrcpEvent::None) => 0,
                    Err(avrcp::Error::Rejected) => {
                        // Absolute volume and notifications are optional peer
                        // features. Record refusal without tearing down AVCTP or
                        // affecting the independent A2DP media stream.
                        r.avrcp_error.store(ERR_AVRCP_REMOTE, Ordering::Release);
                        0
                    }
                    Err(_) => {
                        // A malformed control SDU is isolated to that SDU. Peers
                        // can legally continue other transactions on this channel.
                        r.avrcp_error.store(ERR_AVRCP_PACKET, Ordering::Release);
                        0
                    }
                }
            }
            EVENT_CHANNEL_STATUS_4 | EVENT_CHANNEL_STATUS_5 | EVENT_FLOW_STATUS => 0,
            EVENT_DISCONNECTION_COMPLETE => {
                let cid = unsafe { u16_at(packet, 0) };
                if cid != r.avrcp_cid.load(Ordering::Acquire) as u16 {
                    return ERR_AVRCP_STATE;
                }
                core.avrcp.disconnected();
                r.avrcp_cid.store(0, Ordering::Release);
                r.avrcp_mtu.store(0, Ordering::Release);
                r.avrcp_state.store(AVRCP_IDLE, Ordering::Release);
                if r.transport_state.load(Ordering::Acquire) == TRANSPORT_DISCONNECTING
                    && r.signaling_cid.load(Ordering::Acquire) > 0x3f
                {
                    match submit_signaling_disconnect() {
                        Ok(()) => 0,
                        Err(error) => error,
                    }
                } else {
                    0
                }
            }
            _ => ERR_AVRCP_STATE,
        })();
        if result != 0 {
            r.last_error.store(result, Ordering::Release);
            r.avrcp_error.store(result, Ordering::Release);
            r.avrcp_state.store(AVRCP_FAILED, Ordering::Release);
        }
        result
    };
    if try_with_core(dispatch).is_none() {
        return false;
    }
    unsafe { bt_free(argument) };
    true
}

/// Nobody should be startled by the first note: it is no louder than the last
/// time with these headphones, or than half their range if that is more.
const GENTLE_VOLUME: u8 = 0x3f;
static WANTED_VOLUME: AtomicU32 = AtomicU32::new(0);
/// The headphones have told their volume on the current control channel.
static VOLUME_KNOWN: AtomicBool = AtomicBool::new(false);

/// The headphones' own volume from 0 to 127, once they have told it.
pub fn headphone_volume() -> Option<u8> {
    let r = runtime();
    (r.avrcp_state.load(Ordering::Acquire) == AVRCP_CONNECTED
        && VOLUME_KNOWN.load(Ordering::Acquire))
    .then(|| {
        r.avrcp_volume
            .load(Ordering::Acquire)
            .min(u32::from(avrcp::MAX_VOLUME)) as u8
    })
}

/// Tells the headphones whether music plays, if they want to know.
/// Only from the Bluetooth owner: no other task may send.
pub fn tell_playback(core: &mut Core, status: avrcp::PlaybackStatus) {
    let r = runtime();
    if r.avrcp_state.load(Ordering::Acquire) != AVRCP_CONNECTED {
        return;
    }
    if let Ok(len @ 1..) = core.avrcp.playback_changed(status, &mut core.avrcp_out) {
        let error = send_avrcp(&core.avrcp_out[..len]);
        if error != 0 {
            r.avrcp_error.store(error, Ordering::Release);
        }
    }
}

/// Only from the Bluetooth owner: no other task may send.
fn send_volume(core: &mut Core, volume: u8) -> i32 {
    let r = runtime();
    r.avrcp_volume.store(volume as u32, Ordering::Release);
    volume_store::mark_target_pending(volume);
    if r.avrcp_state.load(Ordering::Acquire) != AVRCP_CONNECTED {
        return 0;
    }
    match core.avrcp.set_absolute_volume(volume, &mut core.avrcp_out) {
        Ok(len) => send_avrcp(&core.avrcp_out[..len]),
        Err(_) => ERR_AVRCP_STATE,
    }
}

extern "C" fn volume_work(
    _owner_valid: i32,
    _event: i32,
    _argument: *mut core::ffi::c_void,
) -> i32 {
    let volume = WANTED_VOLUME.load(Ordering::Acquire) as u8;
    match try_with_core(|core| send_volume(core, volume)) {
        Some(0) => {}
        Some(error) => runtime().avrcp_error.store(error, Ordering::Release),
        // The page holds the core right now; look again shortly.
        None => {
            let _ = queue_owned_callback(volume_work, VOLUME_EVENT, core::ptr::null_mut());
        }
    }
    0
}

extern "C" fn volume_cancel(
    _owner_valid: i32,
    _event: i32,
    _argument: *mut core::ffi::c_void,
) -> i32 {
    0
}

/// Asks the Bluetooth owner to change the headphones' volume, from any task.
pub fn request_volume(volume: u8) -> Result<(), i32> {
    let owner = unsafe { bt_l2cap_owner() };
    if owner.is_null() {
        return Err(ERR_STATE);
    }
    WANTED_VOLUME.store(u32::from(volume.min(avrcp::MAX_VOLUME)), Ordering::Release);
    unsafe {
        let _ = bt_queue_external(
            owner,
            volume_work,
            volume_cancel as *const () as *mut core::ffi::c_void,
            core::ptr::dangling_mut(),
            VOLUME_EVENT,
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Media channel
// ---------------------------------------------------------------------------

fn media_submit_connect() -> i32 {
    let r = runtime();
    if r.transport_state.load(Ordering::Acquire) != TRANSPORT_CONNECTED {
        return ERR_MEDIA_STATE;
    }
    if r.media_state
        .compare_exchange(
            MEDIA_IDLE,
            MEDIA_CONNECTING,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_err()
    {
        return ERR_MEDIA_STATE;
    }
    let request = unsafe { bt_alloc(CONNECT_REQUEST_SIZE as u32) } as *mut u8;
    if request.is_null() {
        r.media_state.store(MEDIA_IDLE, Ordering::Release);
        return ERR_MEDIA_ALLOC;
    }
    let Some(address) = target_load() else {
        unsafe { bt_free(request as *mut core::ffi::c_void) };
        r.media_state.store(MEDIA_IDLE, Ordering::Release);
        return ERR_MEDIA_STATE;
    };
    let media_generation = r.media_generation.fetch_add(1, Ordering::AcqRel) + 1;
    let callback = if media_generation & 1 == 0 {
        media_l2cap_callback_even
    } else {
        media_l2cap_callback_odd
    };
    unsafe {
        core::ptr::write_bytes(request, 0, CONNECT_REQUEST_SIZE);
        configure_avdtp_connect_request(request);
        core::ptr::write_unaligned(
            request.add(CONNECT_CALLBACK_OFFSET) as *mut u32,
            callback as *const () as usize as u32,
        );
        core::ptr::copy_nonoverlapping(address.as_ptr(), request.add(CONNECT_ADDRESS_OFFSET), 6);
    }
    r.media_cid.store(0, Ordering::Release);
    r.media_mtu.store(0, Ordering::Release);
    let queued = unsafe { bt_l2cap_connect(request as *mut core::ffi::c_void) };
    if queued == 0 {
        r.last_error.store(ERR_MEDIA_STATE, Ordering::Release);
        r.media_state.store(MEDIA_IDLE, Ordering::Release);
        return ERR_MEDIA_STATE;
    }
    0
}

/// The parity in the callback tells an old attempt's messages from the current one's.
fn media_message(event: u32, argument: *mut core::ffi::c_void, parity: u32) -> i32 {
    let generation = runtime().media_generation.load(Ordering::Acquire);
    if generation & 1 != parity {
        if !argument.is_null() {
            unsafe { bt_free(argument) };
        }
        return 0;
    }
    receive(Channel::Media(generation), event, argument)
}

extern "C" fn media_l2cap_callback_even(event: u32, argument: *mut core::ffi::c_void) -> i32 {
    media_message(event, argument, 0)
}

extern "C" fn media_l2cap_callback_odd(event: u32, argument: *mut core::ffi::c_void) -> i32 {
    media_message(event, argument, 1)
}

fn media_event(event: u32, argument: *mut core::ffi::c_void, generation: u32) -> bool {
    let r = runtime();
    if r.media_generation.load(Ordering::Acquire) != generation {
        unsafe { bt_free(argument) };
        return true;
    }
    let dispatch = |core: &mut Core| {
        let packet = argument as *const u8;
        let media_state = r.media_state.load(Ordering::Acquire);
        let result = (|| match event {
            EVENT_CONNECTION_CONFIRM => {
                let cid = unsafe { u16_at(packet, 0) };
                if media_state != MEDIA_CONNECTING || cid <= 0x3f {
                    return ERR_MEDIA_STATE;
                }
                r.media_cid.store(cid as u32, Ordering::Release);
                0
            }
            EVENT_CONNECTION_COMPLETE => {
                let cid = unsafe { u16_at(packet, EVENT_COMPLETE_CID_OFFSET) };
                if cid != r.media_cid.load(Ordering::Acquire) as u16
                    || (media_state != MEDIA_CONNECTING && media_state != MEDIA_DISCONNECTING)
                {
                    return ERR_MEDIA_STATE;
                }
                if media_state == MEDIA_CONNECTING {
                    let mtu = unsafe { u16_at(packet, EVENT_COMPLETE_MTU_OFFSET) };
                    r.media_mtu.store(mtu as u32, Ordering::Release);
                    r.media_tx_outstanding.store(0, Ordering::Release);
                    r.media_state.store(MEDIA_CONNECTED, Ordering::Release);
                    core.source.media_connected = true;
                    let start_pending = r
                        .media_flags
                        .fetch_and(!MEDIA_FLAG_START_WHEN_CONNECTED, Ordering::AcqRel)
                        & MEDIA_FLAG_START_WHEN_CONNECTED
                        != 0;
                    if start_pending {
                        match core.source.state {
                            SourceState::Open => {
                                if let Err(error) =
                                    submit_start(&mut core.source, &mut core.signaling_out)
                                {
                                    return error;
                                }
                            }
                            SourceState::Streaming => {
                                r.media_state.store(MEDIA_STARTING, Ordering::Release);
                                let result =
                                    audio_stream::begin(core, input::buffer().generation());
                                if result != 0 {
                                    return result;
                                }
                                core.controller.model.stream = StreamState::Streaming;
                                core.controller.model.touch();
                            }
                            _ => return ERR_MEDIA_STATE,
                        }
                    } else if core.source.state == SourceState::Open {
                        core.controller.stream_ready();
                        super::playback::ready(core);
                    }
                }
                0
            }
            EVENT_CHANNEL_STATUS_4 | EVENT_CHANNEL_STATUS_5 | EVENT_DATA => 0,
            EVENT_FLOW_STATUS => {
                // The channel, the link, how many packets (0x0c3c17f8 in the firmware).
                chip_took_one(unsafe { u16_at(packet, 2) });
                release_media_flow_credit();
                audio_stream::media_flow_credit();
                0
            }
            EVENT_DISCONNECTION_COMPLETE => {
                let cid = unsafe { u16_at(packet, 0) };
                let reason = unsafe { u16_at(packet, 2) };
                if cid != r.media_cid.load(Ordering::Acquire) as u16 {
                    return ERR_MEDIA_STATE;
                }
                // The Band 10 gives a reason even when the listener hung up.
                let ours = media_state == MEDIA_DISCONNECTING
                    || r.transport_state.load(Ordering::Acquire) == TRANSPORT_DISCONNECTING;
                let playing = matches!(media_state, MEDIA_STARTING | MEDIA_STREAMING);
                forget_media_flags();
                audio_stream::transport_lost();
                core.source.media_connected = false;
                if !ours {
                    super::playback::cut_off(core);
                    // Without its channel the stream is gone; Play sets it up again.
                    core.source.stream_lost();
                    core.controller.model.stream = StreamState::Idle;
                    core.controller.model.touch();
                }
                r.media_cid.store(0, Ordering::Release);
                r.media_mtu.store(0, Ordering::Release);
                r.media_tx_outstanding.store(0, Ordering::Release);
                r.last_error.store(
                    if reason == 0 || ours || !playing {
                        0
                    } else {
                        ERR_MEDIA_REMOTE
                    },
                    Ordering::Release,
                );
                r.media_state.store(MEDIA_IDLE, Ordering::Release);
                if r.transport_state.load(Ordering::Acquire) == TRANSPORT_DISCONNECTING
                    && r.signaling_cid.load(Ordering::Acquire) > 0x3f
                    && let Err(error) = continue_control_disconnect()
                {
                    return error;
                }
                0
            }
            _ => ERR_MEDIA_STATE,
        })();
        if result != 0 {
            r.last_error.store(result, Ordering::Release);
            r.media_state.store(MEDIA_FAILED, Ordering::Release);
            core.source.media_connected = false;
        }
        result
    };
    // Blocking here could stop the lower-priority task that holds the core.
    if try_with_core(dispatch).is_none() {
        return false;
    }
    unsafe { bt_free(argument) };
    true
}

fn media_disconnect() -> Result<(), i32> {
    let r = runtime();
    if r.media_cid.load(Ordering::Acquire) <= 0x3f
        || r.media_state.load(Ordering::Acquire) == MEDIA_DISCONNECTING
    {
        return Err(ERR_MEDIA_STATE);
    }
    let request = unsafe { bt_alloc(4) } as *mut DisconnectRequest;
    if request.is_null() {
        return Err(ERR_MEDIA_ALLOC);
    }
    forget_media_flags();
    audio_stream::cancel_timer();
    unsafe {
        (*request).private_cid = r.media_cid.load(Ordering::Acquire) as u16;
        (*request).caller_tag = 0;
    }
    r.media_state.store(MEDIA_DISCONNECTING, Ordering::Release);
    unsafe { bt_l2cap_disconnect(request) };
    Ok(())
}

/// Nothing waits for the headphones' answer any more.
fn forget_media_flags() {
    runtime().media_flags.store(0, Ordering::Release);
}

// ---------------------------------------------------------------------------
// External audio stream
// ---------------------------------------------------------------------------

/// The headphones have agreed on a stream, whether it plays or not.
pub fn stream_is_set_up(core: &Core) -> bool {
    matches!(
        core.source.state,
        SourceState::Open
            | SourceState::Starting
            | SourceState::Streaming
            | SourceState::Suspending
    )
}

pub fn start_audio(core: &mut Core, generation: u32) -> Result<(), i32> {
    let r = runtime();
    if input::buffer().generation() != generation {
        return Err(ERR_MEDIA_STATE);
    }
    if core.source.state == SourceState::Streaming && audio_stream::went_quiet() {
        if PAUSE_TRIED.load(Ordering::Acquire) {
            // They cannot be paused. No more can be done than to go on as if they had
            // just been started.
            audio_stream::stream_started();
        } else {
            // It cannot simply go on: the headphones would stay silent.
            pause_quiet_stream(core);
        }
    }
    let source_state = core.source.state;
    if source_state != SourceState::Suspending {
        PAUSE_TRIED.store(false, Ordering::Release);
    }
    if source_state == SourceState::Open
        && let Some(left) = rest_left()
    {
        PAUSE_ROUND.fetch_add(1, Ordering::AcqRel);
        if look_at_pause(left) {
            r.media_flags.fetch_or(
                MEDIA_FLAG_SONG | MEDIA_FLAG_START_WHEN_CONNECTED,
                Ordering::AcqRel,
            );
            return Ok(());
        }
    }
    match source_state {
        SourceState::Open | SourceState::Streaming => {}
        SourceState::Suspending => {
            // Starts once the headphones have answered the pause.
            r.media_flags.fetch_or(
                MEDIA_FLAG_SONG | MEDIA_FLAG_START_WHEN_CONNECTED,
                Ordering::AcqRel,
            );
            return Ok(());
        }
        SourceState::Idle => return reopen_stream(core),
        SourceState::Starting => {
            // The answer to START is on its way; it starts this song then.
            r.media_flags.fetch_or(MEDIA_FLAG_SONG, Ordering::AcqRel);
            r.media_flags
                .fetch_and(!MEDIA_FLAG_CANCELLED, Ordering::AcqRel);
            return Ok(());
        }
        SourceState::Discovering
        | SourceState::ReadingCapabilities
        | SourceState::Configuring
        | SourceState::Opening => {
            r.media_flags.fetch_or(
                MEDIA_FLAG_SONG | MEDIA_FLAG_START_WHEN_CONNECTED,
                Ordering::AcqRel,
            );
            return Ok(());
        }
        SourceState::Failed => return Err(ERR_MEDIA_STATE),
    }
    PAUSE_ROUND.fetch_add(1, Ordering::AcqRel);
    r.media_flags.fetch_or(MEDIA_FLAG_SONG, Ordering::AcqRel);
    match r.media_state.load(Ordering::Acquire) {
        MEDIA_CONNECTED | MEDIA_COMPLETE if source_state == SourceState::Open => {
            submit_start(&mut core.source, &mut core.signaling_out)
        }
        MEDIA_CONNECTED | MEDIA_COMPLETE | MEDIA_STREAMING
            if source_state == SourceState::Streaming =>
        {
            r.media_state.store(MEDIA_STREAMING, Ordering::Release);
            let result = audio_stream::begin(core, generation);
            if result == 0 {
                core.controller.model.stream = StreamState::Streaming;
                core.controller.model.touch();
                Ok(())
            } else {
                Err(result)
            }
        }
        MEDIA_IDLE => {
            r.media_flags
                .fetch_or(MEDIA_FLAG_START_WHEN_CONNECTED, Ordering::AcqRel);
            let result = media_submit_connect();
            if result != 0 {
                r.media_flags.fetch_and(
                    !(MEDIA_FLAG_START_WHEN_CONNECTED | MEDIA_FLAG_SONG),
                    Ordering::AcqRel,
                );
                return Err(result);
            }
            Ok(())
        }
        MEDIA_CONNECTING | MEDIA_STARTING => {
            r.media_flags
                .fetch_or(MEDIA_FLAG_START_WHEN_CONNECTED, Ordering::AcqRel);
            Ok(())
        }
        _ => {
            r.media_flags.fetch_and(!MEDIA_FLAG_SONG, Ordering::AcqRel);
            Err(ERR_MEDIA_STATE)
        }
    }
}

/// Pauses a stream that has carried no music for too long. It is started again as soon
/// as a song asks for it.
fn pause_quiet_stream(core: &mut Core) {
    RESTARTS.fetch_add(1, Ordering::AcqRel);
    silence(core);
}

/// Pauses such a stream and starts it again, for the song that is open.
pub fn start_anew(core: &mut Core) -> Result<(), i32> {
    pause_quiet_stream(core);
    core.controller.model.stream = StreamState::Starting;
    start_audio(core, input::buffer().generation())
}

/// Pauses the stream, and the headphones throw away what they still hold. The song that comes
/// next starts it again.
pub fn silence(core: &mut Core) {
    if core.source.state == SourceState::Streaming {
        audio_stream::hushed();
        PAUSE_TRIED.store(true, Ordering::Release);
        complete_audio(core, false);
    }
}

/// The same, so that a jump can be heard at once. Headphones that never answer a pause play on.
pub fn hush(core: &mut Core) {
    if !PAUSE_USELESS.load(Ordering::Acquire) {
        silence(core);
    }
}

/// Ends a song. `drain` lets the headphones play what they still hold first.
pub fn complete_audio(core: &mut Core, drain: bool) {
    let r = runtime();
    audio_stream::cancel_timer();
    r.media_flags.fetch_and(
        !(MEDIA_FLAG_SONG | MEDIA_FLAG_START_WHEN_CONNECTED),
        Ordering::AcqRel,
    );
    match core.source.state {
        SourceState::Streaming => {
            end_song(core);
            if drain {
                look_at_pause(DRAIN_MS + audio_stream::ahead_ms());
            } else {
                pause_step(core);
            }
        }
        SourceState::Starting => {
            r.media_flags
                .fetch_or(MEDIA_FLAG_CANCELLED, Ordering::AcqRel);
        }
        _ => {}
    }
}

pub fn audio_failed(_generation: u32) {
    let r = runtime();
    audio_stream::cancel_timer();
    r.media_flags.fetch_and(
        !(MEDIA_FLAG_SONG | MEDIA_FLAG_START_WHEN_CONNECTED),
        Ordering::AcqRel,
    );
    if matches!(
        r.media_state.load(Ordering::Acquire),
        MEDIA_STARTING | MEDIA_STREAMING
    ) {
        r.media_state.store(MEDIA_COMPLETE, Ordering::Release);
    }
    PAUSE_ROUND.fetch_add(1, Ordering::AcqRel);
    look_at_pause(1);
    let _ = try_with_core(|core| {
        if core.source.state == SourceState::Open || core.source.state == SourceState::Streaming {
            core.controller.model.stream = StreamState::Open;
            core.controller.model.touch();
        }
        super::playback::failed(core, r.last_error.load(Ordering::Acquire));
    });
}

fn submit_start(source: &mut avdtp::Source, out: &mut [u8]) -> Result<(), i32> {
    let r = runtime();
    let media_state = r.media_state.load(Ordering::Acquire);
    if (media_state != MEDIA_CONNECTED && media_state != MEDIA_COMPLETE)
        || r.media_cid.load(Ordering::Acquire) <= 0x3f
    {
        return Err(ERR_MEDIA_STATE);
    }
    let len = source.start(out).map_err(|_| ERR_MEDIA_STATE)?;
    if len == 0 {
        return Err(ERR_MEDIA_STATE);
    }
    r.media_state.store(MEDIA_STARTING, Ordering::Release);
    let send = send_signaling(&out[..len]);
    if send != 0 {
        r.media_state.store(MEDIA_FAILED, Ordering::Release);
        r.last_error.store(send, Ordering::Release);
        return Err(send);
    }
    Ok(())
}
