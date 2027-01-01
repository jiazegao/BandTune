//! Carries out what the player's rules decide.
//!
//! The rules (`band_player_core::player`) live inside the core lock. Taps come
//! from the UI task; the end of a song and the headphones' own buttons come
//! from the Bluetooth owner, also while the screen is off. Everybody only notes
//! what should happen next. The Bluetooth owner alone opens files and feeds the
//! stream, one step at a time.
//!
//! It never waits for the storage, which another task can block for a second: the
//! next seconds of the music lie in memory, and it reads when nobody else does.

use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use band_player_core::lists::{Queue, SOURCES, Source};
use band_player_core::player::{Do, Order, Player, State};
use band_player_core::reserve::{Reserve, Storage, Taken};
use band10_firmware::*;
use canopus_bluetooth_audio_core::{
    ConnectionState, StreamState,
    avrcp::{MediaControl, PlaybackStatus},
};

use super::runtime::*;
use super::songs::{self, Library, Place, Record};
use super::{audio_stream, rate, transport};

const PLAYBACK_EVENT: u8 = 19;
/// Less than this is not enough for the decoder to start on: about 0.1 seconds.
const LAST_BYTES: u32 = 4096;
/// `open_file` found nothing left to play.
const AT_THE_END: i32 = 1;
/// The song goes on, but not in memory yet.
pub const LATER: i32 = i32::MIN;
/// How often a busy storage is looked at again.
pub const BUSY_MS: u32 = 5;
/// No task keeps the storage for that long. If it still looks busy, waiting in line is
/// better than no music at all.
const PATIENCE_MS: u32 = 15_000;
/// Memory for the music. The first one is 3.2 seconds at 320 kbit/s; the others are for
/// a band that has none left.
const ROOMS: [usize; 4] = [128 * 1024, 64 * 1024, 32 * 1024, 16 * 1024];
/// How much is read after a packet has left. It is seven times what one takes.
const AT_ONCE: usize = 4096;
/// How much of a song is read at once when it is opened: 0.2 seconds. After a jump the
/// decoder needs more than the stream asks for in advance.
const FIRST: usize = 8192;
/// How long a start waits for the old stream to be cleared away.
const RETRY_MS: u32 = 60;
const RETRIES: u8 = 50;
/// How often a waiting song calls the headphones while Bluetooth is busy.
const CALLS: u8 = 12;
/// Music flows within a second of a start. After this the headphones have left a
/// question unanswered and never will answer it.
const ANSWER_MS: u32 = 5_000;
/// No headphones need this long to connect.
const CONNECT_MS: u32 = 20_000;
/// What the headphones hold back when they have not told it themselves.
const DEFAULT_DELAY_MS: u32 = 150;
/// If the headphones hold more music than this, a jump silences them first. A pause and a
/// start take about 0.6 seconds; less than this sounds sooner without them.
const JUMP_MS: u32 = 250;
/// If the headphones throw away less than this, going back for it is not worth it.
const WORTH_MS: u32 = 100;
/// The priority of the Bluetooth owner while headphones are connected. The band's own
/// program for the phone has 105 and needs about 12 ms of the processor for every
/// message of an upload. With the owner's usual 103, 40 messages a second left the music
/// too little: any other work, such as the screen waking up, tore a hole of up to a
/// second. The timers of the music (224) stay above.
const MUSIC_FIRST: u8 = 106;
/// How many quiet seconds make up for a bad one: the radio got stuck, or it carries less than the
/// music needs. And how much is too much.
const TROUBLE: u8 = 8;
const TOO_SLOW: u8 = 12;
const TOO_MUCH: u8 = 24;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Next {
    Nothing,
    Start { song: u16, at_ms: u32, how: How },
    Halt,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    /// The listener wants something else to sound now.
    Jump,
    /// It follows the last sound of what plays.
    Follow,
}

/// A song that was sent to its end. The headphones may still have the last second of it to play.
#[derive(Clone, Copy)]
struct Ending {
    song: u16,
    /// Up to where in the song it was sent.
    end_ms: u32,
    /// How much was sent after it, without what now plays, and whether that follows it.
    after_ms: u32,
    followed: bool,
    /// See [`audio_stream::times_emptied`].
    emptied: u32,
}

/// A song whose file was opened.
#[derive(Clone, Copy)]
struct Opened {
    place: Place,
    at_ms: u32,
    length_ms: u32,
    /// From which look at the songs the place is.
    look: u32,
}

/// The storage, for the reserve. Only the Bluetooth owner may use it: open files
/// belong to the program that opened them.
struct Files;

impl Storage for Files {
    fn free(&mut self) -> bool {
        let busy_ms = storage_busy_ms();
        busy_ms == 0 || busy_ms > PATIENCE_MS
    }

    fn read(&mut self, file: i32, to: &mut [u8]) -> i32 {
        // SAFETY: the buffer is as long as it says.
        unsafe { nuttx_read(file, to.as_mut_ptr().cast(), to.len() as u32) }
    }

    fn close(&mut self, file: i32) {
        unsafe { nuttx_close(file) };
    }
}

/// Since when the storage is busy, and when that was last looked at.
static BUSY_SINCE: AtomicU32 = AtomicU32::new(0);
static BUSY_SEEN: AtomicU32 = AtomicU32::new(0);
static LONGEST_BUSY: AtomicU32 = AtomicU32::new(0);

/// For how long somebody else has kept the storage busy by now; 0 if it is free. It is
/// asked with every packet, whether there is something to read or not.
fn storage_busy_ms() -> u32 {
    let (now, free) = (now_ms(), nuttx_storage_is_free());
    if now.wrapping_sub(BUSY_SEEN.swap(now, Ordering::AcqRel)) > 100 {
        // After a break nobody knows whether it was busy all the time.
        BUSY_SINCE.store(0, Ordering::Release);
    }
    let since = match BUSY_SINCE.load(Ordering::Acquire) {
        0 if free => return 0,
        0 => now.max(1),
        since => since,
    };
    let busy_ms = now.wrapping_sub(since);
    LONGEST_BUSY.fetch_max(busy_ms, Ordering::AcqRel);
    BUSY_SINCE.store(if free { 0 } else { since }, Ordering::Release);
    if free { 0 } else { busy_ms.max(1) }
}

/// How long the storage was busy at most, since the headphones connected and while
/// music played.
pub fn longest_busy_ms() -> u32 {
    LONGEST_BUSY.load(Ordering::Acquire)
}

/// Whether a song's file is open. It must not be deleted then.
static FILES_OPEN: AtomicBool = AtomicBool::new(false);

pub fn files_are_open() -> bool {
    FILES_OPEN.load(Ordering::Acquire)
}

/// The core holds the only reference, so the core's lock guards it.
pub struct Session {
    /// The rules; its songs are the places in `queue`.
    pub player: Player,
    pub library: Library,
    /// The songs of the list that plays now.
    pub queue: Queue,
    /// Every list has its own play order, by [`Source::number`].
    orders: [Order; SOURCES],
    next: Next,
    retries: u8,
    /// Where the open song was started. Everything before that has been heard.
    at_ms: u32,
    pub length_ms: u32,
    /// The one before it, if it came to its end by itself. The rules are past that song as soon
    /// as it is sent; see [`still_heard`].
    ending: Option<Ending>,
    /// Why the last song could not be played; 0 after one that could.
    pub error: i32,
    /// Seconds of trouble with the radio; quiet seconds take them back slowly.
    bad_seconds: u8,
    /// When the last song was handed to the stream, until its music flows.
    handed_ms: Option<u32>,
    /// The headphones were already called anew for this start.
    called_anew: bool,
    /// They are to be called as soon as the old connection is cleared away.
    call: bool,
    /// Since when they are being connected.
    connecting_ms: Option<u32>,
    /// The next seconds of the music. Its files are for the Bluetooth owner alone.
    reserve: Reserve<Opened>,
    /// Counts the looks at the songs. A pack that was built anew may have another
    /// song in the same place, so what was read ahead counts only for its own look.
    look: u32,
    /// Could not be opened ahead of time. Whoever starts it finds out why.
    unread: Option<Place>,
}

impl Session {
    pub const fn new() -> Self {
        Self {
            player: Player::new(),
            library: Library::EMPTY,
            queue: Queue::new(),
            orders: [Order::InOrder; SOURCES],
            next: Next::Nothing,
            retries: 0,
            at_ms: 0,
            length_ms: 0,
            ending: None,
            error: 0,
            bad_seconds: 0,
            handed_ms: None,
            called_anew: false,
            call: false,
            connecting_ms: None,
            reserve: Reserve::new(),
            look: 0,
            unread: None,
        }
    }

    /// A song is about to start, but does not sound yet.
    pub fn starting(&self) -> bool {
        matches!(self.next, Next::Start { .. })
    }

    /// Where the queue's n-th song is.
    fn place(&self, song: u16) -> Option<Place> {
        self.library.place(self.queue.song(song)?)
    }

    pub fn orders(&self) -> &[Order; SOURCES] {
        &self.orders
    }

    /// The next play order for one list, whether it plays now or not.
    pub fn next_order(&mut self, list: Source) {
        self.set_order(list, self.orders[usize::from(list.number())].next());
    }

    pub fn set_order(&mut self, list: Source, order: Order) {
        self.orders[usize::from(list.number())] = order;
        self.follow_order();
    }

    fn follow_order(&mut self) {
        let list = usize::from(self.queue.source().number());
        self.player.set_order(self.orders[list]);
    }
}

/// Too big to be built on a stack.
static mut SESSION: Session = Session::new();

/// For the core alone, which is made once.
pub fn session() -> &'static mut Session {
    // SAFETY: the only caller keeps it in the core, behind the core's lock.
    unsafe { &mut *core::ptr::addr_of_mut!(SESSION) }
}

/// Gets the memory for the music, once.
pub fn make_room(core: &mut Core) -> bool {
    let reserve = &mut core.playback.reserve;
    reserve.size() != 0
        || ROOMS.iter().any(|size| {
            let room = unsafe { bt_alloc(*size as u32) }.cast::<u8>();
            // SAFETY: as long as was asked for, and nobody ever gives it back.
            !room.is_null()
                && reserve.give(unsafe {
                    room.write_bytes(0, *size);
                    core::slice::from_raw_parts_mut(room, *size)
                })
        })
}

static QUEUED: AtomicBool = AtomicBool::new(false);
static LAST_BEAT: AtomicU32 = AtomicU32::new(0);
/// The owner reads a song's record here; the stack is too small for it.
static mut RECORD: Record = Record::EMPTY;

fn now_ms() -> u32 {
    audio_stream::monotonic_ms().unwrap_or(0)
}

/// What the headphones hold back all the time.
fn delay_ms(core: &Core) -> u32 {
    let told = u32::from(core.source.reported_delay_100us) / 10;
    if told == 0 { DEFAULT_DELAY_MS } else { told }
}

/// How much of what was sent the listener has not heard yet.
fn unheard_ms(core: &Core) -> u32 {
    audio_stream::unheard_ms(delay_ms(core))
}

/// Where the listener is in the current song of the rules.
pub fn position_ms(core: &Core) -> u32 {
    let playback = &*core.playback;
    match playback.next {
        Next::Start { at_ms, .. } => at_ms,
        _ if playback.player.state() == State::Playing => (playback.at_ms
            + audio_stream::sent_ms())
        .saturating_sub(unheard_ms(core))
        .max(playback.at_ms),
        _ => playback.player.place_ms(),
    }
}

/// The song before that one, as long as the listener still hears the end of it: which one of the
/// queue, and where they are in it.
fn still_heard(core: &Core) -> Option<(u16, u32)> {
    let ending = core
        .playback
        .ending
        .filter(|ending| ending.emptied == audio_stream::times_emptied())?;
    let since = if ending.followed {
        audio_stream::sent_ms()
    } else {
        0
    };
    let left = unheard_ms(core).saturating_sub(ending.after_ms + since);
    (left != 0).then(|| (ending.song, ending.end_ms.saturating_sub(left)))
}

/// The song that the listener hears, or would hear with Play, and what it does.
pub struct Heard {
    pub song: Option<(Place, u64)>,
    pub state: State,
    pub position_ms: u32,
    /// It is the one before the current song of the rules.
    pub ends: bool,
}

pub fn heard(core: &Core) -> Heard {
    match still_heard(core) {
        Some((song, position_ms)) => Heard {
            song: song_and_key(core, Some(song)),
            state: State::Playing,
            position_ms,
            ends: true,
        },
        None => Heard {
            song: current_song(core),
            state: core.playback.player.state(),
            position_ms: position_ms(core),
            ends: false,
        },
    }
}

/// Asks the rules and does what they answer. From any task, with the core.
///
/// Whoever taps means the song they hear, even if the next one is on its way already.
pub fn act(core: &mut Core, rule: impl FnOnce(&mut Player, u32) -> Do) {
    let heard = still_heard(core);
    let position = match heard {
        Some((song, at_ms)) => {
            core.playback.player.back_to(song);
            at_ms
        }
        None => position_ms(core),
    };
    let what = rule(&mut core.playback.player, position);
    if heard.is_some() && what == Do::Nothing {
        let _ = core.playback.player.ended();
    }
    carry_out(core, what, How::Jump);
}

fn carry_out(core: &mut Core, what: Do, how: How) {
    if how == How::Jump && what != Do::Nothing {
        core.playback.ending = None;
    }
    match what {
        Do::Nothing => return,
        Do::Pause | Do::Stop => {
            core.playback.next = Next::Halt;
            core.playback.handed_ms = None;
        }
        Do::Start { song, at_ms } => {
            core.playback.next = Next::Start { song, at_ms, how };
            core.playback.handed_ms = None;
            core.playback.called_anew = false;
            core.playback.call = false;
            core.playback.error = 0;
            core.playback.retries = 0;
            let model = &mut core.controller.model;
            match model.connection {
                ConnectionState::Ready => {
                    if model.stream != StreamState::Streaming {
                        model.stream = StreamState::Starting;
                    }
                    model.touch();
                }
                // `ready` starts the song once the headphones are there.
                ConnectionState::Disconnected | ConnectionState::Failed => {
                    let _ = core.controller.reconnect();
                    return;
                }
                _ => return,
            }
        }
    }
    wake();
}

fn wake() {
    let owner = unsafe { bt_l2cap_owner() };
    if owner.is_null() || QUEUED.swap(true, Ordering::AcqRel) {
        return;
    }
    unsafe {
        let _ = bt_queue_external(
            owner,
            work,
            cancel as *const () as *mut c_void,
            core::ptr::dangling_mut(),
            PLAYBACK_EVENT,
        );
    }
}

/// For when the timer of the last wake was dropped.
pub fn look_again() {
    QUEUED.store(false, Ordering::Release);
    wake();
}

fn wake_later(delay_ms: u32) {
    let owner = unsafe { bt_l2cap_owner() };
    if owner.is_null() || QUEUED.swap(true, Ordering::AcqRel) {
        return;
    }
    let timer = unsafe {
        bt_timer_add(
            owner,
            delay_ms,
            PLAYBACK_EVENT,
            work as *const () as *mut c_void,
            core::ptr::null_mut(),
            c"BPLAY".as_ptr().cast(),
            1,
        )
    };
    if timer == 0 {
        QUEUED.store(false, Ordering::Release);
    }
}

extern "C" fn cancel(_owner_valid: i32, _event: i32, _argument: *mut c_void) -> i32 {
    QUEUED.store(false, Ordering::Release);
    0
}

extern "C" fn work(owner_valid: i32, _event: i32, _argument: *mut c_void) -> i32 {
    QUEUED.store(false, Ordering::Release);
    if owner_valid != 0 && try_with_core(step).is_none() {
        // The page holds the core right now.
        wake_later(5);
    }
    0
}

/// What the headphones are told.
pub fn status(core: &Core) -> PlaybackStatus {
    match core.playback.player.state() {
        // They still have the end of the last song to play.
        _ if still_heard(core).is_some() => PlaybackStatus::Playing,
        State::Stopped => PlaybackStatus::Stopped,
        State::Playing => PlaybackStatus::Playing,
        State::Paused => PlaybackStatus::Paused,
    }
}

/// Does what was noted last. In the Bluetooth owner.
fn step(core: &mut Core) {
    do_next(core);
    tidy(core);
    transport::tell_playback(core, status(core));
}

/// Closes files that nobody needs any more, as soon as the storage is free. Only in
/// the Bluetooth owner.
fn tidy(core: &mut Core) {
    let reserve = &mut core.playback.reserve;
    if reserve.has_unneeded() {
        if Files.free() {
            reserve.close(&mut Files);
        } else {
            wake_later(BUSY_MS);
        }
    }
    FILES_OPEN.store(reserve.has_files(), Ordering::Release);
}

fn do_next(core: &mut Core) {
    match core::mem::replace(&mut core.playback.next, Next::Nothing) {
        Next::Nothing => {}
        Next::Halt => halt(core),
        next @ Next::Start { song, at_ms, how } => {
            if core.controller.model.connection != ConnectionState::Ready {
                core.playback.next = next;
                return;
            }
            let jump = how == How::Jump;
            let result = match open(core, song, at_ms) {
                Ok(opened) => {
                    if jump && audio_stream::went_quiet() {
                        // They may have stopped listening.
                        transport::silence(core);
                    } else if jump && audio_stream::ahead_ms() > JUMP_MS {
                        transport::hush(core);
                    }
                    if let Some(ending) = &mut core.playback.ending {
                        if ending.followed {
                            ending.after_ms += audio_stream::sent_ms();
                        }
                        ending.followed = true;
                    }
                    play(core, opened)
                }
                Err(error) => error,
            };
            match result {
                0 => {}
                LATER => {
                    // What plays now goes on until then.
                    core.playback.next = next;
                    wake_later(BUSY_MS);
                }
                AT_THE_END => {
                    core.playback.handed_ms = None;
                    ended(core, if jump { How::Jump } else { How::Follow });
                    if !core.playback.starting() {
                        if jump { halt(core) } else { run_out(core) }
                    }
                }
                ERRNO_EBUSY if core.playback.retries < RETRIES => {
                    core.playback.handed_ms = None;
                    core.playback.next = next;
                    core.playback.retries += 1;
                    wake_later(RETRY_MS);
                }
                error => trouble(core, error),
            }
        }
    }
}

/// Silence now, and nothing is on its way to the headphones any more. The song's file
/// is closed when the storage is free.
fn halt(core: &mut Core) {
    core.playback.handed_ms = None;
    audio_stream::halt(core);
    core.playback.reserve.clear();
}

/// The same, but what the headphones have is played to its end.
fn run_out(core: &mut Core) {
    core.playback.handed_ms = None;
    audio_stream::run_out(core);
    core.playback.reserve.clear();
}

/// Gets the first bytes of the queue's n-th song into memory, or [`LATER`] if the
/// storage is busy. The song that comes by itself is already there.
fn open(core: &mut Core, song: u16, at_ms: u32) -> Result<Opened, i32> {
    let playback = &mut *core.playback;
    let place = playback.place(song).ok_or(ERR_AUDIO_DECODE)?;
    playback.unread = None;
    if let Some(next) = playback.reserve.next()
        && at_ms == 0
        && (next.place, next.look) == (place, playback.look)
    {
        if playback.reserve.next_is_short_of(audio_stream::PREBUFFER) && !Files.free() {
            return Err(LATER);
        }
        playback.reserve.go_on();
        playback
            .reserve
            .fill_at_once(&mut Files, audio_stream::PREBUFFER, FIRST);
        return Ok(next);
    }
    if !Files.free() {
        return Err(LATER);
    }
    let (opened, file) = open_file(place, at_ms, playback.look)?;
    playback.reserve.open(&mut Files, opened, file);
    playback
        .reserve
        .fill_at_once(&mut Files, audio_stream::PREBUFFER, FIRST);
    FILES_OPEN.store(true, Ordering::Release);
    Ok(opened)
}

/// Looks up a song and opens its file at the right place. The storage is free.
fn open_file(place: Place, at_ms: u32, look: u32) -> Result<(Opened, i32), i32> {
    // SAFETY: only the Bluetooth owner gets here, one step at a time.
    let record = unsafe { &mut *core::ptr::addr_of_mut!(RECORD) };
    if !place.read(record) {
        return Err(ERR_AUDIO_DECODE);
    }
    let song = record.song().ok_or(ERR_AUDIO_DECODE)?;
    let at_ms = at_ms.min(song.length_ms);
    let offset = if at_ms == 0 { 0 } else { song.offset_at(at_ms) };
    if offset != 0 && song.bytes - offset < LAST_BYTES {
        return Err(AT_THE_END);
    }
    let file = songs::open_at(&place.music(&song), offset).ok_or(ERR_AUDIO_DECODE)?;
    let opened = Opened {
        place,
        at_ms,
        length_ms: song.length_ms,
        look,
    };
    Ok((opened, file))
}

fn play(core: &mut Core, song: Opened) -> i32 {
    let playback = &mut *core.playback;
    playback.at_ms = song.at_ms;
    playback.length_ms = song.length_ms;
    // Before the start: a song without any sound can end in it.
    playback.handed_ms = Some(now_ms());
    LAST_BEAT.store(now_ms(), Ordering::Release);
    audio_stream::play(core)
}

/// The next bytes of the open song: how many, 0 at its end, an error below 0, or
/// [`LATER`].
pub fn read_song(core: &mut Core, to: &mut [u8]) -> i32 {
    match core.playback.reserve.take(to) {
        Taken::Bytes(count) => count as i32,
        Taken::Later => LATER,
        Taken::End => 0,
        Taken::Error(error) => error,
    }
}

/// Reads on while the music plays: first the open song, then the one that will follow
/// by itself. Answers whether the music has to wait for the storage. Only in the
/// Bluetooth owner.
pub fn read_ahead(core: &mut Core) -> bool {
    storage_busy_ms();
    let playback = &mut *core.playback;
    playback.reserve.fill(&mut Files, AT_ONCE);
    if !playback.starting() {
        prepare_next(playback);
    }
    FILES_OPEN.store(playback.reserve.has_files(), Ordering::Release);
    playback.reserve.waits()
}

/// Opens the song that will follow by itself, or another one if that has changed.
fn prepare_next(playback: &mut Session) {
    let coming = playback
        .player
        .coming()
        .and_then(|song| playback.place(song));
    let wrong = |next: Opened| Some(next.place) != coming || next.look != playback.look;
    if playback.reserve.next().is_some_and(wrong) {
        playback.reserve.forget_next();
    }
    if let Some(place) = coming
        && playback.reserve.wants_next()
        && playback.unread != Some(place)
        && Files.free()
    {
        match open_file(place, 0, playback.look) {
            Ok((opened, file)) => playback.reserve.then(&mut Files, opened, file),
            Err(_) => playback.unread = Some(place),
        }
    }
}

/// The music stood still for so long that the headphones have stopped listening.
/// AirPods Pro 2 do so within a second: they take every further packet, but stay
/// silent until the stream is paused and started again. So that is done here. If they
/// have played all they had, the song stays open and goes on where it was.
pub fn mend(core: &mut Core) -> i32 {
    if core.playback.next != Next::Nothing {
        // The listener was faster: they want silence, or another song, and
        // `start_audio` sees to that one.
        return 0;
    }
    if go_back(core) {
        transport::RESTARTS.fetch_add(1, Ordering::AcqRel);
        transport::silence(core);
        return 0;
    }
    core.playback.ending = None;
    core.playback.at_ms += audio_stream::take_sent_ms();
    core.playback.handed_ms = Some(now_ms());
    transport::start_anew(core).err().unwrap_or(0)
}

/// The headphones throw away what they hold, or have done so. The music goes on from where the
/// listener is, as after a jump. False: that is not worth it, or the storage is busy, and the
/// open song can only go on after what was sent last. Only in the Bluetooth owner.
pub fn go_back(core: &mut Core) -> bool {
    // Before the first sound of a stream there is nothing to go back to.
    let begun = audio_stream::sent_ms() != 0 || still_heard(core).is_some();
    if !begun || core.playback.starting() || unheard_ms(core) < WORTH_MS || !Files.free() {
        return false;
    }
    act(core, |player, at| player.again(at));
    core.playback.starting()
}

/// The song cannot be read, as opposed to the stream or the radio failing.
const fn unreadable(error: i32) -> bool {
    matches!(error, ERR_AUDIO_DECODE | ERR_AUDIO_CODEC) || (error < 0 && error > -200)
}

/// A song that cannot be read is passed over. If anything else fails the place
/// is kept, so that Play goes on there.
fn trouble(core: &mut Core, error: i32) {
    core.playback.error = error;
    core.playback.handed_ms = None;
    runtime().last_error.store(error, Ordering::Release);
    if !unreadable(error) {
        lost(core);
        halt(core);
    } else {
        let what = core.playback.player.failed();
        match what {
            Do::Start { .. } => carry_out(core, what, How::Follow),
            // The song before it is still being heard.
            _ => run_out(core),
        }
    }
    wake();
}

/// A song's file came to its end. If not a single sound was in it, it could not
/// be read; with repeat one it would start again and again.
pub fn read_through(core: &mut Core) {
    let playback = &mut *core.playback;
    // `mend` hands a song over once more; then it did sound before.
    let sounded = playback
        .reserve
        .song()
        .is_some_and(|song| song.at_ms != playback.at_ms);
    let silent = playback.handed_ms.take().is_some() && !sounded;
    if playback.starting() {
        // Another song waits for the storage; the rules are already at that one.
    } else if silent {
        trouble(core, ERR_AUDIO_DECODE);
    } else {
        ended(core, How::Follow);
    }
}

/// A song was sent to its end, or the listener has jumped there. The stream pauses by itself
/// unless another one follows.
fn ended(core: &mut Core, how: How) {
    let playback = &mut *core.playback;
    let sounds = how != How::Jump && playback.player.state() == State::Playing;
    playback.ending = playback
        .player
        .current()
        .filter(|_| sounds)
        .map(|song| Ending {
            song,
            end_ms: playback.at_ms + audio_stream::sent_ms(),
            after_ms: 0,
            followed: false,
            emptied: audio_stream::times_emptied(),
        });
    let what = playback.player.ended();
    if matches!(what, Do::Start { .. }) {
        carry_out(core, what, how);
    }
    wake();
}

/// Sending or decoding failed in the middle of a song.
pub fn failed(core: &mut Core, error: i32) {
    if core.playback.player.state() == State::Playing && !core.playback.starting() {
        trouble(core, error);
    }
}

/// The Bluetooth owner's priority from before [`MUSIC_FIRST`]; 0 as long as it still has it.
static USUAL_PRIORITY: AtomicU8 = AtomicU8::new(0);

/// Lets the music go first, or puts everything back. Only from the Bluetooth owner.
fn music_first(on: bool) {
    let usual = USUAL_PRIORITY.load(Ordering::Acquire);
    // SAFETY: the owner is a task, and it changes only itself.
    unsafe {
        if on && usual == 0 {
            let before = nuttx_set_own_priority(MUSIC_FIRST);
            USUAL_PRIORITY.store(before, Ordering::Release);
        } else if !on && usual != 0 {
            nuttx_set_own_priority(usual);
            USUAL_PRIORITY.store(0, Ordering::Release);
        }
    }
}

/// Runs `f` with the music's own priority. For the page, which has 102, whenever it holds
/// the core: the music has to wait for it then, so the band's program for the phone (105)
/// and the display's task (104) must not push the page aside meanwhile.
pub fn undisturbed<R>(f: impl FnOnce() -> R) -> R {
    // SAFETY: a task changes only itself, and has its old priority back at the end.
    let before = unsafe { nuttx_set_own_priority(MUSIC_FIRST) };
    let result = f();
    unsafe { nuttx_set_own_priority(before) };
    result
}

/// Bluetooth was switched off and on, and its owner is a new task.
pub fn owner_is_new() {
    USUAL_PRIORITY.store(0, Ordering::Release);
    look_again();
}

/// The headphones are ready for music.
pub fn ready(core: &mut Core) {
    music_first(true);
    rate::forget_ceiling();
    audio_stream::forget_trouble();
    LONGEST_BUSY.store(0, Ordering::Release);
    transport::RESTARTS.store(0, Ordering::Release);
    transport::forget_air();
    touch_report_anew();
    core.playback.bad_seconds = 0;
    if core.playback.starting() {
        core.controller.model.stream = StreamState::Starting;
        wake();
    }
}

/// The headphones, or the way to them, are gone.
pub fn lost(core: &mut Core) {
    let mut position = position_ms(core);
    if core.playback.player.state() == State::Playing
        && let Some((song, at_ms)) = still_heard(core)
    {
        core.playback.player.back_to(song);
        position = at_ms;
    }
    core.playback.ending = None;
    core.playback.next = Next::Nothing;
    core.playback.handed_ms = None;
    core.playback.reserve.clear();
    let _ = core.playback.player.lost(position);
    wake();
}

/// The Bluetooth owner tells that the headphones are gone. The files are closed right
/// here: if Bluetooth was switched off, it will not run again.
pub fn cut_off(core: &mut Core) {
    lost(core);
    tidy(core);
}

/// The connection is gone. A song that waits for the new one goes on waiting.
pub fn link_closed(core: &mut Core) {
    music_first(false);
    if !(core.playback.called_anew && core.playback.starting()) {
        cut_off(core);
    }
}

/// A song waits for headphones, and nothing is on its way to them.
pub fn stranded(core: &Core) -> bool {
    let model = &core.controller.model;
    core.playback.starting()
        && model.connected.is_none()
        && matches!(
            model.connection,
            ConnectionState::Disconnected | ConnectionState::Failed
        )
}

/// Keeps a waiting song from being stranded; the page asks twice a second.
/// Answers whether the headphones are being called again.
///
/// Bluetooth can be busy for a moment: right after the band started, or while
/// an old connection is cleared away.
pub fn call_again(core: &mut Core) -> bool {
    look_for_answer(core);
    look_for_connection(core);
    if !stranded(core) {
        return false;
    }
    let call = core::mem::take(&mut core.playback.call)
        || runtime().last_error.load(Ordering::Acquire) == ERRNO_EBUSY;
    if call && core.playback.retries < CALLS {
        core.playback.retries += 1;
        runtime().last_error.store(0, Ordering::Release);
        let _ = core.controller.reconnect();
        return true;
    }
    // They could not be reached.
    lost(core);
    false
}

/// The stream should be running by now, but a question to the headphones is
/// still open. Only a new connection helps then: once by itself, with the same
/// song, and after that it is up to the listener.
fn look_for_answer(core: &mut Core) {
    let Some(since) = core.playback.handed_ms else {
        return;
    };
    if now_ms().wrapping_sub(since) < ANSWER_MS {
        return;
    }
    core.playback.handed_ms = None;
    if core.playback.player.state() != State::Playing {
        return; // Nobody waits for music.
    }
    let at_ms = core.playback.at_ms;
    let song = core.playback.player.current();
    let again = !core.playback.called_anew;
    // This is the page's task.
    audio_stream::halt_later(core);
    core.playback.reserve.clear();
    let _ = transport::disconnect();
    if again && let Some(song) = song {
        core.playback.called_anew = true;
        core.playback.retries = 0;
        core.playback.next = Next::Start {
            song,
            at_ms,
            how: How::Follow,
        };
        // The old connection has to be cleared away first; `call_again` waits.
        core.playback.call = true;
    } else {
        lost(core);
        core.playback.error = ERR_REMOTE;
    }
}

/// Headphones that take the call but never answer would stay "connecting".
fn look_for_connection(core: &mut Core) {
    if !matches!(
        core.controller.model.connection,
        ConnectionState::Connecting | ConnectionState::Configuring
    ) {
        core.playback.connecting_ms = None;
        return;
    }
    let now = now_ms();
    let since = *core.playback.connecting_ms.get_or_insert(now);
    if now.wrapping_sub(since) >= CONNECT_MS {
        core.playback.connecting_ms = None;
        lost(core);
        let _ = transport::disconnect();
        core.playback.error = ERR_REMOTE;
    }
}

/// A button on the headphones themselves, or one of them left an ear.
pub fn remote(core: &mut Core, control: MediaControl) {
    let playing = core.playback.player.state() == State::Playing || still_heard(core).is_some();
    match control {
        // Taking an earbud out while the music is paused must not start it.
        MediaControl::Pause if !playing => {}
        // Simple headphones send Play every time. The others know the state.
        MediaControl::Play if playing && core.avrcp.playback_watched() => {}
        MediaControl::Play | MediaControl::Pause => act(core, |player, at| player.toggle(at)),
        MediaControl::Next => act(core, |player, _| player.next()),
        MediaControl::Previous => act(core, |player, at| player.previous(at)),
    }
}

/// Called with every packet; does its work once a second.
pub fn heartbeat(core: &mut Core) {
    core.playback.handed_ms = None;
    let now = now_ms();
    if now.wrapping_sub(LAST_BEAT.load(Ordering::Acquire)) < 1000 {
        return;
    }
    LAST_BEAT.store(now, Ordering::Release);
    watch_radio(core);
    // At a change of songs the sleep timer waits until the new one can be heard.
    if still_heard(core).is_none() {
        act(core, |player, at| player.tick(now, at));
    }
}

/// Several bad seconds close together: a lower quality is better than holes.
fn watch_radio(core: &mut Core) {
    let slow = audio_stream::falls_behind(delay_ms(core));
    let stuck = transport::radio_stalled();
    let playback = &mut *core.playback;
    if !stuck && !slow {
        playback.bad_seconds = playback.bad_seconds.saturating_sub(1);
        return;
    }
    let trouble = if slow { TOO_SLOW } else { TROUBLE };
    playback.bad_seconds = playback.bad_seconds.saturating_add(trouble);
    if playback.bad_seconds >= TOO_MUCH {
        playback.bad_seconds = 0;
        // The next packet has it already.
        rate::lower();
    }
}

/// The current song's number in the library.
fn current(core: &Core) -> Option<u16> {
    let playback = &*core.playback;
    playback.queue.song(playback.player.current()?)
}

/// The rules' current song: where it is, and what makes it that song.
pub fn current_song(core: &Core) -> Option<(Place, u64)> {
    song_and_key(core, core.playback.player.current())
}

/// The same for any song of the queue.
fn song_and_key(core: &Core, song: Option<u16>) -> Option<(Place, u64)> {
    let playback = &*core.playback;
    let (library, song) = (&playback.library, playback.queue.song(song?)?);
    Some((
        library.place(song)?,
        *library.keys().get(usize::from(song))?,
    ))
}

/// Whether a file may still be open that belongs to none of the songs the player knows.
/// After [`use_library`] that ends within moments: the Bluetooth owner closes them.
pub fn holds_unknown(core: &Core) -> bool {
    let playback = &*core.playback;
    let (library, reserve) = (&playback.library, &playback.reserve);
    let unknown =
        |song: Option<Opened>| song.is_some_and(|song| library.number_of(&song.place).is_none());
    reserve.has_unneeded() || unknown(reserve.song()) || unknown(reserve.next())
}

/// What was going on before the band restarted.
pub struct Before {
    pub list: Source,
    /// The song's place and its key.
    pub song: Option<(Place, u64)>,
    pub orders: [Order; SOURCES],
}

/// The first look at the songs after a restart: goes on with the list and the
/// song from before it. `songs` are those of that list.
pub fn begin(
    core: &mut Core,
    library: &Library,
    before: &Before,
    songs: impl Iterator<Item = u16>,
    seed: u32,
) {
    let playback = &mut *core.playback;
    playback.ending = None;
    playback.library.copy_from(library);
    playback.look = playback.look.wrapping_add(1);
    playback.orders = before.orders;
    playback.queue.fill(before.list, songs);
    if playback.queue.songs().is_empty() {
        playback.queue.fill(Source::Local, 0..library.songs());
    }
    playback.follow_order();
    let now = before.song.and_then(|(place, key)| match key {
        0 => library.number_of(&place),
        key => library.look_up(&place, key),
    });
    let now = now.and_then(|song| playback.queue.find(song));
    settle(core, before.song.is_some(), now, seed);
}

/// Takes over a fresh look at the songs. If the current one is gone, another one takes
/// its place, but does not start: the one after it if it was `deleted`, else the first.
/// Then this answers from which list the lost one was played, and what it was doing.
pub fn use_library(
    core: &mut Core,
    library: &Library,
    deleted: bool,
    seed: u32,
) -> Option<(Source, State)> {
    if *library == core.playback.library {
        return None;
    }
    let was = current(core);
    let playback = &mut *core.playback;
    // Its number may mean another song from now on.
    playback.ending = None;
    let doing = (playback.queue.source(), playback.player.state());
    let old = &playback.library;
    let now = was.and_then(|song| library.follow(old, song));
    // Some of those before it may be gone as well.
    let at = playback.player.current().filter(|_| deleted).unwrap_or(0);
    let stays = |at: &u16| {
        let song = playback.queue.song(*at);
        song.is_some_and(|song| library.follow(old, song).is_some())
    };
    let instead = (0..at).filter(stays).count() as u16;
    playback
        .queue
        .follow(library.songs(), |song| library.follow(old, song));
    playback.library.copy_from(library);
    playback.look = playback.look.wrapping_add(1);
    // The song that was opened ahead may be one of those that are gone.
    playback.reserve.forget_next();
    wake();
    let playback = &mut *core.playback;
    if playback.queue.songs().is_empty() {
        playback.queue.fill(Source::Local, 0..library.songs());
        playback.follow_order();
    }
    let now = now.and_then(|song| playback.queue.find(song));
    if now.is_none() && was.is_some() {
        // Not somewhere inside another song.
        act(core, |player, _| player.stop());
        settle(core, true, Some(instead), seed);
        Some(doing)
    } else {
        settle(core, was.is_some(), now, seed);
        None
    }
}

/// The playlist that plays may have changed; `songs` are the ones that are in it now. A song that
/// is still in it goes on without a break. If it was taken out, the next one takes over. Without
/// any song left the music ends, and all songs of the band are the list again.
pub fn use_list(core: &mut Core, songs: impl Iterator<Item = u16> + Clone, seed: u32) {
    let was = current(core);
    let playback = &mut *core.playback;
    let (old, list) = (&playback.queue, playback.queue.source());
    if list == Source::Local || old.songs().iter().copied().eq(songs.clone()) {
        return;
    }
    let mut new = Queue::new();
    new.fill(list, songs);
    // Its number may mean another song from now on.
    playback.ending = None;
    let count = new.songs().len() as u16;
    if count == 0 {
        act(core, |player, _| player.stop());
        let playback = &mut *core.playback;
        let all = 0..playback.library.songs();
        playback.queue.fill(Source::Local, all);
        playback.follow_order();
        let now = was.and_then(|song| playback.queue.find(song));
        return settle(core, was.is_some(), now, seed);
    }
    let what = playback
        .player
        .list_changed(count, |at| new.find(old.song(at)?));
    playback.queue = new;
    renumber(playback);
    carry_out(core, what, How::Jump);
}

/// The current song has another number, so the start that was noted for it needs that one.
fn renumber(playback: &mut Session) {
    let current = playback.player.current();
    if let (Next::Start { song, .. }, Some(now)) = (&mut playback.next, current) {
        *song = now;
    }
}

/// Tells the rules about the queue, and which of its songs is the current one.
fn settle(core: &mut Core, had_one: bool, now: Option<u16>, seed: u32) {
    let songs = core.playback.queue.songs().len() as u16;
    let now = match now {
        Some(song) if song < songs => Some(song),
        // The song is gone. A number that no song has tells the rules to begin
        // at the top, and not at the old place in another song.
        _ if had_one => Some(songs),
        _ => None,
    };
    act(core, |player, _| player.library(songs, now, seed));
    renumber(&mut core.playback);
}

/// A song was tapped in a list: from now on this list plays.
pub fn play_from(
    core: &mut Core,
    list: Source,
    songs: impl Iterator<Item = u16> + Clone,
    at: u16,
    seed: u32,
) {
    let playback = &mut *core.playback;
    playback.ending = None;
    let queue = &mut playback.queue;
    if queue.source() != list || !queue.songs().iter().copied().eq(songs.clone()) {
        queue.fill(list, songs);
        let count = queue.songs().len() as u16;
        playback.follow_order();
        let _ = playback.player.library(count, Some(at), seed);
    }
    act(core, |player, _| player.play(at));
}

/// What the headphones agreed to, while they are connected.
pub fn agreed(core: &Core) -> Option<(u8, bool)> {
    (core.controller.model.connection == ConnectionState::Ready
        && transport::stream_is_set_up(core))
    .then(|| {
        let sbc = &core.source.selected_sbc;
        let quality = rate::playback_bitpool(sbc.minimum_bitpool, sbc.maximum_bitpool);
        (quality, sbc.joint())
    })
}
