//! What the band says about itself to others: it sends music and has a remote control.

use super::*;

pub struct SdpSourceRecord;

impl SdpSourceRecord {
    pub const SERVICE_NAME: &'static [u8] = b"Vela Audio Source\0";
    pub const SERVICE_UUID: u16 = 0x110A;
    pub const PROFILE_VERSION: u16 = 0x0103;

    pub const ATTRIBUTES: [(u16, &'static [u8]); 6] = [
        // ServiceClassIDList: AudioSource
        (0x0001, ALIGNED_SERVICE_CLASS.as_slice()),
        // ProtocolDescriptorList: L2CAP(0x0100) + AVDTP(0x0019, 0x0103)
        (0x0004, ALIGNED_PROTOCOL.as_slice()),
        // BrowseGroupList: PublicBrowseRoot
        (0x0005, ALIGNED_BROWSE.as_slice()),
        // BluetoothProfileDescriptorList: AVDTP 1.3
        (0x0009, ALIGNED_PROFILE.as_slice()),
        // ServiceName
        (0x0100, ALIGNED_SERVICE_NAME.as_slice()),
        // SupportedFeatures: streaming
        (0x0311, ALIGNED_FEATURES.as_slice()),
    ];
}

/// AVRCP Controller/Target SDP record advertised alongside the A2DP source.
pub struct SdpAvrcpControllerRecord;

impl SdpAvrcpControllerRecord {
    pub const SERVICE_NAME: &'static [u8] = b"Vela Media Controller\0";
    pub const SERVICE_UUID: u16 = 0x110E;
    pub const PROFILE_VERSION: u16 = 0x0106;

    pub const ATTRIBUTES: [(u16, &'static [u8]); 6] = [
        (0x0001, ALIGNED_AVRCP_SERVICE_CLASS.as_slice()),
        (0x0004, ALIGNED_AVRCP_PROTOCOL.as_slice()),
        (0x0005, ALIGNED_BROWSE.as_slice()),
        (0x0009, ALIGNED_AVRCP_PROFILE.as_slice()),
        (0x0100, ALIGNED_AVRCP_SERVICE_NAME.as_slice()),
        (0x0311, ALIGNED_AVRCP_FEATURES.as_slice()),
    ];
}

// Each SDP encoded value lives in a 4-byte-aligned static. With function
// sections merged (lean module link), separate byte arrays otherwise abut inside
// one `.rodata`, and a window spanning the tail of one value and the `0x25 0x0c`
// ServiceName header forms an accidental 0x0cXXXXXX word that the verifier
// (CAN-P1-011) flags as an unapproved embedded address. Alignment inserts zero
// padding between values, keeping every aligned 4-byte word safe.
#[repr(align(4))]
struct AlignedValue<const N: usize>([u8; N]);

impl<const N: usize> AlignedValue<N> {
    const fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

const ALIGNED_SERVICE_CLASS: AlignedValue<5> = AlignedValue([0x35, 0x03, 0x19, 0x11, 0x0a]);

const ALIGNED_PROTOCOL: AlignedValue<18> = AlignedValue([
    0x35, 0x10, 0x35, 0x06, 0x19, 0x01, 0x00, 0x09, 0x00, 0x19, 0x35, 0x06, 0x19, 0x11, 0x0d, 0x09,
    0x01, 0x03,
]);

const ALIGNED_BROWSE: AlignedValue<5> = AlignedValue([0x35, 0x03, 0x19, 0x10, 0x02]);

const ALIGNED_PROFILE: AlignedValue<10> =
    AlignedValue([0x35, 0x08, 0x35, 0x06, 0x19, 0x11, 0x0d, 0x09, 0x01, 0x03]);

const ALIGNED_SERVICE_NAME: AlignedValue<14> = AlignedValue([
    0x25, 0x0c, b'A', b'u', b'd', b'i', b'o', b' ', b'S', b'o', b'u', b'r', b'c', b'e',
]);

const ALIGNED_FEATURES: AlignedValue<3> = AlignedValue([0x09, 0x00, 0x01]);

const ALIGNED_AVRCP_SERVICE_CLASS: AlignedValue<11> = AlignedValue([
    0x35, 0x09, 0x19, 0x11, 0x0e, 0x19, 0x11, 0x0f, 0x19, 0x11, 0x0c,
]);

const ALIGNED_AVRCP_PROTOCOL: AlignedValue<18> = AlignedValue([
    0x35, 0x10, 0x35, 0x06, 0x19, 0x01, 0x00, 0x09, 0x00, 0x17, 0x35, 0x06, 0x19, 0x00, 0x17, 0x09,
    0x01, 0x04,
]);

const ALIGNED_AVRCP_PROFILE: AlignedValue<10> =
    AlignedValue([0x35, 0x08, 0x35, 0x06, 0x19, 0x11, 0x0e, 0x09, 0x01, 0x06]);

const ALIGNED_AVRCP_SERVICE_NAME: AlignedValue<23> = AlignedValue([
    0x25, 0x15, b'V', b'e', b'l', b'a', b' ', b'M', b'e', b'd', b'i', b'a', b' ', b'C', b'o', b'n',
    b't', b'r', b'o', b'l', b'l', b'e', b'r',
]);

const ALIGNED_AVRCP_FEATURES: AlignedValue<3> = AlignedValue([0x09, 0x00, 0x01]);

pub unsafe fn sdp_builder_create(
    old_handle: u32,
    uuid: u16,
    version: u16,
    selector: u8,
    name: *const u8,
) -> *mut c_void {
    if fw::SDP_BUILDER_CREATE != 0 {
        return call!(
            SDP_BUILDER_CREATE,
            unsafe extern "C" fn(u32, u16, u16, u8, *const u8) -> *mut c_void,
            old_handle,
            uuid,
            version,
            selector,
            name
        );
    }
    // The Band 10 also has a builder, but it starts from the serial-port
    // template and keeps the length of values it replaces. The module supplies
    // every attribute, so start from an empty list as on the Band 11. The
    // list builder has a four-byte ownership prefix, followed by two words.
    if old_handle != 0 || selector != 0 {
        return core::ptr::null_mut();
    }
    let allocation = unsafe { bt_alloc(12) }.cast::<u8>();
    if allocation.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        core::ptr::write_bytes(allocation, 0, 12);
        allocation.add(4).cast()
    }
}

pub unsafe fn sdp_set_raw_attribute(
    builder: *mut c_void,
    id: u16,
    prefix: u16,
    length: u16,
    value: *const c_void,
) -> *mut u8 {
    call!(
        SDP_SET_RAW_ATTRIBUTE,
        unsafe extern "C" fn(*mut c_void, u16, u16, u16, *const c_void) -> *mut u8,
        builder,
        id,
        prefix,
        length,
        value
    )
}

pub unsafe fn sdp_commit(builder: *mut c_void) -> u32 {
    call!(
        SDP_COMMIT,
        unsafe extern "C" fn(*mut c_void) -> u32,
        builder
    )
}

pub unsafe fn sdp_unregister(handle: u32) -> i32 {
    call!(SDP_UNREGISTER, unsafe extern "C" fn(u32) -> (), handle);
    0
}
