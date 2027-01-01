//! Calls that come after a time. Shared by all bands.

use super::*;
use core::cell::UnsafeCell;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

// ---------------------------------------------------------------------------
// Timers
// ---------------------------------------------------------------------------
//
// The firmware has Bluetooth timers of its own (0x0c4e5650), but those are late
// just when it matters. Each is a POSIX timer that ends with a call of a
// function (0x0c3c19e0), which only passes the call on to the Bluetooth owner.
// The system makes such calls on its low-priority worker, "lpwork" (90), and
// that one gets no turn while the UI task (102) draws: every page that opened
// held up the music by 0.2 to 0.5 s. "hpwork" (224) takes the same kind of
// jobs. So timers are kept here, end there, and are passed on the same way.

/// Queues a job for "hpwork" with `work_queue`, which has 67 callers. The delay
/// counts ticks of 100 us: drivers divide their interval in us by 100, as at
/// 0x0c0f480c. A job that still waits is taken back first. The job's record is
/// 32 bytes, all zero in the beginning; the function to call is at 0x18.
unsafe fn queue_job(
    job: *mut [u32; 8],
    run: extern "C" fn(*mut c_void),
    argument: *mut c_void,
    delay_ms: u32,
) {
    const HPWORK: i32 = 0;
    const TICKS_PER_MS: u64 = 10;
    type Run = extern "C" fn(*mut c_void);
    // It answers 0 whatever happens.
    call!(
        WORK_QUEUE,
        unsafe extern "C" fn(i32, *mut [u32; 8], Run, *mut c_void, u64) -> i32,
        HPWORK,
        job,
        run,
        argument,
        u64::from(delay_ms) * TICKS_PER_MS
    );
}

/// One call to come. Whoever takes the handle out owns the argument. The PC
/// tests read this from memory.
#[repr(C)]
struct Timer {
    /// The system links these records into its own lists, also from interrupts.
    job: UnsafeCell<[u32; 8]>,
    /// 0 while free, [`CHANGING`] for a moment, otherwise the handle: a serial
    /// number, and in the lowest byte the place in [`TIMERS`], counted from 1.
    handle: AtomicU32,
    owner: AtomicPtr<c_void>,
    run: AtomicPtr<c_void>,
    argument: AtomicPtr<c_void>,
    event: AtomicU32,
}

// SAFETY: `job` is only passed on to the system, which guards it; the rest is
// atomic.
unsafe impl Sync for Timer {}
/// The module never has more than about ten at a time.
const TIMERS_MAX: usize = 24;
const CHANGING: u32 = 0xff;

static TIMERS: [Timer; TIMERS_MAX] = [const {
    Timer {
        job: UnsafeCell::new([0; 8]),
        handle: AtomicU32::new(0),
        owner: AtomicPtr::new(null_mut()),
        run: AtomicPtr::new(null_mut()),
        argument: AtomicPtr::new(null_mut()),
        event: AtomicU32::new(0),
    }
}; TIMERS_MAX];

static SERIAL: AtomicU32 = AtomicU32::new(0);

fn timer(handle: u32) -> Option<&'static Timer> {
    TIMERS.get((handle as usize & 0xff).wrapping_sub(1))
}

/// Ends a timer. None if somebody else already did.
fn take(handle: u32) -> Option<(*mut c_void, *mut c_void)> {
    let timer = timer(handle)?;
    timer
        .handle
        .compare_exchange(handle, CHANGING, Ordering::AcqRel, Ordering::Acquire)
        .ok()?;
    let run = timer.run.load(Ordering::Relaxed);
    let argument = timer.argument.load(Ordering::Relaxed);
    timer.handle.store(0, Ordering::Release);
    Some((run, argument))
}

/// On "hpwork": the time is up.
extern "C" fn timer_ended(handle: *mut c_void) {
    let Some(timer) = timer(handle as usize as u32) else {
        return;
    };
    let owner = timer.owner.load(Ordering::Acquire);
    let event = timer.event.load(Ordering::Acquire) as u8;
    // If it was cancelled just now, the owner will find nothing under the handle.
    unsafe {
        if owner == bt_l2cap_owner() {
            let dropped = timer_dropped as *const () as *mut c_void;
            bt_queue_external(owner, timer_call, dropped, handle, event);
        } else {
            timer_dropped(0, 0, handle);
        }
    }
}

/// In the Bluetooth owner.
extern "C" fn timer_call(owner: i32, event: i32, handle: *mut c_void) -> i32 {
    let Some((run, argument)) = take(handle as usize as u32) else {
        return 0;
    };
    // SAFETY: `bt_timer_add` was given a function of this type.
    let run: QueueWork = unsafe { core::mem::transmute(run) };
    run(owner, event, argument)
}

/// Bluetooth was switched off in between. The firmware drops its own timers
/// then, too: it frees the argument and calls nobody.
extern "C" fn timer_dropped(_owner: i32, _event: i32, handle: *mut c_void) -> i32 {
    if let Some((_, argument)) = take(handle as usize as u32) {
        unsafe { bt_free(argument) };
    }
    0
}

/// Calls `run` once in the Bluetooth owner, with the owner, the event and the
/// argument, which must be NULL or come from [`bt_alloc`]. Answers a handle, or
/// 0 if that is not possible; then the argument still belongs to the caller.
pub unsafe fn bt_timer_add(
    owner: *mut c_void,
    delay_ms: u32,
    event: u8,
    run: *mut c_void,
    argument: *mut c_void,
    tag: *const u8,
    flags: u32,
) -> u32 {
    if owner.is_null() {
        return 0;
    }
    if fw::WORK_QUEUE == 0 && fw::TIMERS_HAVE_NAMES {
        type Add = unsafe extern "C" fn(
            *mut c_void,
            u32,
            u8,
            *mut c_void,
            *mut c_void,
            *const u8,
            u32,
        ) -> u32;
        return call!(
            BT_TIMER_ADD,
            Add,
            owner,
            delay_ms,
            event,
            run,
            argument,
            tag,
            flags
        );
    }
    if fw::WORK_QUEUE == 0 {
        return call!(
            BT_TIMER_ADD,
            unsafe extern "C" fn(*mut c_void, u32, u8, *mut c_void, *mut c_void, u32) -> u32,
            owner,
            delay_ms,
            event,
            run,
            argument,
            flags
        );
    }
    let free = |(_, timer): &(usize, &Timer)| {
        let claim = timer
            .handle
            .compare_exchange(0, CHANGING, Ordering::AcqRel, Ordering::Relaxed);
        claim.is_ok()
    };
    let Some((place, timer)) = TIMERS.iter().enumerate().find(free) else {
        return 0;
    };
    let handle = SERIAL.fetch_add(1, Ordering::Relaxed) << 8 | (place as u32 + 1);
    timer.owner.store(owner, Ordering::Relaxed);
    timer.run.store(run, Ordering::Relaxed);
    timer.argument.store(argument, Ordering::Relaxed);
    timer.event.store(event.into(), Ordering::Relaxed);
    timer.handle.store(handle, Ordering::Release);
    // Callers rely on it: never before this function has returned.
    let delay_ms = delay_ms.max(1);
    unsafe {
        queue_job(
            timer.job.get(),
            timer_ended,
            handle as usize as *mut c_void,
            delay_ms,
        )
    };
    handle
}

/// Takes a timer back, frees its argument and clears the handle.
pub unsafe fn bt_timer_cancel(handle: *mut u32) -> i32 {
    if fw::WORK_QUEUE == 0 {
        call!(BT_TIMER_CANCEL, unsafe extern "C" fn(*mut u32), handle);
        return 0;
    }
    let canceled = unsafe { handle.replace(0) };
    if let Some((_, argument)) = take(canceled) {
        unsafe { bt_free(argument) };
    }
    0
}
