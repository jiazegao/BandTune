//! Test entry points linked against the real Band 10 3.1.33 backend.
#![no_std]
use band10_firmware::*;
use core::ffi::c_void;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
macro_rules! entry {
    ($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty $body:block) => {
        #[unsafe(no_mangle)]
        #[allow(unused_unsafe)]
        pub unsafe extern "C" fn $name($($arg: $ty),*) -> $ret { unsafe { $body } }
    };
}
entry!(test_identity() -> i32 { is_this_firmware() as i32 });
entry!(test_buffer(n: u16, h: u16) -> *mut StockBuffer { bt_buffer_new(n, h) });
entry!(test_payload(b: *mut StockBuffer) -> *mut u8 { stock_buffer_payload_mut(b) });
entry!(test_storage() -> i32 { nuttx_storage_is_free() as i32 });
entry!(test_priority(p: u32) -> u32 { nuttx_set_own_priority(p as u8) as u32 });
entry!(test_in_radio(link: u32) -> u32 { bt_packets_in_radio(link as u16).map_or(u32::MAX, u32::from) });
entry!(test_picture_memory() -> u32 { lvgl_free_picture_memory() });
entry!(test_touch_guard() -> u32 { touch_guard() as u32 });
entry!(test_touch_report(out: *mut u32) -> () { let r = touch_report(); for (i, n) in [r.held, r.ended, r.longest_ms, r.who as u32, r.guarded as u32].iter().enumerate() { out.add(i).write(*n) } });
entry!(test_touch_anew() -> () { touch_report_anew() });
entry!(test_alloc(n: u32) -> *mut c_void { bt_alloc(n) });
entry!(test_free(p: *mut c_void) -> () { bt_free(p) });
entry!(test_timer(o: *mut c_void, cb: *mut c_void, arg: *mut c_void) -> u32 { bt_timer_add(o, 17, 3, cb, arg, core::ptr::null(), 1) });
entry!(test_cancel(p: *mut u32) -> i32 { bt_timer_cancel(p) });
entry!(test_queue(o: *mut c_void, run: QueueWork, arg: *mut c_void) -> i32 { bt_queue_external(o, run, bt_queue_free_addr(), arg, 7) });
entry!(test_owner() -> *mut c_void { bt_l2cap_owner() });
entry!(test_connect(p: *mut u8) -> u32 { configure_avdtp_connect_request(p); bt_l2cap_connect(p.cast()) });
entry!(test_submit(b: *mut StockBuffer, cid: u32) -> i32 { bt_l2cap_submit_cid(b, cid as u16) });
entry!(test_disconnect(p: *const DisconnectRequest) -> i32 { bt_l2cap_disconnect(p) });
entry!(test_channel(p: *const u8) -> u32 {
    ((p.add(EVENT_COMPLETE_CID_OFFSET).cast::<u16>().read() as u32) << 16) | p.add(EVENT_COMPLETE_MTU_OFFSET).cast::<u16>().read() as u32
});
entry!(test_register(a: *mut c_void, cb: *const u32) -> u32 { bt_adapter_register(a, cb) });
entry!(test_state() -> i32 { bt_adapter_get_state(bt_adapter_get_instance()) });
entry!(test_search(seconds: i32) -> i32 { bt_discovery_start(bt_adapter_get_instance(), seconds) });
entry!(test_search_stop() -> i32 { bt_discovery_stop(bt_adapter_get_instance()) });
entry!(test_scan(mode: i32, bondable: i32) -> i32 { bt_adapter_set_scan_mode(mode, bondable) });
entry!(test_get_scan() -> i32 { bt_adapter_get_scan_mode() });
entry!(test_pair(a: *const u8) -> i32 { bt_create_bond(a, CLASSIC_TRANSPORT) });
entry!(test_remove(a: *const u8) -> i32 { bt_remove_bond(a, CLASSIC_TRANSPORT) });
entry!(test_bond_state(a: *const u8) -> u32 { bt_get_bond_state(a) });
entry!(test_paired(out: *mut [u8; 6]) -> u32 { bt_bonded_devices(core::slice::from_raw_parts_mut(out, 6)).map_or(u32::MAX, |n| n as u32) });
entry!(test_class(a: *const [u8; 6]) -> u32 { bt_device_class(&*a) });
entry!(test_phone(out: *mut [u8; 6]) -> () { *out = bt_bound_phone() });
entry!(test_name(a: *const [u8; 6], out: *mut u8, room: u32) -> u32 { bt_device_name(&*a, core::slice::from_raw_parts_mut(out, room as usize)) as u32 });
entry!(test_reply(a: *const u8, accept: i32) -> i32 { bt_pair_request_reply(bt_adapter_get_instance(), a, accept) });
entry!(test_display(a: *const u8, accept: i32) -> i32 { bt_pair_display_reply(bt_adapter_get_instance(), a, CLASSIC_TRANSPORT as i32, accept) });
entry!(test_filter(cb: PairRequestCallback) -> u32 {
    match bt_install_pair_request_filter(cb) {
        Ok(Some(f)) => f.registration,
        Ok(None) => 0,
        Err(e) => 0xffff_0000 | e as u32,
    }
});
entry!(test_forward_pair(a: *const u8) -> i32 { bt_forward_pair_request(core::ptr::null_mut(), a) });
entry!(test_hook(h: BtGapTransportReceive) -> bool { bt_gap_install_receive_hook(h) });
entry!(test_sdp(which: u32) -> u32 {
    let b = sdp_builder_create(0, 0, 0, 0, core::ptr::null());
    let list = if which == 0 { SdpSourceRecord::ATTRIBUTES } else { SdpAvrcpControllerRecord::ATTRIBUTES };
    for (id, v) in list {
        if sdp_set_raw_attribute(b, id, 0, v.len() as u16, v.as_ptr().cast()).is_null() { return 0; }
    }
    sdp_commit(b)
});
entry!(test_sdp_remove(h: u32) -> i32 { sdp_unregister(h) });
entry!(test_found(p: *const DiscoveryResult, out: *mut u32) -> u32 {
    let name = discovery_name(p, 32);
    out.write((*p).class_of_device);
    out.add(1).write((*p).rssi as i32 as u32);
    core::ptr::copy_nonoverlapping(name.as_ptr(), out.add(2).cast(), name.len());
    name.len() as u32
});
entry!(test_ioctl(fd: i32, command: u32, argument: usize) -> i32 { nuttx_ioctl(fd, command, argument) });
entry!(test_seek(fd: i32, at: i32) -> i32 { nuttx_lseek(fd, at as i64, 0) as i32 });
