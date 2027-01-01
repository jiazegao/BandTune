//! Where things are in firmware 4.100.211 of the Xiaomi Smart Band 11, in all its editions for China.
//!
//! Taken from Canopus (`targets/xiaomi-band-11-4.100.211`), where each place was found by comparing firmwares.

use crate::code;

/// What Canopus calls this firmware.
pub const TARGET_ID: &str = "xiaomi-band-11-4.100.211";
/// Two texts that only this firmware has in these places.
pub(crate) const VERSION: (usize, &[u8]) = (0x0CA1_AF92, b"4.100.211");
pub(crate) const BUILD: (usize, &[u8]) = (0x0CA1_B00A, b"user-4.100.211-cn-202611301900");

// ---- functions ----

// Tasks, clock and files.
pub(crate) const CLOCK_GETTIME: usize = code(0x0C34_D58C);
pub(crate) const ERRNO_LOCATION: usize = code(0x0C34_9538);
pub(crate) const OPENDIR: usize = code(0x0C35_1748);
pub(crate) const READDIR: usize = code(0x0C34_956A);
pub(crate) const CLOSEDIR: usize = code(0x0C34_CD40);
pub(crate) const OPEN: usize = code(0x0C34_2C98);
pub(crate) const CLOSE: usize = code(0x0C33_82C8);
pub(crate) const READ: usize = code(0x0C33_FF54);
pub(crate) const WRITE: usize = code(0x0C34_04CE);
pub(crate) const LSEEK: usize = code(0x0C33_FCE0);
pub(crate) const MKDIR: usize = code(0x0C33_FD34);
pub(crate) const RENAME: usize = code(0x0C33_FF6C);
pub(crate) const UNLINK: usize = code(0x0C34_046C);
pub(crate) const FSYNC: usize = code(0x0C34_04E6);
/// Without it the firmware's own timers are used, see `timers`.
pub(crate) const WORK_QUEUE: usize = 0;
pub(crate) const NXSCHED_SET_PARAM: usize = 0;
/// Without it a file tells the free storage, see `files`.
pub(crate) const STATFS: usize = 0;

// Bluetooth.
pub(crate) const BT_ALLOC: usize = code(0x0C35_1724);
pub(crate) const BT_FREE: usize = code(0x0C34_CD2C);
pub(crate) const BT_QUEUE_EXTERNAL: usize = code(0x0C87_234C);
pub(crate) const BT_QUEUE_FREE: usize = 0;
pub(crate) const BT_L2CAP_CONNECT: usize = code(0x0C88_00F0);
pub(crate) const BT_L2CAP_DISCONNECT: usize = code(0x0C88_0174);
pub(crate) const BT_L2CAP_SUBMIT_CID: usize = code(0x0C88_019C);
pub(crate) const SDP_SET_RAW_ATTRIBUTE: usize = code(0x0C88_0210);
pub(crate) const SDP_COMMIT: usize = code(0x0C88_039C);
pub(crate) const SDP_UNREGISTER: usize = code(0x0C88_04B0);
pub(crate) const GAP_HOST_STOCK_RECEIVE: usize = code(0x0C87_2420);
pub(crate) const BT_TIMER_ADD: usize = code(0x0C8D_7064);
pub(crate) const BT_TIMER_CANCEL: usize = code(0x0C87_17E0);
pub(crate) const BT_ADAPTER_REGISTER: usize = code(0x0C46_AD4E);
pub(crate) const BT_ADAPTER_UNREGISTER: usize = code(0x0C46_ADB8);
pub(crate) const BT_ADAPTER_GET_STATE: usize = code(0x0C46_AE0C);
pub(crate) const BT_DISCOVERY_START: usize = code(0x0C46_AE32);
pub(crate) const BT_DISCOVERY_STOP: usize = code(0x0C46_AE5A);
pub(crate) const BT_PAIR_REQUEST_REPLY: usize = code(0x0C46_B384);
pub(crate) const BT_PAIR_DISPLAY_REPLY: usize = code(0x0C46_B3BE);
pub(crate) const BT_GET_BOND_STATE: usize = code(0x0C46_B244);
/// Sends a request to the Bluetooth service and waits for its answer.
pub(crate) const BT_SOCKET_CLIENT_SENDRECV: usize = code(0x0C46_ABD8);

// Drawing.
/// `lv_obj_create`
pub(crate) const CREATE_PLAIN: usize = code(0x0C38_310A);
pub(crate) const CREATE_LABEL: usize = code(0x0C3B_112C);
pub(crate) const CREATE_IMAGE: usize = code(0x0C3B_2F48);
pub(crate) const REMOVE_STYLES: usize = code(0x0C38_A874);
pub(crate) const DELETE: usize = code(0x0C38_2E70);
pub(crate) const ADD_FLAG: usize = code(0x0C37_A170);
pub(crate) const REMOVE_FLAG: usize = code(0x0C37_A1FC);
pub(crate) const SET_STYLE: usize = code(0x0C38_C270);
/// Answers the value that counts, whoever set it.
pub(crate) const GET_STYLE: usize = code(0x0C38_7C98);
pub(crate) const REFRESH_STYLE: usize = code(0x0C38_A3D8);
/// `lv_obj_update_layout`
pub(crate) const UPDATE_LAYOUT: usize = code(0x0C38_9DC8);
pub(crate) const LISTEN: usize = code(0x0C38_2228);
pub(crate) const SET_SCROLL_DIRECTION: usize = code(0x0C38_1044);
pub(crate) const SET_SCROLLBAR: usize = code(0x0C38_9312);
pub(crate) const SCROLL_BY: usize = code(0x0C38_93B8);
/// Stays inside the page.
pub(crate) const SCROLL_TO_Y: usize = code(0x0C38_9EEC);
pub(crate) const SET_TEXT: usize = code(0x0C3B_556C);
pub(crate) const SET_LONG_MODE: usize = code(0x0C3B_5A44);
pub(crate) const SET_IMAGE: usize = code(0x0C3B_486C);
/// Name, pixels, style.
pub(crate) const CREATE_FONT: usize = code(0x0C49_5AF0);
pub(crate) const TAKE_PICTURE: usize = code(0x0C6A_FF58);
pub(crate) const FREE_PICTURE: usize = code(0x0C6A_FFB4);
/// Waits until the graphics chip has drawn everything.
pub(crate) const GPU_FINISH: usize = code(0x0C93_0108);
/// What a heap has left.
pub(crate) const MM_MALLINFO: usize = code(0x0C34_F0A0);

// ---- data ----

/// The client that all programs share.
pub(crate) const BT_SHARED_ADAPTER: usize = 0x200C_3110;
/// The Bluetooth task, once it runs.
pub(crate) const BT_L2CAP_OWNER: usize = 0x200B_E970;
/// The word that holds the function for what the radio chip tells.
pub(crate) const GAP_HOST_RECEIVE_SLOT: usize = 0x200B_DB60;
/// `lv_global.style_refresh`, a byte.
pub(crate) const STYLE_REFRESH: usize = 0x200B_D2F0;
/// A byte: 0 off, 1 the clock that is always there, 2 on.
pub(crate) const SCREEN_STATE: usize = 0x200C_29F0;
/// Leads to the heap that modules and pictures use.
pub(crate) const HEAP: usize = 0x200B_2660;
/// The running task's record.
pub(crate) const THIS_TASK: usize = 0;
/// The lock in front of all files on /data.
pub(crate) const YAFFS_MUTEX: usize = 0;
/// Leads to the records of the radio links.
pub(crate) const RADIO_LINKS: usize = 0;
/// The constants of the firmware, widget classes among them.
pub(crate) const CONSTANTS: core::ops::Range<usize> = 0x2C0C_0000..0x2CC9_027C;
