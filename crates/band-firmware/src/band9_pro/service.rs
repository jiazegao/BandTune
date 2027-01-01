//! Searching, pairing, and what the band is paired with, on the Band 9 Pro.
//!
//! This firmware has an older Bluetooth service than the other bands ("bts_gap", "btm_gap"). There
//! is no socket and no other program in between: a client is a small record that leads to a table
//! of callbacks, and each function checks the client and passes the work on to the Bluetooth task.
//! The callbacks come from the service's own task. The band itself has one client, in the program
//! "miwear_bluetooth"; the player makes one more.

use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, AtomicU32, AtomicUsize, Ordering};

use super::*;

/// How many callbacks a client may have, and which of them matter here.
const CALLBACKS: usize = 29;
const FOUND: usize = 2;
const SEARCH_STATE: usize = 4;
const CONFIRM: usize = 5;
const BOND: usize = 6;
const PAIR_REQUEST: usize = 15;
const LINK_REQUEST: usize = 18;

/// Functions as numbers; the service only reads them.
#[repr(C)]
struct Table(UnsafeCell<[usize; CALLBACKS]>);
// SAFETY: written once, before the service gets to know it.
unsafe impl Sync for Table {}
static TABLE: Table = Table(UnsafeCell::new([0; CALLBACKS]));
/// The player's client, once it is made.
static CLIENT: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
/// The player's own callbacks, in the order that the other bands have.
static PLAYER: AtomicPtr<u32> = AtomicPtr::new(null_mut());
/// The device that the player is pairing with now.
static PAIRING: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];

/// What the service asks before two devices trust each other.
#[repr(C)]
struct Question {
    address: [u8; 6],
    _gap: u16,
    class_of_device: u32,
    kind: u8,
    passkey: u32,
}

/// The answer: yes or no, and a number if one was asked for.
#[repr(C)]
struct Answer {
    address: [u8; 6],
    accept: u8,
    _gap: u8,
    passkey: u32,
}

/// One of the player's callbacks as the other bands number them, or `None`.
///
/// # Safety
/// `F` must be the type of that callback.
unsafe fn player<F: Copy>(slot: usize) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    let table = PLAYER.load(Ordering::Acquire);
    if table.is_null() {
        return None;
    }
    let function = unsafe { table.add(slot).read_volatile() } as usize;
    (function != 0).then(|| unsafe { core::mem::transmute_copy(&function) })
}

unsafe extern "C" fn on_found(_client: *mut c_void, device: *const DiscoveryResult) {
    if let Some(tell) = unsafe { player::<DiscoveryResultCallback>(CALLBACK_DISCOVERY_RESULT) } {
        unsafe { tell(null_mut(), device) };
    }
}

unsafe extern "C" fn on_search_state(_client: *mut c_void, state: i32) {
    if let Some(tell) = unsafe { player::<DiscoveryStateCallback>(CALLBACK_DISCOVERY_STATE) } {
        unsafe { tell(null_mut(), state & 0xff) };
    }
}

unsafe extern "C" fn on_pair_request(_client: *mut c_void, address: *const u8) {
    if let Some(tell) = unsafe { player::<PairRequestCallback>(CALLBACK_PAIR_REQUEST) } {
        unsafe { tell(null_mut(), address) };
    }
}

unsafe extern "C" fn on_confirm(_client: *mut c_void, question: *const Question) {
    let Some(question) = (unsafe { question.as_ref() }) else {
        return;
    };
    if let Some(tell) = unsafe { player::<PairDisplayCallback>(CALLBACK_PAIR_DISPLAY) } {
        let address = question.address.as_ptr();
        let (kind, passkey) = (question.kind.into(), question.passkey);
        unsafe { tell(null_mut(), address, CLASSIC_TRANSPORT as i32, kind, passkey) };
    }
}

/// 0 to 2 are the states that all bands have, 3 is "services known", and from 4 on they are
/// Bluetooth Low Energy's.
unsafe extern "C" fn on_bond(_client: *mut c_void, address: *const u8, state: i32) {
    let (link, state) = match state & 0xff {
        classic @ 0..=2 => (CLASSIC_TRANSPORT as i32, classic),
        low_energy @ 4..=6 => (0, low_energy - 4),
        _ => return,
    };
    if let Some(tell) = unsafe { player::<BondStateCallback>(CALLBACK_BOND_STATE) } {
        unsafe { tell(null_mut(), address, link, state) };
    }
}

/// Without this one the service would let everybody in who calls the band. The band's own client
/// decides that.
unsafe extern "C" fn on_link_request(_client: *mut c_void, _address: *const u8) {}

/// The player's client; NULL as long as Bluetooth is not there.
pub unsafe fn bt_adapter_get_instance() -> *mut c_void {
    let have = CLIENT.load(Ordering::Acquire);
    if !have.is_null() {
        return have;
    }
    unsafe {
        let table = &mut *TABLE.0.get();
        table[FOUND] = on_found as *const () as usize;
        table[SEARCH_STATE] = on_search_state as *const () as usize;
        table[CONFIRM] = on_confirm as *const () as usize;
        table[BOND] = on_bond as *const () as usize;
        table[PAIR_REQUEST] = on_pair_request as *const () as usize;
        table[LINK_REQUEST] = on_link_request as *const () as usize;
        let service = call!(BT_SERVICE, unsafe extern "C" fn() -> *mut c_void);
        let mut client = null_mut();
        let result = call!(
            BT_CLIENT_NEW,
            unsafe extern "C" fn(*mut c_void, *mut *mut c_void, *const [usize; CALLBACKS]) -> i32,
            service,
            &mut client,
            TABLE.0.get()
        );
        if result != 0 {
            if !client.is_null() {
                bt_free(client);
            }
            return null_mut();
        }
        CLIENT.store(client, Ordering::Release);
        client
    }
}

/// From now on the callbacks go there. Answers 0 if that is not possible.
pub unsafe fn bt_adapter_register(client: *mut c_void, callbacks: *const u32) -> u32 {
    if client.is_null() || client != CLIENT.load(Ordering::Acquire) {
        return 0;
    }
    STATE.store(
        unsafe { bt_adapter_get_state(client) } as u32,
        Ordering::Release,
    );
    PLAYER.store(callbacks.cast_mut(), Ordering::Release);
    1
}

/// Whether Bluetooth is on: two bits in the record of the Bluetooth program, which each of the
/// service's functions looks at.
pub unsafe fn bt_adapter_get_state(_client: *mut c_void) -> i32 {
    const READY: u32 = 0x300;
    let state = unsafe { (BT_STACK_STATE as *const u32).read_volatile() };
    if state & READY == READY {
        ADAPTER_STATE_ON
    } else {
        0
    }
}

static STATE: AtomicU32 = AtomicU32::new(0);

/// The service does not tell its clients when Bluetooth goes off or on, so whoever draws the pages
/// asks for it now and then.
pub unsafe fn bt_notice_state() {
    let now = unsafe { bt_adapter_get_state(null_mut()) };
    if STATE.swap(now as u32, Ordering::AcqRel) != now as u32
        && let Some(tell) = unsafe { player::<AdapterStateCallback>(CALLBACK_ADAPTER_STATE) }
    {
        unsafe { tell(null_mut(), now) };
    }
}

/// Seconds; the service itself counts in steps of 1.28.
pub unsafe fn bt_discovery_start(client: *mut c_void, timeout: i32) -> i32 {
    call!(
        BT_SEARCH_START,
        unsafe extern "C" fn(*mut c_void, i32) -> i32,
        client,
        (timeout * 100 / 128).clamp(1, 0x30)
    )
}

pub unsafe fn bt_discovery_stop(client: *mut c_void) -> i32 {
    call!(
        BT_SEARCH_STOP,
        unsafe extern "C" fn(*mut c_void) -> i32,
        client
    )
}

/// The service can set it but not tell it, and pairing with headphones does not need a change.
pub unsafe fn bt_adapter_get_scan_mode() -> i32 {
    1
}

pub unsafe fn bt_adapter_set_scan_mode(_scan_mode: i32, _bondable: i32) -> i32 {
    0
}

pub unsafe fn bt_pair_request_reply(client: *mut c_void, address: *const u8, accept: i32) -> i32 {
    // The code for a refusal, or 0.
    let refused = if accept != 0 { 0 } else { -1 };
    call!(
        BT_ANSWER_PAIRING,
        unsafe extern "C" fn(*mut c_void, *const u8, i32) -> i32,
        client,
        address,
        refused
    )
}

pub unsafe fn bt_pair_display_reply(
    client: *mut c_void,
    address: *const u8,
    _transport: i32,
    accept: i32,
) -> i32 {
    let answer = Answer {
        address: unsafe { address.cast::<[u8; 6]>().read() },
        accept: (accept != 0).into(),
        _gap: 0,
        passkey: 0,
    };
    call!(
        BT_CONFIRM_PAIRING,
        unsafe extern "C" fn(*mut c_void, *const Answer) -> i32,
        client,
        &answer
    )
}

/// Shows every device that the band is paired with over classic Bluetooth. `None` if the service
/// could not be asked.
unsafe fn each_bonded(mut see: impl FnMut(&DiscoveryResult)) -> Option<usize> {
    /// The band never keeps so many.
    const MOST: usize = 16;
    let client = unsafe { bt_adapter_get_instance() };
    let bytes = MOST * size_of::<DiscoveryResult>();
    let devices = unsafe { bt_alloc(bytes as u32) }.cast::<DiscoveryResult>();
    if client.is_null() || devices.is_null() {
        unsafe { bt_free(devices.cast()) };
        return None;
    }
    unsafe { core::ptr::write_bytes(devices.cast::<u8>(), 0, bytes) };
    let count = call!(
        BT_BONDED,
        unsafe extern "C" fn(*mut c_void, *mut DiscoveryResult, i32) -> i32,
        client,
        devices,
        MOST as i32
    );
    let count = count.clamp(0, MOST as i32) as usize;
    for at in 0..count {
        see(unsafe { &*devices.add(at) });
    }
    unsafe { bt_free(devices.cast()) };
    Some(count)
}

/// Fills `out` and answers how many there are, as on the other bands.
pub unsafe fn bt_bonded_devices(out: &mut [[u8; 6]]) -> Option<usize> {
    let mut taken = 0;
    unsafe {
        each_bonded(|device| {
            if let Some(to) = out.get_mut(taken) {
                *to = device.address;
                taken += 1;
            }
        })
    }?;
    Some(taken)
}

/// The Classic address of the phone that the band belongs to; zeros without one.
pub unsafe fn bt_bound_phone() -> [u8; 6] {
    unsafe { (BOUND_PHONE as *const [u8; 6]).read_volatile() }
}

pub unsafe fn bt_device_class(address: &[u8; 6]) -> u32 {
    let mut class = 0;
    unsafe {
        each_bonded(|device| {
            if device.address == *address {
                class = device.class_of_device;
            }
        });
    }
    class
}

/// The name it had when it was paired. Answers the length.
pub unsafe fn bt_device_name(address: &[u8; 6], out: &mut [u8]) -> usize {
    let mut length = 0;
    unsafe {
        each_bonded(|device| {
            if device.address == *address {
                let name = discovery_name(device);
                length = name.len().min(out.len());
                out[..length].copy_from_slice(&name[..length]);
            }
        });
    }
    length
}

pub unsafe fn bt_get_bond_state(address: *const u8) -> u32 {
    unsafe { bt_get_pairing_state(address, CLASSIC_TRANSPORT) }
}

pub unsafe fn bt_get_pairing_state(address: *const u8, transport: u32) -> u32 {
    if address.is_null() || transport != CLASSIC_TRANSPORT {
        return BOND_STATE_NONE;
    }
    let wanted = unsafe { address.cast::<[u8; 6]>().read() };
    let mut state = BOND_STATE_NONE;
    unsafe {
        each_bonded(|device| {
            if device.address == wanted {
                state = BOND_STATE_BONDED;
            }
        });
    }
    state
}

pub unsafe fn bt_create_bond(address: *const u8, _transport: u32) -> i32 {
    unsafe {
        let [a, b, c, d, e, f] = address.cast::<[u8; 6]>().read();
        PAIRING[0].store(u32::from_le_bytes([a, b, c, d]), Ordering::Release);
        PAIRING[1].store(u32::from_le_bytes([e, f, 0, 1]), Ordering::Release);
        call!(
            BT_PAIR,
            unsafe extern "C" fn(*mut c_void, *const u8) -> i32,
            bt_adapter_get_instance(),
            address
        )
    }
}

pub unsafe fn bt_remove_bond(address: *const u8, _transport: u32) -> i32 {
    // The service says yes even if there is nothing to remove, and then tells nobody.
    if unsafe { bt_get_bond_state(address) } == BOND_STATE_NONE {
        return -1;
    }
    call!(
        BT_UNPAIR,
        unsafe extern "C" fn(*mut c_void, *const u8) -> i32,
        bt_adapter_get_instance(),
        address
    )
}

/// The band's own functions that stand aside while the player pairs, and the player's filter.
static STOCK_REQUEST: AtomicUsize = AtomicUsize::new(0);
static STOCK_CONFIRM: AtomicUsize = AtomicUsize::new(0);
static FILTER: AtomicUsize = AtomicUsize::new(0);
type StockRequest = unsafe extern "C" fn(*mut c_void, *const u8, i32, i32);
type StockConfirm = unsafe extern "C" fn(*mut c_void, *const Question);

unsafe extern "C" fn stock_request(client: *mut c_void, address: *const u8, a: i32, b: i32) {
    let filter = FILTER.load(Ordering::Acquire);
    if filter == 0 {
        let stock: StockRequest =
            unsafe { core::mem::transmute(STOCK_REQUEST.load(Ordering::Acquire)) };
        return unsafe { stock(client, address, a, b) };
    }
    let filter: PairRequestCallback = unsafe { core::mem::transmute(filter) };
    // It comes back through `bt_forward_pair_request` if the player does not want it.
    unsafe { filter(client, address) };
}

unsafe extern "C" fn stock_confirm(client: *mut c_void, question: *const Question) {
    let Some(asked) = (unsafe { question.as_ref() }) else {
        return;
    };
    let [a, b, c, d, e, f] = asked.address;
    let ours = PAIRING[0].load(Ordering::Acquire) == u32::from_le_bytes([a, b, c, d])
        && PAIRING[1].load(Ordering::Acquire) == u32::from_le_bytes([e, f, 0, 1]);
    if !ours {
        let stock: StockConfirm =
            unsafe { core::mem::transmute(STOCK_CONFIRM.load(Ordering::Acquire)) };
        unsafe { stock(client, question) };
    }
}

/// Once a phone is bound, the band's own client refuses every other address, headphones included.
/// So its record gets a copy of its table in which these two callbacks are the ones above.
pub unsafe fn bt_install_pair_request_filter(
    replacement: PairRequestCallback,
) -> Result<Option<PairRequestFilter>, PairRequestFilterError> {
    unsafe {
        let client = (STOCK_CLIENT as *const *mut *const usize).read_volatile();
        if client.is_null() {
            return Ok(None);
        }
        let slot = client.add(1);
        let table = slot.read_volatile();
        if table.addr() != STOCK_BT_CALLBACK_DESCRIPTOR {
            return Err(PairRequestFilterError::DescriptorMismatch);
        }
        let (request, confirm) = (table.add(PAIR_REQUEST).read(), table.add(CONFIRM).read());
        if request == 0 || confirm == 0 {
            return Err(PairRequestFilterError::PairSlotMismatch);
        }
        let copy = bt_alloc((CALLBACKS * 4) as u32).cast::<usize>();
        if copy.is_null() {
            return Err(PairRequestFilterError::Allocation);
        }
        core::ptr::copy_nonoverlapping(table, copy, CALLBACKS);
        copy.add(PAIR_REQUEST)
            .write(stock_request as *const () as usize);
        copy.add(CONFIRM).write(stock_confirm as *const () as usize);
        STOCK_REQUEST.store(request, Ordering::Release);
        STOCK_CONFIRM.store(confirm, Ordering::Release);
        FILTER.store(replacement as *const () as usize, Ordering::Release);
        slot.write_volatile(copy);
        Ok(Some(PairRequestFilter {
            allocation: copy as usize,
            registration: 1,
        }))
    }
}

pub unsafe fn bt_forward_pair_request(client: *mut c_void, address: *const u8) -> i32 {
    let stock = STOCK_REQUEST.load(Ordering::Acquire);
    if stock != 0 {
        let stock: StockRequest = unsafe { core::mem::transmute(stock) };
        unsafe { stock(client, address, 0, 1) };
    }
    0
}
