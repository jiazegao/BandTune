//! Talks with the AstroBox plugin and takes in songs from it: connects `band_upload` to this
//! band.
//!
//! The Supervisor hands over the phone's messages on the UI task, also while the
//! screen is off and before the player was ever opened. Everything here stays on
//! that task, and nothing here touches Bluetooth: the answers go into a queue that
//! the Supervisor empties from the Bluetooth side.

use core::ffi::{CStr, c_void};
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU32, Ordering};

use crate::band::*;
use band_player_core::library::{self, HEADER, RECORD};
use band_upload::receiver::{Band, FULL_PACE, Receiver, WINDOW, Window};
use band_upload::remote::Remote;
use band_upload::wire::{Change, Edit, Entry, Headset, Link, Marks, Outcome, Settings, Wish};
use canopus_abi::{CONNECT_BINARY, CanopusContext, ContextV1, SVC_TIME, services_has};
use canopus_runtime::connect::{self, Delivery};

use super::audio_stream;
use super::player_ui::{self, remote};
use crate::band::screen as firmware;

/// The player's own songs. Song packs lie in the folders of their watch faces.
const FOLDER: &str = "/data/band_player";
/// What the marks of its songs call it, see `band_upload::wire::mark`.
const FOLDER_NAME: &str = "own";
const PACKS: &str = "/data/app/watchface/market";
/// With less free storage the band refuses every watch face, and with it any newer
/// version of this player: it wants 57.7 MB.
const KEEP_FREE: u64 = 64_000_000;
/// While music plays, the headphones need their share of the radio and the processor. On a
/// real band 2 messages under way carry 11 to 14 KB/s, 4 about 20, and 15 without music 40
/// to 60.
const PACE_WITH_MUSIC: u8 = 4;
/// While the screen is on. The band's program for the phone (105) goes before the task
/// that draws (102) and needs about 12 ms of the processor for each message; with 4 under
/// way scrolling is only about half as smooth on a real band.
const PACE_WITH_SCREEN: u8 = 3;
const PACE_WITH_BOTH: u8 = 1;
/// Between two songs, and while a stream is started anew, no music flows for a moment. It
/// needs its share all the more right after that.
const MUSIC_LASTS_MS: u32 = 5_000;
/// After the music was late: one piece at a time, for so long.
const CALM_MS: u32 = 10_000;
/// How long an interrupted song waits for its rest.
const PATIENCE_MS: u32 = 10 * 60 * 1000;
const WATCH_MS: u32 = 10_000;

const NOT_THERE: i32 = -2;
const NO_SPACE: i32 = -28;
const READ_ONLY: i32 = -30;
const CREATE: i32 = O_RDWR | 1 << 2 | 1 << 5;

static CONTEXT: AtomicPtr<ContextV1> = AtomicPtr::new(core::ptr::null_mut());
static mut RECEIVER: Receiver<File> = Receiver::new();
static mut RECORD_BUFFER: [u8; RECORD] = [0; RECORD];

static TIMER: AtomicI32 = AtomicI32::new(-1);
static WATCHING: AtomicBool = AtomicBool::new(false);
static LAST_BYTES: AtomicU32 = AtomicU32::new(0);
static LAST_CHANGE_MS: AtomicU32 = AtomicU32::new(0);
static LAST_DELAY: AtomicU32 = AtomicU32::new(0);
static CALM_UNTIL_MS: AtomicU32 = AtomicU32::new(0);
static ARRIVED: AtomicU32 = AtomicU32::new(0);
/// Everything is being deleted, or was. Nothing new may come until the band restarts.
static CLOSED: AtomicBool = AtomicBool::new(false);
/// The receiver deals with a message. Deleting songs can wait for the player, and the
/// timers go on meanwhile.
static TAKING: AtomicBool = AtomicBool::new(false);

/// Starts listening. Call it once, when the module is activated. Without the
/// Supervisor's CanopusConnect the player simply gets no songs this way.
///
/// # Safety
/// `ctx` must be the context the Supervisor passed to activation.
pub unsafe fn start(ctx: *const ContextV1) {
    CONTEXT.store(ctx.cast_mut(), Ordering::Release);
    // Should the module have been stopped before without being unloaded: the Supervisor
    // took its timer and its memory back then, so nothing from that time counts.
    *receiver() = Receiver::new();
    TIMER.store(-1, Ordering::Release);
    WATCHING.store(false, Ordering::Release);
    receiver().tidy(&mut Here);
    let _ = connect::listen(ctx.cast(), message, core::ptr::null_mut());
}

/// Drops what is under way, and takes in nothing more.
pub fn close() {
    CLOSED.store(true, Ordering::Release);
    receiver().abandon(&mut Here);
}

/// Counts the songs that have arrived. When it changes, there are new ones.
pub fn arrived() -> u32 {
    ARRIVED.load(Ordering::Acquire)
}

fn receiver() -> &'static mut Receiver<File> {
    // SAFETY: only the UI task gets here, and no caller holds it while calling
    // another one.
    unsafe { &mut *core::ptr::addr_of_mut!(RECEIVER) }
}

fn now_ms() -> u32 {
    audio_stream::monotonic_ms().unwrap_or(0)
}

unsafe extern "C" fn message(
    _ctx: *const ContextV1,
    kind: u32,
    data: *const c_void,
    len: u32,
    _user: *mut c_void,
) {
    if kind != CONNECT_BINARY || data.is_null() {
        return;
    }
    // SAFETY: the Supervisor's buffer stays as it is until this returns.
    let bytes = unsafe { core::slice::from_raw_parts(data.cast::<u8>(), len as usize) };
    let receiver = receiver();
    let before = receiver.songs_taken();
    TAKING.store(true, Ordering::Release);
    receiver.take(&mut Here, bytes);
    TAKING.store(false, Ordering::Release);
    ARRIVED.fetch_add(
        receiver.songs_taken().wrapping_sub(before),
        Ordering::AcqRel,
    );
    if receiver.progress().is_some() && !WATCHING.load(Ordering::Acquire) {
        watch();
    }
}

// ---- a transfer that nobody continues ----

/// Looks after the transfer every few seconds. If there is no timer, the next
/// transfer or the next start cleans up instead.
fn watch() {
    let ctx = CONTEXT.load(Ordering::Acquire).cast_const();
    // SAFETY: the context and its tables stay valid while the module is loaded.
    unsafe {
        let Some(time) = ctx
            .cast::<CanopusContext>()
            .as_ref()
            .and_then(|c| c.time.as_ref())
        else {
            return;
        };
        let mut timer = TIMER.load(Ordering::Acquire);
        if timer < 0 {
            timer = (time.timer_create)(ctx, WATCH_MS, 1, watch_tick, core::ptr::null_mut());
            if timer < 0 {
                return;
            }
            if services_has(ctx, SVC_TIME, 2) {
                (time.timer_set_background)(ctx, timer, 1);
            }
            TIMER.store(timer, Ordering::Release);
        }
        LAST_CHANGE_MS.store(now_ms(), Ordering::Release);
        WATCHING.store((time.timer_start)(ctx, timer) >= 0, Ordering::Release);
    }
}

unsafe extern "C" fn watch_tick(ctx: *const ContextV1, timer: i32, _user: *mut c_void) {
    if TAKING.load(Ordering::Acquire) {
        return;
    }
    let receiver = receiver();
    if let Some((have, _)) = receiver.progress() {
        if LAST_BYTES.swap(have, Ordering::AcqRel) != have {
            LAST_CHANGE_MS.store(now_ms(), Ordering::Release);
            return;
        }
        if now_ms().wrapping_sub(LAST_CHANGE_MS.load(Ordering::Acquire)) < PATIENCE_MS {
            return;
        }
        receiver.abandon(&mut Here);
    }
    WATCHING.store(false, Ordering::Release);
    // SAFETY: as in `watch`, which made this timer.
    unsafe {
        if let Some(time) = ctx
            .cast::<CanopusContext>()
            .as_ref()
            .and_then(|c| c.time.as_ref())
        {
            (time.timer_stop)(ctx, timer);
        }
    }
}

// ---- files ----

/// An open file. Deliberately without `Drop`: the receiver closes what it opens and
/// wants to know whether that worked.
struct File(i32);

struct Path {
    bytes: [u8; 64],
    len: usize,
}

impl Path {
    fn new(text: core::fmt::Arguments) -> Self {
        let mut path = Self {
            bytes: [0; 64],
            len: 0,
        };
        let _ = path.write_fmt(text);
        path
    }

    fn own(name: &str) -> Self {
        Self::new(format_args!("{FOLDER}/{name}"))
    }

    fn as_ptr(&self) -> *const u8 {
        self.bytes.as_ptr()
    }
}

impl Write for Path {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.len + text.len();
        // One byte stays free for the zero.
        if end >= self.bytes.len() {
            return Err(core::fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// The band's functions answer -1 and leave the reason in `errno`.
fn check(result: i32) -> Result<i32, i32> {
    if result >= 0 {
        return Ok(result);
    }
    let error = unsafe { get_errno() };
    Err(if error > 0 { -error } else { result })
}

fn open(path: &Path, flags: i32) -> Result<File, i32> {
    check(unsafe { nuttx_create(path.as_ptr(), flags, 0o600) }).map(File)
}

/// Shows every song of one folder's list, in its order.
fn read_list(list: &Path, folder: &str, see: &mut dyn FnMut(&Entry, &[u8; RECORD], &str)) {
    let Ok(mut file) = open(list, O_RDONLY) else {
        return;
    };
    // SAFETY: only the UI task gets here, and `see` does not lead back.
    let buffer = unsafe { &mut *core::ptr::addr_of_mut!(RECORD_BUFFER) };
    let mut header = [0; HEADER];
    let read = Here.read(&mut file, &mut header) == Ok(HEADER);
    let songs = library::read_header(&header)
        .filter(|_| read)
        .map_or(0, |pack| pack.songs);
    for _ in 0..songs {
        if Here.read(&mut file, buffer) != Ok(RECORD) {
            break;
        }
        // None for a deleted song, too.
        if let Some(song) = library::read_record(buffer) {
            let entry = Entry {
                mark: 0,
                length_ms: song.length_ms,
                bytes: song.bytes,
                own: folder == FOLDER_NAME,
                title: song.title,
                artist: song.artist,
            };
            see(&entry, buffer, folder);
        }
    }
    let _ = Here.close(file);
}

// ---- the band ----

struct Here;

impl Remote for Here {
    fn settings(&mut self) -> Result<Settings, Outcome> {
        remote::settings()
    }

    fn change(&mut self, change: Change) -> Result<(), Outcome> {
        remote::change(change)
    }

    fn headphones(&mut self, see: &mut dyn FnMut(&Headset)) -> Result<Link, Outcome> {
        remote::headphones(see)
    }

    fn wish(&mut self, wish: Wish) -> Result<(), Outcome> {
        remote::wish(wish)
    }

    fn playlist(&mut self, list: u8) -> Result<&[u64], Outcome> {
        remote::playlist(list)
    }

    fn edit(&mut self, list: u8, edit: Edit) -> Result<(), Outcome> {
        remote::edit(list, edit)
    }
}

impl Band for Here {
    type File = File;

    fn create(&mut self, name: &str) -> Result<File, i32> {
        if CLOSED.load(Ordering::Acquire) {
            return Err(READ_ONLY);
        }
        let path = Path::own(name);
        match open(&path, CREATE) {
            Err(NOT_THERE) => {
                check(unsafe { nuttx_mkdir(Path::new(format_args!("{FOLDER}")).as_ptr(), 0o777) })?;
                open(&path, CREATE)
            }
            result => result,
        }
    }

    fn open(&mut self, name: &str) -> Result<Option<File>, i32> {
        match open(&Path::own(name), O_RDWR) {
            Ok(file) => Ok(Some(file)),
            Err(NOT_THERE) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn seek(&mut self, file: &mut File, to: u32) -> Result<(), i32> {
        let to = i64::from(to);
        if unsafe { nuttx_lseek(file.0, to, 0) } == to {
            Ok(())
        } else {
            Err(check(-1).unwrap_err())
        }
    }

    fn read(&mut self, file: &mut File, buffer: &mut [u8]) -> Result<usize, i32> {
        let mut done = 0;
        while done < buffer.len() {
            let rest = &mut buffer[done..];
            let (to, len) = (rest.as_mut_ptr().cast(), rest.len() as u32);
            match check(unsafe { nuttx_read(file.0, to, len) })? {
                0 => break,
                read => done += read as usize,
            }
        }
        Ok(done)
    }

    fn write(&mut self, file: &mut File, bytes: &[u8]) -> Result<(), i32> {
        let mut done = 0;
        while done < bytes.len() {
            let rest = &bytes[done..];
            let (from, len) = (rest.as_ptr().cast(), rest.len() as u32);
            match check(unsafe { nuttx_write(file.0, from, len) })? {
                0 => return Err(NO_SPACE),
                written => done += written as usize,
            }
        }
        Ok(())
    }

    fn sync(&mut self, file: &mut File) -> Result<(), i32> {
        check(unsafe { nuttx_fsync(file.0) }).map(drop)
    }

    fn close(&mut self, file: File) -> Result<(), i32> {
        check(unsafe { nuttx_close(file.0) }).map(drop)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), i32> {
        let (from, to) = (Path::own(from), Path::own(to));
        check(unsafe { nuttx_rename(from.as_ptr(), to.as_ptr()) }).map(drop)
    }

    fn remove(&mut self, name: &str) -> Result<(), i32> {
        match check(unsafe { nuttx_unlink(Path::own(name).as_ptr()) }) {
            Ok(_) | Err(NOT_THERE) => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn free(&mut self) -> Result<u64, i32> {
        let mut info = StorageInfo::default();
        // SAFETY: the path ends in a zero, and the firmware fills the 64 bytes.
        check(unsafe { nuttx_statfs(c"/data".as_ptr().cast(), &mut info) })?;
        let free = info.available.min(info.blocks) * u64::from(info.block);
        Ok(free.saturating_sub(KEEP_FREE))
    }

    fn window(&mut self) -> Option<&'static mut Window> {
        let ctx = CONTEXT.load(Ordering::Acquire).cast_const();
        // SAFETY: a fresh block of zeros of exactly this size, or nothing.
        unsafe {
            let memory = ctx.cast::<CanopusContext>().as_ref()?.mem.as_ref()?;
            (memory.calloc)(ctx, 1, WINDOW as u32)
                .cast::<Window>()
                .as_mut()
        }
    }

    fn give_back(&mut self, window: &'static mut Window) {
        let ctx = CONTEXT.load(Ordering::Acquire).cast_const();
        // SAFETY: it came from `window`, and the receiver has let go of it.
        unsafe {
            let context = ctx.cast::<CanopusContext>().as_ref();
            if let Some(memory) = context.and_then(|context| context.mem.as_ref()) {
                (memory.free)(ctx, core::ptr::from_mut(window).cast());
            }
        }
    }

    fn say(&mut self, message: &[u8]) -> bool {
        let ctx = CONTEXT.load(Ordering::Acquire);
        connect::send_binary(ctx.cast_const().cast(), message) == Ok(Delivery::Queued)
    }

    #[inline(never)] // The PC tests ask it, too.
    fn pace(&mut self) -> u8 {
        // SAFETY: on the UI task.
        let lit = unsafe { firmware::screen_state() } == firmware::SCREEN_ON;
        if !audio_stream::sent_within(MUSIC_LASTS_MS) {
            return if lit { PACE_WITH_SCREEN } else { FULL_PACE };
        }
        // They only grow while the headphones stay connected.
        let delay = audio_stream::gaps()
            .wrapping_add(audio_stream::diagnostic_pacing_lag_ms())
            .wrapping_add(audio_stream::deepest_dip_ms());
        let now = now_ms();
        if LAST_DELAY.swap(delay, Ordering::AcqRel) < delay {
            CALM_UNTIL_MS.store(now.wrapping_add(CALM_MS), Ordering::Release);
        }
        let calm = CALM_UNTIL_MS.load(Ordering::Acquire).wrapping_sub(now);
        if lit || calm != 0 && calm <= CALM_MS {
            PACE_WITH_BOTH
        } else {
            PACE_WITH_MUSIC
        }
    }

    fn playable(&self, record: &[u8; RECORD]) -> bool {
        library::read_record(record).is_some()
    }

    fn version(&self) -> &str {
        env!("PLAYER_VERSION")
    }

    fn delete(&mut self, marks: Marks) -> Result<u32, i32> {
        player_ui::delete_marked(marks)
    }

    fn each_song(&mut self, see: &mut dyn FnMut(&Entry, &[u8; RECORD], &str)) {
        read_list(&Path::own("songs.bin"), FOLDER_NAME, see);
        let folder = unsafe { nuttx_opendir(Path::new(format_args!("{PACKS}")).as_ptr()) };
        while !folder.is_null() {
            let entry = unsafe { nuttx_readdir(folder) };
            if entry.is_null() {
                unsafe { nuttx_closedir(folder) };
                break;
            }
            // SAFETY: the firmware ends the name in a zero.
            let name = unsafe { CStr::from_ptr(entry.add(1).cast()) }
                .to_str()
                .unwrap_or("");
            if !name.is_empty() && name.len() < 16 && name.bytes().all(|byte| byte.is_ascii_digit())
            {
                read_list(
                    &Path::new(format_args!("{PACKS}/{name}/songs.bin")),
                    name,
                    see,
                );
            }
        }
    }
}
