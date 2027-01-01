//! Where things are in firmware 4.100.179 of the Xiaomi Smart Band 11, in all its editions for China.
//!
//! Taken from Canopus (`targets/xiaomi-band-11-4.100.179`), where each place was found by comparing firmwares.

use crate::code;

/// What Canopus calls this firmware.
pub const TARGET_ID: &str = "xiaomi-band-11-4.100.179";
/// Two texts that only this firmware has in these places.
pub(crate) const VERSION: (usize, &[u8]) = (0x0CA0_A7BE, b"4.100.179");
pub(crate) const BUILD: (usize, &[u8]) = (0x0CA0_A836, b"user-4.100.179-cn-202609302100");

// ---- functions ----

// Tasks, clock and files.
pub(crate) const CLOCK_GETTIME: usize = code(0x0C34_D4DC);
pub(crate) const ERRNO_LOCATION: usize = code(0x0C34_9488);
pub(crate) const OPENDIR: usize = code(0x0C35_1510);
pub(crate) const READDIR: usize = code(0x0C34_94BA);
pub(crate) const CLOSEDIR: usize = code(0x0C34_CC90);
pub(crate) const OPEN: usize = code(0x0C34_2C1C);
pub(crate) const CLOSE: usize = code(0x0C33_818C);
pub(crate) const READ: usize = code(0x0C33_D74C);
pub(crate) const WRITE: usize = code(0x0C33_DC16);
pub(crate) const LSEEK: usize = code(0x0C33_D4D8);
pub(crate) const MKDIR: usize = code(0x0C33_D52C);
pub(crate) const RENAME: usize = code(0x0C33_D764);
pub(crate) const UNLINK: usize = code(0x0C33_DBB4);
pub(crate) const FSYNC: usize = code(0x0C33_DC2E);
/// Without it the firmware's own timers are used, see `timers`.
pub(crate) const WORK_QUEUE: usize = 0;
pub(crate) const NXSCHED_SET_PARAM: usize = 0;
/// Without it a file tells the free storage, see `files`.
pub(crate) const STATFS: usize = 0;

// Bluetooth.
pub(crate) const BT_ALLOC: usize = code(0x0C35_14EC);
pub(crate) const BT_FREE: usize = code(0x0C34_CC7C);
pub(crate) const BT_QUEUE_EXTERNAL: usize = code(0x0C86_200C);
pub(crate) const BT_QUEUE_FREE: usize = code(0x0C85_6DE0);
pub(crate) const BT_L2CAP_CONNECT: usize = code(0x0C86_D468);
pub(crate) const BT_L2CAP_DISCONNECT: usize = code(0x0C86_D4EC);
pub(crate) const BT_L2CAP_SUBMIT_CID: usize = code(0x0C86_D514);
pub(crate) const SDP_SET_RAW_ATTRIBUTE: usize = code(0x0C86_D588);
pub(crate) const SDP_COMMIT: usize = code(0x0C86_D714);
pub(crate) const SDP_UNREGISTER: usize = code(0x0C86_D828);
pub(crate) const GAP_HOST_STOCK_RECEIVE: usize = code(0x0C86_20E0);
pub(crate) const BT_TIMER_ADD: usize = code(0x0C8C_63D8);
pub(crate) const BT_TIMER_CANCEL: usize = code(0x0C86_14A0);
pub(crate) const BT_ADAPTER_REGISTER: usize = code(0x0C46_A302);
pub(crate) const BT_ADAPTER_UNREGISTER: usize = code(0x0C46_A36C);
pub(crate) const BT_ADAPTER_GET_STATE: usize = code(0x0C46_A3C0);
pub(crate) const BT_DISCOVERY_START: usize = code(0x0C46_A3E6);
pub(crate) const BT_DISCOVERY_STOP: usize = code(0x0C46_A40E);
pub(crate) const BT_PAIR_REQUEST_REPLY: usize = code(0x0C46_A938);
pub(crate) const BT_PAIR_DISPLAY_REPLY: usize = code(0x0C46_A972);
pub(crate) const BT_GET_BOND_STATE: usize = code(0x0C46_A7F8);
/// Sends a request to the Bluetooth service and waits for its answer.
pub(crate) const BT_SOCKET_CLIENT_SENDRECV: usize = code(0x0C46_A18C);

// Drawing.
/// `lv_obj_create`
pub(crate) const CREATE_PLAIN: usize = code(0x0C38_2FF0);
pub(crate) const CREATE_LABEL: usize = code(0x0C3A_B22C);
pub(crate) const CREATE_IMAGE: usize = code(0x0C3A_E138);
pub(crate) const REMOVE_STYLES: usize = code(0x0C38_3318);
pub(crate) const DELETE: usize = code(0x0C38_13AC);
pub(crate) const ADD_FLAG: usize = code(0x0C38_221A);
pub(crate) const REMOVE_FLAG: usize = code(0x0C38_22A6);
pub(crate) const SET_STYLE: usize = code(0x0C38_3434);
/// Answers the value that counts, whoever set it.
pub(crate) const GET_STYLE: usize = code(0x0C38_0164);
pub(crate) const REFRESH_STYLE: usize = code(0x0C38_2878);
/// `lv_obj_update_layout`
pub(crate) const UPDATE_LAYOUT: usize = code(0x0C38_3F00);
pub(crate) const LISTEN: usize = code(0x0C37_FBEC);
pub(crate) const SET_SCROLL_DIRECTION: usize = code(0x0C37_F8BE);
pub(crate) const SET_SCROLLBAR: usize = code(0x0C38_2364);
pub(crate) const SCROLL_BY: usize = code(0x0C38_2408);
/// Stays inside the page.
pub(crate) const SCROLL_TO_Y: usize = code(0x0C38_438C);
pub(crate) const SET_TEXT: usize = code(0x0C3B_38B0);
pub(crate) const SET_LONG_MODE: usize = code(0x0C3B_3EC4);
pub(crate) const SET_IMAGE: usize = code(0x0C3B_2B90);
/// Name, pixels, style.
pub(crate) const CREATE_FONT: usize = code(0x0C49_5010);
pub(crate) const TAKE_PICTURE: usize = code(0x0C6A_2A48);
pub(crate) const FREE_PICTURE: usize = code(0x0C6A_2AA4);
/// Waits until the graphics chip has drawn everything.
pub(crate) const GPU_FINISH: usize = code(0x0C91_E66C);
/// What a heap has left.
pub(crate) const MM_MALLINFO: usize = code(0x0C34_EF94);

// ---- data ----

/// The client that all programs share.
pub(crate) const BT_SHARED_ADAPTER: usize = 0x200C_2AE0;
/// The Bluetooth task, once it runs.
pub(crate) const BT_L2CAP_OWNER: usize = 0x200B_E740;
/// The word that holds the function for what the radio chip tells.
pub(crate) const GAP_HOST_RECEIVE_SLOT: usize = 0x200B_D928;
/// `lv_global.style_refresh`, a byte.
pub(crate) const STYLE_REFRESH: usize = 0x200B_D0B4;
/// A byte: 0 off, 1 the clock that is always there, 2 on.
pub(crate) const SCREEN_STATE: usize = 0x200C_23C0;
/// Leads to the heap that modules and pictures use.
pub(crate) const HEAP: usize = 0x200B_2330;
/// The running task's record.
pub(crate) const THIS_TASK: usize = 0;
/// The lock in front of all files on /data.
pub(crate) const YAFFS_MUTEX: usize = 0;
/// Leads to the records of the radio links.
pub(crate) const RADIO_LINKS: usize = 0;
/// The constants of the firmware, widget classes among them.
pub(crate) const CONSTANTS: core::ops::Range<usize> = 0x2C0C_0000..0x2CC7_93C4;
