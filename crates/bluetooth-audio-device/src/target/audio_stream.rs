//! Bluetooth-owner MP3 -> PCM -> SBC -> RTP streaming pipeline.

use core::{
    ffi::c_void,
    mem::{MaybeUninit, size_of},
    sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering},
};

use band10_firmware::*;
use canopus_bluetooth_audio_core::{
    audio_input::{STATE_BUFFERING, STATE_DRAINING, STATE_PLAYING},
    media::{
        FRAME_SAMPLES, MAX_FRAMES_PER_PACKET, Pace, PacketClock, SAMPLE_RATE, StreamPacketizer,
    },
    mp3::{MIN_DECODE_INPUT, Mp3ByteStream, StreamProgress},
};

use super::{
    input::{self, Buffer},
    runtime::{
        Core, ERR_AUDIO_CODEC, ERR_AUDIO_DECODE, ERR_AUDIO_QUEUE, ERR_MEDIA_ALLOC, ERR_MEDIA_STATE,
        ERRNO_EBUSY, MEDIA_COMPLETE, MEDIA_STREAMING, runtime,
    },
    sbc_encoder::SbcEncoder,
    transport,
};

const AUDIO_TIMER_EVENT: u8 = 10;
const AUDIO_TIMER_TAG: &[u8] = b"A2DPA\0";
const WAKE_EVENT: u8 = 2;
const INGEST_CHUNK: usize = 512;
/// What the stream wants to have of a song before it starts.
pub const PREBUFFER: usize = MIN_DECODE_INPUT;
/// With less of the song than this it takes in more, and then so much.
const REFILL_LOW_WATER: usize = MIN_DECODE_INPUT;
const REFILL_TARGET: usize = 4 * 1024;
/// Packets one pump may send when the stream is behind real time. The flow window
/// (`MAX_MEDIA_TX_OUTSTANDING`) usually stops a catch-up sooner; this bounds the decode and
/// encode work one callback does on the Bluetooth owner thread.
const MAX_PACKETS_PER_PUMP: usize = 3;
/// A small, bounded runway of actual music in the sink. Startup silence can already have played
/// out while the stream was being prepared; a just-in-time music pacer has no margin after that.
/// The player's listener can have more, see `rate::reserve_ms`.
const MUSIC_LEAD_MS: u32 = 80;
const MAX_DECODED_PCM_FRAMES: usize = 1152;
const PCM_FRAME_CAPACITY: usize =
    MAX_DECODED_PCM_FRAMES + MAX_FRAMES_PER_PACKET as usize * FRAME_SAMPLES as usize - 1;
const PCM_SAMPLES: usize = 2 * PCM_FRAME_CAPACITY;
const SILENCE_PCM: [i16; 256] = [0; 256];

#[repr(C)]
struct TimerToken {
    runtime_generation: u32,
    audio_generation: u32,
    timer_generation: u32,
    handle: AtomicU32,
}

struct Pipeline {
    stream: Mp3ByteStream,
    pcm: [i16; PCM_SAMPLES],
    pcm_frames: usize,
    pcm_offset: usize,
    ingest: [u8; INGEST_CHUNK],
    encoder: MaybeUninit<SbcEncoder>,
    encoder_ready: bool,
    packetizer: MaybeUninit<StreamPacketizer>,
    packetizer_ready: bool,
    /// `packetizer` has been written; its counters stay valid between songs.
    numbered: bool,
    session_generation: u32,
    marker: bool,
    clock: PacketClock,
    startup_packets_remaining: u8,
    startup_complete: bool,
}

static PIPELINE: AtomicUsize = AtomicUsize::new(0);
static WAKE_QUEUED: AtomicBool = AtomicBool::new(false);
/// The armed audio timer is only the flow-stall fallback, which a returned
/// credit replaces with an immediate pump.
static FLOW_WAIT_TIMER: AtomicBool = AtomicBool::new(false);
static WAKE_RUNTIME_GENERATION: AtomicU32 = AtomicU32::new(0);
static WAKE_AUDIO_GENERATION: AtomicU32 = AtomicU32::new(0);
/// The player's song has not come to its end yet.
static SONG_GOES_ON: AtomicBool = AtomicBool::new(false);
/// The decoder ran out of bytes before the song's end.
static SONG_IS_LATE: AtomicBool = AtomicBool::new(false);
/// A song has the input buffer.
static SONG_HAS_INPUT: AtomicBool = AtomicBool::new(false);
static PACING_LAG_MS: AtomicU32 = AtomicU32::new(0);
/// How often the headphones ran out of sound, because the radio or the song file stalled.
static GAPS: AtomicU32 = AtomicU32::new(0);
/// Samples of the song, for each ear, that were sent since it was opened.
static SAMPLES_SENT: AtomicU32 = AtomicU32::new(0);
static LAST_PACKET_MS: AtomicU32 = AtomicU32::new(0);
/// How much music the headphones had been sent ahead of time, right after the last packet. Below
/// 0: they should have got more by then.
static AHEAD_MS: AtomicI32 = AtomicI32::new(0);
/// How often they have begun anew with nothing.
static EMPTIED: AtomicU32 = AtomicU32::new(0);
/// How much of the reserve they hold, so without the packets that are still on this side of the
/// radio, when the last packet was due.
static RESERVE_MS: AtomicU32 = AtomicU32::new(0);
/// The least of it since it was full, and whether it was. `u32::MAX`: never yet.
static LOWEST_RESERVE_MS: AtomicU32 = AtomicU32::new(u32::MAX);
static RESERVE_WAS_FULL: AtomicBool = AtomicBool::new(false);
/// What [`falls_behind`] found the last time.
static READY_BEFORE_MS: AtomicU32 = AtomicU32::new(0);
/// How long the last packet sounds.
static PACKET_MS: AtomicU32 = AtomicU32::new(0);
/// The headphones have just started the stream and hold no sound yet.
static STREAM_FRESH: AtomicBool = AtomicBool::new(true);
/// How often the stream was started anew for this song without any music since. A radio
/// may need long after every start; without an end the song would never begin.
static ANEW: AtomicU32 = AtomicU32::new(0);
const ANEW_MAX: u32 = 3;

/// Call when the headphones have accepted START.
pub fn stream_started() {
    STREAM_FRESH.store(true, Ordering::Release);
    LAST_PACKET_MS.store(monotonic_ms().unwrap_or(0), Ordering::Release);
    nothing_ahead();
    transport::air_anew();
}

/// The headphones hold no music any more, or throw it away.
fn nothing_ahead() {
    {
        EMPTIED.fetch_add(1, Ordering::AcqRel);
        AHEAD_MS.store(0, Ordering::Release);
        RESERVE_MS.store(0, Ordering::Release);
        RESERVE_WAS_FULL.store(false, Ordering::Release);
    }
}

/// They are being silenced for another song.
pub fn hushed() {
    nothing_ahead();
}

/// How much music the headphones have been sent that they cannot have played yet. The silence
/// from the start of the stream, which they hold back all the time, is not in it.
pub fn ahead_ms() -> u32 {
    left_ms(0)
}

fn left_ms(delay_ms: u32) -> u32 {
    let since = monotonic_ms().map_or(0, |now| {
        now.wrapping_sub(LAST_PACKET_MS.load(Ordering::Acquire))
    });
    let held = i64::from(AHEAD_MS.load(Ordering::Acquire)) + i64::from(delay_ms);
    (held - i64::from(since)).max(0) as u32
}

/// Changes whenever the headphones have thrown away what they held.
pub fn times_emptied() -> u32 {
    EMPTIED.load(Ordering::Acquire)
}

/// How much of everything that was sent has not been heard yet, by headphones that hold back
/// `delay_ms` all the time. From any task.
pub fn unheard_ms(delay_ms: u32) -> u32 {
    left_ms(delay_ms).max(transport::packets_waiting() * PACKET_MS.load(Ordering::Acquire))
}

/// The same without what has not left for them yet, also while nothing is due.
pub fn ready_ms() -> u32 {
    let waiting = transport::packets_here() * PACKET_MS.load(Ordering::Acquire);
    ahead_ms().saturating_sub(waiting)
}

/// The radio carries less than the music needs: the headphones have next to nothing left, or the
/// reserve shrinks. Headphones that are full make it wait, too, but then the reserve stays, up to
/// the few packets that the chip reports at once. Once a second, right after a packet, with what
/// the headphones hold back all the time.
pub fn falls_behind(delay_ms: u32) -> bool {
    let waiting = transport::packets_here() * PACKET_MS.load(Ordering::Acquire);
    let left = left_ms(delay_ms).saturating_sub(waiting);
    let ready = ready_ms();
    let before = READY_BEFORE_MS.swap(ready, Ordering::AcqRel);
    let shrinks = ready < 500 && ready + 100 < before;
    !transport::media_flow_available() && (left < 40 || shrinks)
}

/// How long the headphones can do without a packet and still be listening.
fn patience_ms() -> u32 {
    let ahead = AHEAD_MS.load(Ordering::Acquire).max(0) as u32;
    (PacketClock::CATCH_UP_LIMIT_MS + ahead).min(PacketClock::ASLEEP_MS)
}

/// Notes how much is in the headphones, whenever a packet is due.
fn note_reserve(ahead_ms: u32, packet_ms: u32) {
    let reserve = ahead_ms.saturating_sub(transport::packets_here() * packet_ms);
    PACKET_MS.store(packet_ms, Ordering::Release);
    RESERVE_MS.store(reserve, Ordering::Release);
    // Within a few packets of what it should be.
    if reserve + 4 * packet_ms >= super::rate::reserve_ms() {
        RESERVE_WAS_FULL.store(true, Ordering::Release);
    }
    if RESERVE_WAS_FULL.load(Ordering::Acquire) {
        LOWEST_RESERVE_MS.fetch_min(reserve, Ordering::AcqRel);
    }
}

/// How much music the headphones hold ready now, and the least of it since it was full for the
/// first time.
pub fn reserve() -> (u32, Option<u32>) {
    let lowest = LOWEST_RESERVE_MS.load(Ordering::Acquire);
    (
        RESERVE_MS.load(Ordering::Acquire),
        (lowest != u32::MAX).then_some(lowest),
    )
}

/// How far the reserve has sunk at most. The little ups and downs do not count.
pub fn deepest_dip_ms() -> u32 {
    let lowest = reserve().1.unwrap_or(u32::MAX);
    let dip = super::rate::reserve_ms().saturating_sub(lowest);
    if dip < 100 { 0 } else { dip }
}

/// The listener chose another size, or there are other headphones.
pub fn forget_reserve() {
    LOWEST_RESERVE_MS.store(u32::MAX, Ordering::Release);
    RESERVE_WAS_FULL.store(false, Ordering::Release);
}

/// The headphones are still playing what came before: the next song simply goes
/// on, because more silence up front would pile up as delay in them. Otherwise they
/// wait for the first packet from now on.
fn stream_is_running() -> bool {
    let now = monotonic_ms();
    if STREAM_FRESH.swap(false, Ordering::AcqRel) {
        LAST_PACKET_MS.store(now.unwrap_or(0), Ordering::Release);
        return false;
    }
    now.is_some_and(|now| now.wrapping_sub(LAST_PACKET_MS.load(Ordering::Acquire)) < patience_ms())
}

/// The stream runs, but has carried no music for so long that the headphones may
/// have stopped listening.
pub fn went_quiet() -> bool {
    !STREAM_FRESH.load(Ordering::Acquire)
        && (transport::may_be_asleep()
            || monotonic_ms().is_some_and(|now| {
                now.wrapping_sub(LAST_PACKET_MS.load(Ordering::Acquire)) >= patience_ms()
            }))
}

/// Whether the headphones got anything within this time, be it music or the silence that
/// goes ahead of it.
pub fn sent_within(ms: u32) -> bool {
    monotonic_ms().is_some_and(|now| now.wrapping_sub(LAST_PACKET_MS.load(Ordering::Acquire)) < ms)
}

pub fn gaps() -> u32 {
    GAPS.load(Ordering::Acquire)
}

/// The player keeps both numbers for as long as the headphones stay connected;
/// otherwise nobody could read them before the next song starts.
pub fn forget_trouble() {
    GAPS.store(0, Ordering::Release);
    PACING_LAG_MS.store(0, Ordering::Release);
    forget_reserve();
}

/// Longest the pacer has been behind real time.
pub fn diagnostic_pacing_lag_ms() -> u32 {
    PACING_LAG_MS.load(Ordering::Acquire)
}

pub fn monotonic_ms() -> Option<u32> {
    let mut value = stock_timespec_t {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let result = unsafe { clock_gettime(1, core::ptr::addr_of_mut!(value).cast_const()) };
    if result != 0 || value.tv_sec < 0 || !(0..1_000_000_000).contains(&value.tv_nsec) {
        return None;
    }
    Some((value.tv_sec as u64 * 1_000 + value.tv_nsec as u64 / 1_000_000) as u32)
}

fn pipeline() -> Option<&'static mut Pipeline> {
    let pointer = PIPELINE.load(Ordering::Acquire) as *mut Pipeline;
    if pointer.is_null() {
        None
    } else {
        // SAFETY: all callers hold the module Core lock, which is also the sole
        // synchronization domain for this owner-thread pipeline.
        Some(unsafe { &mut *pointer })
    }
}

fn allocate_pipeline() -> Result<(&'static mut Pipeline, bool), i32> {
    if let Some(existing) = pipeline() {
        return Ok((existing, false));
    }
    let allocation = unsafe { bt_alloc(size_of::<Pipeline>() as u32) } as *mut Pipeline;
    if allocation.is_null() {
        return Err(ERR_MEDIA_ALLOC);
    }
    // SAFETY: initialize every field in-place. Avoid zeroing the complete large
    // aggregate before initializing its decoder/input/PCM workspaces again: on
    // the device that redundant memory pass was visible in playback startup.
    unsafe {
        Mp3ByteStream::initialize_at(core::ptr::addr_of_mut!((*allocation).stream));
        core::ptr::addr_of_mut!((*allocation).pcm)
            .cast::<i16>()
            .write_bytes(0, PCM_SAMPLES);
        core::ptr::addr_of_mut!((*allocation).pcm_frames).write(0);
        core::ptr::addr_of_mut!((*allocation).pcm_offset).write(0);
        core::ptr::addr_of_mut!((*allocation).ingest)
            .cast::<u8>()
            .write_bytes(0, INGEST_CHUNK);
        core::ptr::addr_of_mut!((*allocation).encoder).write(MaybeUninit::uninit());
        core::ptr::addr_of_mut!((*allocation).encoder_ready).write(false);
        core::ptr::addr_of_mut!((*allocation).packetizer).write(MaybeUninit::uninit());
        core::ptr::addr_of_mut!((*allocation).packetizer_ready).write(false);
        core::ptr::addr_of_mut!((*allocation).numbered).write(false);
        core::ptr::addr_of_mut!((*allocation).session_generation).write(0);
        core::ptr::addr_of_mut!((*allocation).marker).write(true);
        core::ptr::addr_of_mut!((*allocation).clock)
            .write(PacketClock::with_lead(MUSIC_LEAD_MS).that_restarts());
        core::ptr::addr_of_mut!((*allocation).startup_packets_remaining).write(0);
        core::ptr::addr_of_mut!((*allocation).startup_complete).write(false);
    }
    match PIPELINE.compare_exchange(0, allocation as usize, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => Ok((unsafe { &mut *allocation }, true)),
        Err(existing) => {
            unsafe { bt_free(allocation.cast()) };
            Ok((unsafe { &mut *(existing as *mut Pipeline) }, false))
        }
    }
}

/// Allocates and initializes the large MP3 workspace before the user starts a
/// stream. The caller holds `CORE_LOCK`, matching every pipeline user.
pub fn preallocate_pipeline() -> Result<(), i32> {
    allocate_pipeline().map(|_| ())
}

impl Pipeline {
    fn begin(
        &mut self,
        generation: u32,
        mtu: u16,
        bitpool: u8,
        joint: bool,
        reported_delay_100us: u16,
        fresh: bool,
        running: bool,
    ) -> Result<(), i32> {
        if !fresh {
            self.stream.reset();
        }
        self.pcm_frames = 0;
        self.pcm_offset = 0;
        if self.encoder_ready {
            // SAFETY: encoder_ready tracks initialization of this field.
            unsafe { self.encoder.assume_init_drop() };
            self.encoder_ready = false;
        }
        let encoder = SbcEncoder::new(bitpool, joint)?;
        self.encoder.write(encoder);
        self.encoder_ready = true;
        let mut packetizer =
            StreamPacketizer::new(mtu, bitpool, joint).map_err(|_| ERR_AUDIO_CODEC)?;
        let startup_packets = packetizer.startup_packets(reported_delay_100us);
        let store_ms = u32::from(startup_packets) * packet_ms(&packetizer);
        if self.numbered {
            // Headphones throw away packets that look older than the last one,
            // so the numbers go on from song to song.
            // SAFETY: numbered is only set after this field was written.
            let last = unsafe { self.packetizer.assume_init_ref() };
            packetizer.sequence = last.sequence;
            packetizer.timestamp = last.timestamp;
        }
        self.packetizer.write(packetizer);
        self.packetizer_ready = true;
        self.numbered = true;
        self.session_generation = generation;
        self.marker = true;
        if !running {
            self.clock.reset();
            self.clock.set_store(store_ms);
        }
        self.startup_packets_remaining = if running { 0 } else { startup_packets };
        self.startup_complete = running;
        Ok(())
    }

    /// The quality that is wanted now, from the next packet on. Nothing else changes: the song
    /// stays open, and what the headphones hold comes first.
    fn follow_quality(&mut self, mtu: u16, bitpool: u8, joint: bool) {
        if !self.encoder_ready {
            return;
        }
        if let Ok(last) = self.packetizer()
            && last.bitpool != bitpool
            && let Ok(mut packetizer) = StreamPacketizer::new(mtu, bitpool, joint)
        {
            packetizer.sequence = last.sequence;
            packetizer.timestamp = last.timestamp;
            *last = packetizer;
            // SAFETY: encoder_ready tracks initialization of this field.
            unsafe { self.encoder.assume_init_mut() }.set_bitpool(bitpool);
        }
    }

    fn reset(&mut self, generation: u32, fresh: bool) {
        if !fresh {
            self.stream.reset();
        }
        self.pcm_frames = 0;
        self.pcm_offset = 0;
        self.packetizer_ready = false;
        self.session_generation = generation;
        self.marker = true;
        self.clock.reset();
        self.startup_packets_remaining = 0;
        self.startup_complete = false;
    }

    fn ready_for(&self, generation: u32) -> bool {
        self.session_generation == generation && self.encoder_ready && self.packetizer_ready
    }

    fn packetizer(&mut self) -> Result<&mut StreamPacketizer, i32> {
        if !self.packetizer_ready {
            return Err(ERR_MEDIA_STATE);
        }
        // SAFETY: packetizer_ready tracks initialization of this field.
        Ok(unsafe { self.packetizer.assume_init_mut() })
    }

    fn encoder(&mut self) -> Result<&mut SbcEncoder, i32> {
        if !self.encoder_ready {
            return Err(ERR_AUDIO_CODEC);
        }
        // SAFETY: encoder_ready tracks initialization of this field.
        Ok(unsafe { self.encoder.assume_init_mut() })
    }
}

pub fn media_flow_credit() {
    let generation = input::buffer().generation();
    if runtime().media_state.load(Ordering::Acquire) == MEDIA_STREAMING {
        WAKE_RUNTIME_GENERATION.store(runtime().generation, Ordering::Release);
        WAKE_AUDIO_GENERATION.store(generation, Ordering::Release);
        let _ = schedule_wake();
    }
}

pub fn schedule_wake() -> Result<(), i32> {
    let r = runtime();
    // Refresh the generation even when a wake is already queued. Otherwise a
    // write after STOP/FLUSH can be hidden behind stale queued work: the stale
    // callback clears WAKE_QUEUED and exits, leaving the new ring data asleep.
    WAKE_RUNTIME_GENERATION.store(r.generation, Ordering::Release);
    WAKE_AUDIO_GENERATION.store(input::buffer().generation(), Ordering::Release);
    if WAKE_QUEUED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Ok(());
    }
    let owner = unsafe { bt_l2cap_owner() };
    if owner.is_null() {
        WAKE_QUEUED.store(false, Ordering::Release);
        return Err(ERR_AUDIO_QUEUE);
    }
    unsafe {
        let _ = bt_queue_external(
            owner,
            audio_wake_work,
            audio_wake_cancel as *const () as *mut c_void,
            core::ptr::dangling_mut::<c_void>(),
            WAKE_EVENT,
        );
    }
    Ok(())
}

/// Plays the song that lies ready in the player's memory, in place of the one that
/// plays now. Only from the Bluetooth owner.
#[inline(never)] // The PC tests look out for it.
pub fn play(core: &mut Core) -> i32 {
    cancel_timer();
    release_input();
    if let Err(error) = own_input() {
        return error;
    }
    SONG_GOES_ON.store(true, Ordering::Release);
    SONG_IS_LATE.store(false, Ordering::Release);
    ANEW.store(0, Ordering::Release);
    let result = prepare_song(core);
    if result != 0 {
        release_input();
    }
    result
}

/// Silence now. Only from the Bluetooth owner.
pub fn halt(core: &mut Core) {
    stop(core, false);
}

/// The same from another task. Only the Bluetooth owner may send, so it asks the
/// headphones for the pause a moment later, if the stream still runs then.
pub fn halt_later(core: &mut Core) {
    stop(core, true);
}

/// Nothing more comes, but the headphones play what they have to its end. Only from the
/// Bluetooth owner.
pub fn run_out(core: &mut Core) {
    end(core, true);
}

fn stop(core: &mut Core, later: bool) {
    // They need not play the rest.
    nothing_ahead();
    end(core, later);
}

fn end(core: &mut Core, later: bool) {
    cancel_timer();
    if let Some(pipeline) = pipeline() {
        pipeline.reset(input::buffer().generation(), false);
    }
    transport::complete_audio(core, later);
    release_input();
}

/// How much of the song has left for the headphones, in milliseconds.
pub fn sent_ms() -> u32 {
    (u64::from(SAMPLES_SENT.load(Ordering::Acquire)) * 10 / 441) as u32
}

/// The same, and counts from 0 again.
pub fn take_sent_ms() -> u32 {
    let sent = sent_ms();
    SAMPLES_SENT.store(0, Ordering::Release);
    sent
}

fn own_input() -> Result<(), i32> {
    input::buffer().open().map_err(|error| error.errno())?;
    SONG_HAS_INPUT.store(true, Ordering::Release);
    SAMPLES_SENT.store(0, Ordering::Release);
    Ok(())
}

/// The next bytes of the song: how many, 0 at its end, an error below 0, or
/// `LATER` if they are not in memory yet.
fn read_song(core: &mut Core, to: &mut [u8]) -> i32 {
    super::playback::read_song(core, to)
}

/// Whether the song may have more bytes.
fn song_goes_on() -> bool {
    SONG_GOES_ON.load(Ordering::Acquire)
}

fn release_input() {
    SONG_GOES_ON.store(false, Ordering::Release);
    if SONG_HAS_INPUT.swap(false, Ordering::AcqRel) {
        input::buffer().close();
    }
}

/// Fills the first buffer from the open song and starts the stream.
fn prepare_song(core: &mut Core) -> i32 {
    let mut scratch = [0u8; INGEST_CHUNK];
    let input = input::buffer();
    let mut buffered = 0usize;
    while buffered < PREBUFFER {
        let count = scratch
            .len()
            .min(input.ring.free())
            .min(PREBUFFER - buffered);
        if count == 0 {
            break;
        }
        let read = read_song(core, &mut scratch[..count]);
        if read <= 0 {
            return ERR_AUDIO_DECODE;
        }
        match input.write(&scratch[..read as usize]) {
            Ok(written) if written == read as usize => buffered += written,
            Ok(_) => return ERR_AUDIO_QUEUE,
            Err(error) => return error.errno(),
        }
    }
    if buffered < 2048 {
        return ERR_AUDIO_DECODE;
    }
    if let Err(error) = input.start() {
        return error.errno();
    }
    let generation = input.generation();
    match transport::start_audio(core, generation) {
        Ok(()) => 0,
        Err(error) => error,
    }
}

fn refill(core: &mut Core, input: &Buffer, scratch: &mut [u8], decoder_pending: usize) -> i32 {
    if !SONG_HAS_INPUT.load(Ordering::Acquire) {
        return 0;
    }
    if !song_goes_on() {
        return 0;
    }
    let buffered = input.ring.used().saturating_add(decoder_pending);
    if buffered >= REFILL_LOW_WATER {
        return 0;
    }
    let mut total = buffered;
    while total < REFILL_TARGET {
        let count = scratch
            .len()
            .min(input.ring.free())
            .min(REFILL_TARGET - total);
        if count == 0 {
            return 0;
        }
        let read = read_song(core, &mut scratch[..count]);
        if read == super::playback::LATER {
            return 0;
        }
        if read < 0 {
            return read;
        }
        if read == 0 {
            SONG_GOES_ON.store(false, Ordering::Release);
            return match input.drain() {
                Ok(()) => 0,
                Err(error) => error.errno(),
            };
        }
        match input.write(&scratch[..read as usize]) {
            Ok(written) if written == read as usize => total += written,
            Ok(_) => return ERR_AUDIO_QUEUE,
            Err(error) => return error.errno(),
        }
    }
    0
}

/// For a wake whose timer was dropped.
pub fn forget_wake() {
    WAKE_QUEUED.store(false, Ordering::Release);
}

extern "C" fn audio_wake_cancel(_owner_valid: i32, _event: i32, _argument: *mut c_void) -> i32 {
    WAKE_QUEUED.store(false, Ordering::Release);
    0
}

extern "C" fn audio_wake_work(_owner_valid: i32, event: i32, _argument: *mut c_void) -> i32 {
    WAKE_QUEUED.store(false, Ordering::Release);
    let r = runtime();
    let generation = WAKE_AUDIO_GENERATION.load(Ordering::Acquire);
    if event != i32::from(WAKE_EVENT)
        || WAKE_RUNTIME_GENERATION.load(Ordering::Acquire) != r.generation
        || generation != input::buffer().generation()
    {
        return 0;
    }
    let result = match super::runtime::try_with_core(|core| go_on(core, generation)) {
        Some(result) => result,
        None => {
            if transport::queue_audio_retry(
                audio_wake_work,
                WAKE_EVENT,
                core::ptr::null_mut(), // Switching Bluetooth off frees it.
            ) {
                WAKE_QUEUED.store(true, Ordering::Release);
                return 0;
            }
            ERRNO_EBUSY
        }
    };
    if result != 0 {
        input::buffer().fail(generation);
        r.last_error.store(result, Ordering::Release);
        transport::audio_failed(generation);
        if SONG_HAS_INPUT.load(Ordering::Acquire) {
            release_input();
        }
    }
    0
}

/// Goes on with a stream that waits for the radio or for the song's file.
fn go_on(core: &mut Core, generation: u32) -> i32 {
    match runtime().media_state.load(Ordering::Acquire) {
        MEDIA_STREAMING => {
            if FLOW_WAIT_TIMER.load(Ordering::Acquire) {
                cancel_timer();
            }
            pump_stream(core, generation)
        }
        MEDIA_COMPLETE => match transport::start_audio(core, generation) {
            Ok(()) => 0,
            Err(error) => error,
        },
        _ => 0,
    }
}

/// Begins a new song after the AVDTP stream has
/// entered Streaming. Called by the transport while holding the Core lock.
pub fn begin(core: &mut Core, generation: u32) -> i32 {
    cancel_timer();
    let input = input::buffer();
    if input.generation() != generation {
        return 0;
    }
    if let Some(pipeline) = pipeline()
        && pipeline.ready_for(generation)
    {
        pipeline.marker = true;
        pipeline.clock.reset();
        let _ = stream_is_running(); // It was just started.
        pipeline.startup_packets_remaining = pipeline
            .packetizer()
            .map(|packetizer| packetizer.startup_packets(core.source.reported_delay_100us))
            .unwrap_or(1);
        pipeline.startup_complete = false;
        runtime()
            .media_state
            .store(MEDIA_STREAMING, Ordering::Release);
        return pump_stream(core, generation);
    }
    let sbc = &core.source.selected_sbc;
    // Live audio encodes both negotiated channel modes: stereo (0x22) and the
    // joint-stereo fallback (0x21).
    if !matches!(sbc.frequency_channel, 0x22 | 0x21)
        || sbc.blocks_subbands_allocation != 0x15
        || sbc.minimum_bitpool > sbc.maximum_bitpool
    {
        return ERR_MEDIA_STATE;
    }
    let mtu = runtime().media_mtu.load(Ordering::Acquire) as u16;
    let (pipeline, fresh) = match allocate_pipeline() {
        Ok(pipeline) => pipeline,
        Err(error) => return error,
    };
    let running = stream_is_running();
    if let Err(error) = pipeline.begin(
        generation,
        mtu,
        super::rate::playback_bitpool(sbc.minimum_bitpool, sbc.maximum_bitpool),
        sbc.joint(),
        core.source.reported_delay_100us,
        fresh,
        running,
    ) {
        return error;
    }
    // Packets of the song before may still wait for the radio, and they count.
    let waiting = runtime().media_tx_outstanding.load(Ordering::Acquire);
    transport::reset_audio_media_flow();
    if running {
        runtime()
            .media_tx_outstanding
            .store(waiting, Ordering::Release);
    }
    runtime()
        .media_state
        .store(MEDIA_STREAMING, Ordering::Release);
    pump_stream(core, generation)
}

fn pump_startup_silence(core: &mut Core, pipeline: &mut Pipeline) -> Result<bool, i32> {
    if pipeline.startup_complete {
        return Ok(true);
    }
    if pipeline.startup_packets_remaining == 0 {
        if runtime().media_tx_outstanding.load(Ordering::Acquire) != 0 {
            // Music starts once the sink holds all the silence.
            return match wait_for_flow_credit(pipeline.session_generation) {
                0 => Ok(false),
                error => Err(error),
            };
        }
        pipeline.startup_complete = true;
        pipeline.clock.reset();
        return Ok(true);
    }
    if !transport::media_flow_available() {
        return match wait_for_flow_credit(pipeline.session_generation) {
            0 => Ok(false),
            error => Err(error),
        };
    }

    let packet_frames = pipeline
        .packetizer()
        .map(|packetizer| packetizer.frames_per_packet)?;
    let (frame_length, packet_length) = pipeline.packetizer().and_then(|packetizer| {
        packetizer
            .packet_length(packet_frames)
            .map(|length| (packetizer.frame_length as usize, length))
            .map_err(|_| ERR_AUDIO_CODEC)
    })?;
    let marker = pipeline.marker;
    let payload = pipeline.packetizer().and_then(|packetizer| {
        packetizer
            .write_header(&mut core.media_out[..packet_length], packet_frames, marker)
            .map_err(|_| ERR_AUDIO_CODEC)
    })?;
    pipeline.marker = false;
    for frame_index in 0..packet_frames as usize {
        let frame_begin = payload + frame_index * frame_length;
        let frame_end = frame_begin + frame_length;
        let encoded = pipeline
            .encoder()?
            .encode(&SILENCE_PCM, &mut core.media_out[frame_begin..frame_end])?;
        if encoded != frame_length {
            return Err(ERR_AUDIO_CODEC);
        }
    }
    let send = transport::send_audio_media(&core.media_out[..packet_length]);
    if send != 0 {
        return Err(send);
    }
    LAST_PACKET_MS.store(monotonic_ms().unwrap_or(0), Ordering::Release);
    pipeline.startup_packets_remaining -= 1;
    runtime()
        .media_startup_silence_queued
        .fetch_add(1, Ordering::Relaxed);
    if transport::media_flow_available() && pipeline.startup_packets_remaining != 0 {
        let scheduled = schedule_timer(1, pipeline.session_generation);
        if scheduled != 0 {
            return Err(scheduled);
        }
    }
    Ok(false)
}

/// How long one packet of this stream sounds.
fn packet_ms(packetizer: &StreamPacketizer) -> u32 {
    u32::from(packetizer.frames_per_packet) * FRAME_SAMPLES * 1000 / SAMPLE_RATE
}

/// First the packets that are due, then there is time to read on.
fn pump_stream(core: &mut Core, generation: u32) -> i32 {
    let result = send_packets(core, generation);
    if result != 0
        || input::buffer().generation() != generation
        || !SONG_HAS_INPUT.load(Ordering::Acquire)
    {
        return result;
    }
    let waits = super::playback::read_ahead(core);
    if !SONG_IS_LATE.load(Ordering::Acquire) {
        return 0;
    }
    SONG_IS_LATE.store(waits, Ordering::Release);
    if runtime().audio_timer_handle.load(Ordering::Acquire) != 0 {
        return 0;
    }
    let delay_ms = if waits { super::playback::BUSY_MS } else { 1 };
    schedule_timer(delay_ms, generation)
}

fn send_packets(core: &mut Core, generation: u32) -> i32 {
    let input = input::buffer();
    if input.generation() != generation {
        return 0;
    }
    if runtime().audio_timer_handle.load(Ordering::Acquire) != 0 {
        return 0;
    }
    let state = input.state();
    if state != STATE_BUFFERING && state != STATE_PLAYING && state != STATE_DRAINING {
        return 0;
    }
    let pipeline = match pipeline() {
        Some(pipeline) if pipeline.session_generation == generation => pipeline,
        _ => return 0,
    };
    // Before the first music there is no clock that could tell. A hole between the
    // start or the last song and this one silences the headphones just the same.
    if !pipeline.clock.running()
        && went_quiet()
        && !SONG_IS_LATE.load(Ordering::Acquire)
        && transport::media_flow_available()
    {
        if transport::radio_is_stuck() {
            return schedule_timer(LOOK_MS, generation);
        }
        if ANEW.fetch_add(1, Ordering::AcqRel) < ANEW_MAX {
            return super::playback::mend(core);
        }
        // No more can be done than to go on as if they were listening.
        transport::air_anew();
    }
    match pump_startup_silence(core, pipeline) {
        Ok(true) => {}
        Ok(false) => return 0,
        Err(error) => return error,
    }
    for _ in 0..MAX_PACKETS_PER_PUMP {
        if !transport::media_flow_available() {
            // The flow-credit callback wakes the pump again.
            return wait_for_flow_credit(generation);
        }
        let now = monotonic_ms();
        pipeline.clock.fill_to(super::rate::reserve_ms());
        if let Some(now) = now {
            let pace = pipeline.clock.poll(now);
            let pace = if pipeline.clock.running()
                && let Ok(packetizer) = pipeline.packetizer()
            {
                let packet_ms = packet_ms(packetizer);
                let waiting_ms = transport::packets_here() * packet_ms;
                transport::watch_air();
                note_reserve(pipeline.clock.ahead_ms(now), packet_ms);
                if pipeline.clock.forgive(now, waiting_ms) {
                    note_balance(pipeline);
                    pipeline.clock.poll(now)
                } else {
                    pace
                }
            } else {
                pace
            };
            PACING_LAG_MS.fetch_max(pipeline.clock.take_worst_lag_ms(), Ordering::AcqRel);
            GAPS.fetch_add(pipeline.clock.take_gaps(), Ordering::AcqRel);
            if let Pace::Wait(delay) = pace {
                return schedule_timer(delay, generation);
            }
            if (pipeline.clock.broken() || pipeline.clock.running() && transport::may_be_asleep())
                && !SONG_IS_LATE.load(Ordering::Acquire)
            {
                if transport::radio_is_stuck() {
                    return schedule_timer(LOOK_MS, generation);
                }
                return super::playback::mend(core);
            }
        }
        {
            let sbc = &core.source.selected_sbc;
            let bitpool = super::rate::playback_bitpool(sbc.minimum_bitpool, sbc.maximum_bitpool);
            let mtu = runtime().media_mtu.load(Ordering::Acquire) as u16;
            pipeline.follow_quality(mtu, bitpool, sbc.joint());
        }
        let packet_frames = match stream_packet(core, pipeline, input, generation) {
            Ok(frames) => frames,
            Err(result) => return result,
        };
        let Some(now) = now else {
            // No clock to pace against: one packet per packet interval.
            return match pipeline.packetizer() {
                Ok(packetizer) => {
                    schedule_timer(packetizer.next_delay_ms(packet_frames), generation)
                }
                Err(error) => error,
            };
        };
        // A run begins when its first packet leaves. If that one took long to make, the
        // song started late, but nothing was missing in it.
        let left = if pipeline.clock.running() {
            now
        } else {
            monotonic_ms().unwrap_or(now)
        };
        pipeline
            .clock
            .sent(left, u32::from(packet_frames) * FRAME_SAMPLES);
        note_balance(pipeline);
    }
    // Still behind after a full burst: let the owner thread run other work, then continue.
    schedule_timer(1, generation)
}

/// While the radio chip takes nothing, somebody still looks what it does.
const LOOK_MS: u32 = 25;

/// How far ahead the last packet was.
fn note_balance(pipeline: &Pipeline) {
    let last = LAST_PACKET_MS.load(Ordering::Acquire);
    AHEAD_MS.store(pipeline.clock.balance_ms(last), Ordering::Release);
}

/// How long every media credit may stay out before the pump writes them off. Flow events come
/// back within a few packet intervals on a healthy link; this only catches ones that never do.
const FLOW_STALL_MS: u32 = 500;

/// But no radio needs that long, whatever the chip says.
const FLOW_LOST_MS: u32 = 3_000;

/// Waits for credits to come back. Normally the flow event pumps again; if it has not come for
/// [`FLOW_STALL_MS`], write the credits off and carry on rather than stay silent for good.
fn wait_for_flow_credit(generation: u32) -> i32 {
    transport::watch_air();
    let Some(stalled) = transport::media_flow_idle_ms() else {
        return 0;
    };
    // Receipts are not lost as long as the chip holds packets. More of them would only pile up,
    // and arrive all at once at headphones that cannot take so many.
    let limit_ms = if transport::chip_is_empty() {
        FLOW_STALL_MS
    } else {
        FLOW_LOST_MS
    };
    if stalled < limit_ms {
        if runtime().audio_timer_handle.load(Ordering::Acquire) != 0 {
            return 0;
        }
        let wait_ms = limit_ms - stalled;
        let wait_ms = wait_ms.min(LOOK_MS);
        let scheduled = schedule_timer(wait_ms, generation);
        if scheduled == 0 {
            FLOW_WAIT_TIMER.store(true, Ordering::Release);
        }
        return scheduled;
    }
    if transport::reclaim_media_flow_credits() {
        schedule_timer(1, generation)
    } else {
        0
    }
}

/// Moves input into the decoder, decodes when the PCM buffer runs short and sends one RTP packet.
/// `Ok` carries the packet's SBC frame count; `Err` is what the pump returns instead: a scheduled
/// retry, `0` while waiting for input or after completion, or a failure.
fn stream_packet(
    core: &mut Core,
    pipeline: &mut Pipeline,
    input: &Buffer,
    generation: u32,
) -> Result<u8, i32> {
    let decoder_pending = pipeline.stream.pending();
    let refill = refill(core, input, &mut pipeline.ingest, decoder_pending);
    if refill != 0 {
        return Err(refill);
    }
    let state = input.state();

    while pipeline.stream.free() != 0 && input.ring.used() != 0 {
        let count = pipeline
            .ingest
            .len()
            .min(pipeline.stream.free())
            .min(input.ring.used());
        let consumed = input.consume(&mut pipeline.ingest[..count]);
        if consumed == 0 {
            break;
        }
        let pushed = pipeline.stream.push(&pipeline.ingest[..consumed]);
        if pushed != consumed {
            return Err(ERR_AUDIO_DECODE);
        }
    }

    let target_pcm_frames = match pipeline.packetizer() {
        Ok(packetizer) => packetizer.frames_per_packet as usize * FRAME_SAMPLES as usize,
        Err(error) => return Err(error),
    };
    if pipeline.pcm_frames - pipeline.pcm_offset < target_pcm_frames {
        let carry = pipeline.pcm_frames - pipeline.pcm_offset;
        if carry != 0 {
            pipeline
                .pcm
                .copy_within(pipeline.pcm_offset * 2..pipeline.pcm_frames * 2, 0);
        }
        pipeline.pcm_offset = 0;
        pipeline.pcm_frames = carry;
        let end_of_input = state == STATE_DRAINING && input.ring.used() == 0;
        let progress =
            pipeline
                .stream
                .decode_next(100, &mut pipeline.pcm[carry * 2..], end_of_input);
        match progress {
            Ok(StreamProgress::Frame { frames, .. }) => {
                if carry + frames > PCM_FRAME_CAPACITY {
                    return Err(ERR_AUDIO_DECODE);
                }
                pipeline.pcm_frames = carry + frames;
                input.mark_playing(generation);
            }
            Ok(StreamProgress::Skipped { .. }) => return Err(schedule_timer(1, generation)),
            Ok(StreamProgress::NeedInput) if end_of_input && carry != 0 => {
                let padded_frames = carry.div_ceil(FRAME_SAMPLES as usize) * FRAME_SAMPLES as usize;
                if padded_frames > PCM_FRAME_CAPACITY {
                    return Err(ERR_AUDIO_DECODE);
                }
                pipeline.pcm[carry * 2..padded_frames * 2].fill(0);
                pipeline.pcm_frames = padded_frames;
            }
            Ok(StreamProgress::NeedInput) if end_of_input => {
                pipeline.stream.discard_incomplete();
                input.mark_drained(generation);
                transport::complete_audio(core, true);
                if SONG_HAS_INPUT.load(Ordering::Acquire) {
                    release_input();
                    super::playback::read_through(core);
                }
                return Err(0);
            }
            Ok(StreamProgress::NeedInput) => {
                if state == STATE_PLAYING {
                    input.mark_underrun(generation);
                    // The player's clock counts the ones that can be heard.
                }
                SONG_IS_LATE.store(true, Ordering::Release);
                return Err(0);
            }
            Err(_) => return Err(ERR_AUDIO_DECODE),
        }
    }

    let remaining_frames = pipeline.pcm_frames - pipeline.pcm_offset;
    let frames_per_packet = match pipeline.packetizer() {
        Ok(packetizer) => packetizer.frames_per_packet as usize,
        Err(error) => return Err(error),
    };
    let packet_frames = (remaining_frames / FRAME_SAMPLES as usize).min(frames_per_packet) as u8;
    if packet_frames == 0 {
        return Err(ERR_AUDIO_DECODE);
    }
    let (frame_length, packet_length) = match pipeline.packetizer() {
        Ok(packetizer) => match packetizer.packet_length(packet_frames) {
            Ok(length) => (packetizer.frame_length as usize, length),
            Err(_) => return Err(ERR_AUDIO_CODEC),
        },
        Err(error) => return Err(error),
    };
    let marker = pipeline.marker;
    let payload = match pipeline.packetizer() {
        Ok(packetizer) => match packetizer.write_header(
            &mut core.media_out[..packet_length],
            packet_frames,
            marker,
        ) {
            Ok(payload) => payload,
            Err(_) => return Err(ERR_AUDIO_CODEC),
        },
        Err(error) => return Err(error),
    };
    pipeline.marker = false;

    for frame_index in 0..packet_frames as usize {
        let pcm_begin = (pipeline.pcm_offset + frame_index * FRAME_SAMPLES as usize) * 2;
        let pcm_end = pcm_begin + FRAME_SAMPLES as usize * 2;
        if pcm_end > pipeline.pcm_frames * 2 {
            return Err(ERR_AUDIO_DECODE);
        }
        // SAFETY: the bounds check above proves this exact 256-sample SBC
        // window lies inside the initialized PCM frame.
        let pcm = unsafe { &*pipeline.pcm.as_ptr().add(pcm_begin).cast::<[i16; 256]>() };
        let frame_begin = payload + frame_index * frame_length;
        let frame_end = frame_begin + frame_length;
        let encoded = match pipeline.encoder() {
            Ok(encoder) => match encoder.encode(pcm, &mut core.media_out[frame_begin..frame_end]) {
                Ok(encoded) => encoded,
                Err(error) => return Err(error),
            },
            Err(error) => return Err(error),
        };
        if encoded != frame_length {
            return Err(ERR_AUDIO_CODEC);
        }
    }
    if input.generation() != generation {
        return Err(0);
    }
    let send = transport::send_audio_media(&core.media_out[..packet_length]);
    if send != 0 {
        return Err(send);
    }
    pipeline.pcm_offset += packet_frames as usize * FRAME_SAMPLES as usize;
    LAST_PACKET_MS.store(monotonic_ms().unwrap_or(0), Ordering::Release);
    SAMPLES_SENT.fetch_add(u32::from(packet_frames) * FRAME_SAMPLES, Ordering::AcqRel);
    ANEW.store(0, Ordering::Release);
    super::playback::heartbeat(core);
    Ok(packet_frames)
}

fn schedule_timer(delay_ms: u32, audio_generation: u32) -> i32 {
    let r = runtime();
    if r.audio_timer_handle.load(Ordering::Acquire) != 0 {
        return ERR_MEDIA_STATE;
    }
    let owner = unsafe { bt_l2cap_owner() };
    if owner.is_null() {
        return ERR_AUDIO_QUEUE;
    }
    let token = unsafe { bt_alloc(size_of::<TimerToken>() as u32) } as *mut TimerToken;
    if token.is_null() {
        return ERR_MEDIA_ALLOC;
    }
    let timer_generation = r.audio_timer_generation.load(Ordering::Acquire);
    unsafe {
        token.write(TimerToken {
            runtime_generation: r.generation,
            audio_generation,
            timer_generation,
            handle: AtomicU32::new(0),
        });
    }
    let handle = unsafe {
        bt_timer_add(
            owner,
            delay_ms.max(1),
            AUDIO_TIMER_EVENT,
            audio_timer_callback as *const () as *mut c_void,
            token.cast(),
            AUDIO_TIMER_TAG.as_ptr(),
            1,
        )
    };
    if handle == 0 {
        unsafe { bt_free(token.cast()) };
        return ERR_AUDIO_QUEUE;
    }
    // The firmware does not dispatch a positive-delay timer before bt_timer_add
    // returns. Publish its identity in the token before publishing the shared
    // handle so a stale callback can only clear its own timer.
    unsafe { (*token).handle.store(handle, Ordering::Release) };
    if r.audio_timer_handle
        .compare_exchange(0, handle, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        let mut duplicate = handle;
        unsafe { bt_timer_cancel(&mut duplicate) };
        return ERR_MEDIA_STATE;
    }
    if r.audio_timer_generation.load(Ordering::Acquire) != timer_generation
        && r.audio_timer_handle
            .compare_exchange(handle, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    {
        let mut stale = handle;
        unsafe { bt_timer_cancel(&mut stale) };
    }
    0
}

extern "C" fn audio_timer_retry(_owner_valid: i32, event: i32, argument: *mut c_void) -> i32 {
    audio_timer_callback(1, event, argument)
}

extern "C" fn audio_timer_callback(owner_valid: i32, event: i32, argument: *mut c_void) -> i32 {
    if argument.is_null() {
        return 0;
    }
    let token = unsafe { &*(argument as *const TimerToken) };
    let r = runtime();
    let timer_generation = r.audio_timer_generation.load(Ordering::Acquire);
    if token.runtime_generation != r.generation || token.timer_generation != timer_generation {
        unsafe { bt_free(argument) };
        return 0;
    }
    if token.audio_generation != input::buffer().generation() {
        let handle = token.handle.load(Ordering::Acquire);
        let _ =
            r.audio_timer_handle
                .compare_exchange(handle, 0, Ordering::AcqRel, Ordering::Acquire);
        unsafe { bt_free(argument) };
        return 0;
    }
    let dispatch = |core: &mut Core| {
        let handle = token.handle.load(Ordering::Acquire);
        if r.audio_timer_handle
            .compare_exchange(handle, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return 0;
        }
        FLOW_WAIT_TIMER.store(false, Ordering::Release);
        if owner_valid == 0 || event != AUDIO_TIMER_EVENT as i32 {
            ERR_AUDIO_QUEUE
        } else {
            pump_stream(core, token.audio_generation)
        }
    };
    // Never block in the Bluetooth-owner retry path: doing so can starve the
    // lower-priority context that currently owns CORE_LOCK.
    let result = super::runtime::try_with_core(dispatch);
    if let Some(result) = result {
        let generation = token.audio_generation;
        unsafe { bt_free(argument) };
        if result != 0 {
            input::buffer().fail(generation);
            r.last_error.store(result, Ordering::Release);
            transport::audio_failed(generation);
            if SONG_HAS_INPUT.load(Ordering::Acquire) {
                release_input();
            }
        }
        return 0;
    }
    // However long the page holds the core: giving up here would end the song.
    if owner_valid != 0
        && transport::queue_audio_retry(audio_timer_retry, AUDIO_TIMER_EVENT, argument)
    {
        return 0;
    }
    let generation = token.audio_generation;
    unsafe { bt_free(argument) };
    input::buffer().fail(generation);
    r.last_error.store(ERR_AUDIO_QUEUE, Ordering::Release);
    transport::audio_failed(generation);
    if SONG_HAS_INPUT.load(Ordering::Acquire) {
        release_input();
    }
    0
}

pub fn transport_lost() {
    cancel_timer();
    let input = input::buffer();
    let state = input.state();
    if state == STATE_BUFFERING || state == STATE_PLAYING || state == STATE_DRAINING {
        input.fail(input.generation());
    }
    if SONG_HAS_INPUT.load(Ordering::Acquire) {
        release_input();
    }
}

pub fn cancel_timer() {
    let r = runtime();
    FLOW_WAIT_TIMER.store(false, Ordering::Release);
    r.audio_timer_generation.fetch_add(1, Ordering::AcqRel);
    let mut handle = r.audio_timer_handle.swap(0, Ordering::AcqRel);
    if handle != 0 {
        unsafe { bt_timer_cancel(&mut handle) };
    }
}
