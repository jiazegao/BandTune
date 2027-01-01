use super::*;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU32, Ordering};

// ---------------------------------------------------------------------------
// The touch chip
// ---------------------------------------------------------------------------
//
// The firmware's driver of the I2C buses ("chip/bes_i2c.c", 0x0c11f31c) waits for an answer
// by reading the chip's status again and again, until the chip's clock, 16384 a second, has
// counted 16000. For these 977 ms nobody below its priority gets a turn. The touch chip is
// asked by three tasks:
//
// - the display's task (104), about 20 times whenever the screen comes on. The power
//   manager calls it with interrupts held back (0x0c0f1f14), so if this one waits, the
//   whole band stands still, whatever priority the others have;
// - "hpwork" (224) for every touch. The timers of the music end there, too;
// - "lpwork" (90) every 5 seconds. The driver has no lock, and a read begins with emptying
//   the receive buffer (0x0c56e1fa): a touch that comes in after this task has asked and
//   before it has fetched its answer takes that answer away.
//
// On a real band this made four holes in the music of 897 to 985 ms, all when a tap was to
// wake the screen, and the screen stayed dark for as long. One answer that did not come
// gave the same numbers in the emulator. Why it does not come there is not known.
//
// The bus object points to a table of functions, and [`touch_guard`] puts another table
// there. With it an alarm ends a wait after 20 ms, and the drivers ask again by themselves,
// as they always did after 977. Should the chip need more time, a touch and the display get
// twice as much at each new try. Interrupts are let through for the alarm; only a touch still
// has to wait if the task held it back. And a task that asks has a higher priority than all
// others that do for as long as its question takes, about 0.3 ms: so they take turns.

/// `{transfer, reset, 0, 0}` in the flash; only this driver has it.
const BUS_TABLE: u32 = 0x2C64_2D00;
const BUS_TRANSFER: usize = 0x0C11_F31C;
const BUS_RESET: usize = 0x0C11_F2E8;
/// In the bus object: its number. Buses that are made of plain pins have 255.
const BUS_NUMBER: usize = 0x10;
/// One entry of 12 bytes for each of the chip's eight buses; it begins with the address of
/// the registers.
const BUS_CHIPS: usize = 0x0C79_2A28;
/// The two touch drivers in the firmware, for chips by Hynitron and Zinitix: the word that
/// points to the driver's record if the band has that chip, and where in the record its job
/// for "hpwork" is.
const TOUCH_DRIVERS: [(usize, usize); 2] = [(0x2009_679C, 0x58), (0x2009_6CDC, 0x80)];
const TOUCH_BUS: usize = 0x44;
/// "hpwork", the highest task that asks the touch chip, and one above it.
const TOUCH_TASK: u8 = 224;
const TOUCH_FIRST: u8 = 225;
const CHIP_CLOCK_HZ: u32 = 16_384;
/// Who asks: a touch, the display when the screen comes on, the check every 5 seconds. The
/// letters stand on the player's page.
const TOUCH: usize = 0;
const SCREEN: usize = 1;
const CHECK: usize = 2;
const LETTERS: [u8; 3] = *b"TSC";
/// An answer takes less than a millisecond. Each time a wait had to be ended, the next
/// question of the same kind may take twice as long, up to the second value; an answer ends
/// that. The check asks several times in a row, and with the guard above everybody else. If
/// the chip stays mute for longer, that must not cost the music anything.
const PATIENCE_MS: u32 = 20;
const MOST_PATIENCE_MS: [u32; 3] = [320, 320, 40];
type BusTransfer = unsafe extern "C" fn(*mut c_void, *mut BusMessage, i32) -> i32;
type BusReset = unsafe extern "C" fn(*mut c_void) -> i32;

/// What a driver hands to the bus: bytes to write, or room for an answer.
#[repr(C)]
struct BusMessage {
    hertz: u32,
    _address_and_flags: u32,
    _bytes: *mut u8,
    length: i32,
}

const _: () =
    assert!(core::mem::size_of::<usize>() != 4 || core::mem::size_of::<BusMessage>() == 16);

#[repr(C)]
struct BusTable(BusTransfer, BusReset, u32, u32);
static TOUCH_TABLE: BusTable = BusTable(touch_transfer, touch_reset, 0, 0);
/// One of the system's own timers ("wdog"): it calls its function in an interrupt.
#[repr(C, align(8))]
struct Alarm(UnsafeCell<[u32; 6]>);
// SAFETY: only the system uses what is in it, and it guards that itself.
unsafe impl Sync for Alarm {}
static TOUCH_ALARM: Alarm = Alarm(UnsafeCell::new([0; 6]));
static ALARM_IS_SET: AtomicU32 = AtomicU32::new(0);
/// The registers of the touch chip's bus, and the driver's job for "hpwork".
static TOUCH_REGISTERS: AtomicU32 = AtomicU32::new(0);
static TOUCH_JOB: AtomicU32 = AtomicU32::new(0);
/// When a task began to wait for the chip, by its clock; 0 while nobody does.
static ASKED_AT: AtomicU32 = AtomicU32::new(0);
/// The last question that was given up, by the same time.
static GIVEN_UP: AtomicU32 = AtomicU32::new(0);
/// How long the next question of each kind may take, without the time for its bytes, and
/// the present one.
static PATIENCE: [AtomicU32; 3] = [const { AtomicU32::new(PATIENCE_MS) }; 3];
static LIMIT: AtomicU32 = AtomicU32::new(PATIENCE_MS);
static TOUCHES_HELD: AtomicU32 = AtomicU32::new(0);
static WAITS_ENDED: AtomicU32 = AtomicU32::new(0);
static LONGEST_WAIT: AtomicU32 = AtomicU32::new(0);
/// Who asks now, and who asked when a wait was ended last: a letter.
static WHO_ASKS: AtomicU32 = AtomicU32::new(0);
static WHO_WAITED: AtomicU32 = AtomicU32::new(0);

/// What the guard has seen since [`touch_report_anew`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TouchReport {
    /// The guard is in place. If not, the numbers say nothing.
    pub guarded: bool,
    /// Touches that came in while another task asked the chip. Without the guard each of
    /// them could have taken that task's answer away.
    pub held: u32,
    /// Waits that the alarm had to end, and the letter of the task that waited last: `T` for
    /// a touch, `S` for the screen, `C` for the check every 5 seconds; 0 if there was none.
    pub ended: u32,
    pub who: u8,
    /// The longest that a task waited for the chip.
    pub longest_ms: u32,
}

pub fn touch_report() -> TouchReport {
    let longest = LONGEST_WAIT.load(Ordering::Acquire).min(CHIP_CLOCK_HZ * 60);
    TouchReport {
        guarded: TOUCH_JOB.load(Ordering::Acquire) != 0,
        held: TOUCHES_HELD.load(Ordering::Acquire),
        ended: WAITS_ENDED.load(Ordering::Acquire),
        who: WHO_WAITED.load(Ordering::Acquire) as u8,
        longest_ms: (longest * 1000).div_ceil(CHIP_CLOCK_HZ),
    }
}

pub fn touch_report_anew() {
    for number in [&TOUCHES_HELD, &WAITS_ENDED, &LONGEST_WAIT, &WHO_WAITED] {
        number.store(0, Ordering::Release);
    }
}

/// Puts the guard in front of the touch chip and answers whether it is there. It leaves
/// everything alone if the driver is not one it knows, or if its table is not the
/// firmware's own.
///
/// # Safety
/// The module must never be unloaded afterwards. Only from a task.
pub unsafe fn touch_guard() -> bool {
    let is_data = |address: u32| (0x2000_0000..0x2018_0000).contains(&address) && address % 4 == 0;
    let word = |address: usize| unsafe { core::ptr::read_volatile(address as *const u32) };
    for (driver, job) in TOUCH_DRIVERS {
        let record = word(driver);
        if !is_data(record) {
            continue;
        }
        let bus = word(record as usize + TOUCH_BUS);
        if !is_data(bus) {
            continue;
        }
        let (table, own) = (bus as usize as *mut u32, &raw const TOUCH_TABLE as u32);
        let now = word(bus as usize);
        if now == own {
            return true;
        }
        let functions = [word(BUS_TABLE as usize), word(BUS_TABLE as usize + 4)];
        if now != BUS_TABLE || functions != [BUS_TRANSFER as u32 | 1, BUS_RESET as u32 | 1] {
            continue;
        }
        let number = word(bus as usize + BUS_NUMBER) & 0xff;
        let registers = match number {
            0..8 => word(BUS_CHIPS + 12 * number as usize),
            _ => 0,
        };
        TOUCH_REGISTERS.store(registers, Ordering::Release);
        TOUCH_JOB.store(record + job as u32, Ordering::Release);
        // Whoever asks right now has already read the old table and finishes with it.
        unsafe { core::ptr::write_volatile(table, own) };
        return true;
    }
    false
}

/// The clock that the driver measures its patience with. It only reads a register.
fn chip_clock() -> u32 {
    const CHIP_CLOCK: usize = 0x0C4E_0E98;
    let clock: unsafe extern "C" fn() -> u32 = unsafe { core::mem::transmute(code(CHIP_CLOCK)) };
    unsafe { clock() }
}

/// Ticks of that clock since then. `then` may lie one tick ahead, because it is never 0.
fn ticks_since(then: u32) -> u32 {
    (chip_clock().wrapping_sub(then) as i32).max(0) as u32
}

fn in_interrupt() -> bool {
    let number: u32;
    // SAFETY: only reads the number of the interrupt that runs now.
    unsafe {
        core::arch::asm!("mrs {}, ipsr", out(reg) number, options(nomem, nostack, preserves_flags));
    }
    number != 0
}

/// Interrupts of this priority number and above are held back; 0 lets all of them through.
/// The firmware's critical sections use 0x80.
fn held_back() -> u32 {
    let level: u32;
    // SAFETY: only reads the register.
    unsafe {
        core::arch::asm!("mrs {}, basepri", out(reg) level, options(nomem, nostack, preserves_flags));
    }
    level
}

unsafe fn hold_back(level: u32) {
    unsafe {
        core::arch::asm!("msr basepri, {}", "isb", in(reg) level, options(nostack, preserves_flags));
    }
}

/// The interrupt of the pins, a touch among them: number 44, as the firmware sets it up at
/// 0x0c56cc86. What comes while it is off is not lost, it only waits.
unsafe fn let_pins_interrupt(yes: bool) {
    const SET_ENABLE: usize = 0xE000_E100;
    const CLEAR_ENABLE: usize = 0xE000_E180;
    const PINS: usize = 44;
    let register = if yes { SET_ENABLE } else { CLEAR_ENABLE } + PINS / 32 * 4;
    unsafe {
        core::ptr::write_volatile(register as *mut u32, 1 << (PINS % 32));
        core::arch::asm!("dsb", "isb", options(nostack, preserves_flags));
    }
}

/// Whether a touch waits for "hpwork" to deal with it: its job has a function at 0x18.
fn a_touch_waits() -> bool {
    let job = TOUCH_JOB.load(Ordering::Acquire) as usize;
    job != 0 && unsafe { core::ptr::read_volatile((job + 0x18) as *const u32) } != 0
}

/// Runs `ask` while no other task can ask the touch chip, but the alarm can ring. It gets to
/// know who asks.
fn in_turn(ask: impl FnOnce(usize) -> i32) -> i32 {
    // SAFETY: a task changes only itself, and everything is as before at the end. The power
    // manager's callbacks sleep in between, so its critical section is open there anyway.
    unsafe {
        let level = held_back();
        let (usual, waited) = (own_priority(), a_touch_waits());
        let who = match (level, usual) {
            (0, TOUCH_TASK..) => TOUCH,
            (0, _) => CHECK,
            _ => SCREEN,
        };
        WHO_ASKS.store(LETTERS[who].into(), Ordering::Release);
        if usual < TOUCH_TASK {
            nuttx_set_own_priority(TOUCH_FIRST);
        }
        let result = if level == 0 {
            ask(who)
        } else {
            let_pins_interrupt(false);
            hold_back(0);
            let result = ask(who);
            hold_back(level);
            let_pins_interrupt(true);
            result
        };
        if usual < TOUCH_TASK {
            if level == 0 && !waited && a_touch_waits() {
                TOUCHES_HELD.fetch_add(1, Ordering::AcqRel);
            }
            nuttx_set_own_priority(usual);
        }
        result
    }
}

/// Milliseconds that the bytes themselves need on the bus, nine bits for each.
unsafe fn time_on_the_bus(messages: *const BusMessage, count: i32) -> u32 {
    let ms = |at| {
        let message = unsafe { &*messages.add(at) };
        let bits = message.length.clamp(0, 1 << 16) as u32 * 9;
        bits * 10 / (message.hertz.max(100_000) / 100)
    };
    (0..count.clamp(0, 8) as usize).map(ms).sum()
}

unsafe extern "C" fn touch_transfer(
    bus: *mut c_void,
    messages: *mut BusMessage,
    count: i32,
) -> i32 {
    let transfer: BusTransfer = unsafe { core::mem::transmute(code(BUS_TRANSFER)) };
    if in_interrupt() {
        return unsafe { transfer(bus, messages, count) };
    }
    in_turn(|who| {
        let patience = PATIENCE[who].load(Ordering::Acquire);
        let limit = patience + unsafe { time_on_the_bus(messages, count) };
        LIMIT.store(limit, Ordering::Release);
        let since = chip_clock() | 1;
        ASKED_AT.store(since, Ordering::Release);
        if ALARM_IS_SET.swap(1, Ordering::AcqRel) == 0 {
            set_alarm(limit);
        }
        let result = unsafe { transfer(bus, messages, count) };
        ASKED_AT.store(0, Ordering::Release);
        LONGEST_WAIT.fetch_max(ticks_since(since), Ordering::AcqRel);
        if result >= 0 {
            PATIENCE[who].store(PATIENCE_MS, Ordering::Release);
        } else if GIVEN_UP.load(Ordering::Acquire) == since {
            let more = (2 * patience).min(MOST_PATIENCE_MS[who]);
            PATIENCE[who].store(more, Ordering::Release);
        }
        result
    })
}

unsafe extern "C" fn touch_reset(bus: *mut c_void) -> i32 {
    let reset: BusReset = unsafe { core::mem::transmute(code(BUS_RESET)) };
    if in_interrupt() {
        return unsafe { reset(bus) };
    }
    in_turn(|_| unsafe { reset(bus) })
}

/// `wd_start` (0x0c0e9ae4) counts ticks of 100 us, like `work_queue`, which uses it.
fn set_alarm(delay_ms: u32) {
    const WD_START: usize = 0x0C0E_9AE4;
    type Start = unsafe extern "C" fn(*mut [u32; 6], i64, extern "C" fn(u32), u32) -> i32;
    let start: Start = unsafe { core::mem::transmute(code(WD_START)) };
    let ticks = i64::from(delay_ms) * 10;
    unsafe { start(TOUCH_ALARM.0.get(), ticks, touch_alarm, 0) };
}

/// In the timer's interrupt. The alarm stays set as long as somebody asks the chip, so
/// that it costs nothing to set it for every question.
extern "C" fn touch_alarm(_: u32) {
    const LOOK_AGAIN_MS: u32 = 5;
    let since = ASKED_AT.load(Ordering::Acquire);
    if since == 0 {
        ALARM_IS_SET.store(0, Ordering::Release);
        return;
    }
    let waited_ms = ticks_since(since) * 1000 / CHIP_CLOCK_HZ;
    let limit = LIMIT.load(Ordering::Acquire);
    if waited_ms < limit {
        set_alarm(limit - waited_ms);
        return;
    }
    if GIVEN_UP.swap(since, Ordering::AcqRel) != since {
        WAITS_ENDED.fetch_add(1, Ordering::AcqRel);
        WHO_WAITED.store(WHO_ASKS.load(Ordering::Acquire), Ordering::Release);
    }
    end_the_wait();
    set_alarm(LOOK_AGAIN_MS);
}

/// Reading more than the receive buffer holds is an error for the bus chip, and it keeps a
/// flag for that (bit 0 of 0x34). The firmware's loops look for such flags in every round
/// (0x0c56d42c, mask 0x4b), clear them and come back with an error.
fn end_the_wait() {
    const DATA: usize = 0x10;
    const RECEIVED: usize = 0x78;
    const BUFFER: u32 = 64;
    let registers = TOUCH_REGISTERS.load(Ordering::Acquire) as usize;
    if registers == 0 {
        return;
    }
    let read = |at: usize| unsafe { core::ptr::read_volatile((registers + at) as *const u32) };
    for _ in 0..BUFFER {
        let empty = read(RECEIVED) == 0;
        read(DATA);
        if empty {
            break;
        }
    }
}
