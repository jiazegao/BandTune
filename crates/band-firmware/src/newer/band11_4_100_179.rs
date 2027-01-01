//! Where things are in firmware 4.100.179 of the Xiaomi Smart Band 11, in all its editions for China.
//!
//! Found by comparing this firmware with the Band 10's, function by function. Where Canopus
//! (`targets/xiaomi-band-11-4.100.179`) knows a place, it is the same.

use crate::code;

/// What Canopus calls this firmware.
pub const TARGET_ID: &str = "xiaomi-band-11-4.100.179";
/// Two texts that only this firmware has in these places.
pub(crate) const VERSION: (usize, &[u8]) = (0x0CA0_A7BE, b"4.100.179");
pub(crate) const BUILD: (usize, &[u8]) = (0x0CA0_A836, b"user-4.100.179-cn-202609302100");

// ---- functions ----

// Tasks, clock and files.
/// Calls a function for every task.
pub(crate) const NXSCHED_FOREACH: usize = code(0x0C35_4F8C);
pub(crate) const CLOCK_GETTIME: usize = code(0x0C34_D4DC);
/// Where the calling task finds `errno`.
pub(crate) const ERRNO_LOCATION: usize = code(0x0C34_9488);
pub(crate) const OPENDIR: usize = code(0x0C35_1510);
pub(crate) const CLOSEDIR: usize = code(0x0C34_CC90);
pub(crate) const READDIR: usize = code(0x0C34_94BA);
pub(crate) const OPEN: usize = code(0x0C34_2C1C);
pub(crate) const CLOSE: usize = code(0x0C33_818C);
pub(crate) const READ: usize = code(0x0C33_D74C);
pub(crate) const WRITE: usize = code(0x0C33_DC16);
pub(crate) const LSEEK: usize = code(0x0C33_D4D8);
pub(crate) const MKDIR: usize = code(0x0C33_D52C);
pub(crate) const RENAME: usize = code(0x0C33_D764);
pub(crate) const UNLINK: usize = code(0x0C33_DBB4);
pub(crate) const FSYNC: usize = code(0x0C33_DC2E);
pub(crate) const STATFS: usize = code(0x0C33_DB00);
pub(crate) const FILES_GETFILEP: usize = code(0x0C33_2BA2);
pub(crate) const FS_PUTFILEP: usize = code(0x0C33_4998);
pub(crate) const PSOCK_SENDMSG: usize = code(0x0C34_D394);
pub(crate) const UV_MUTEX_LOCK: usize = code(0x0C3F_4B60);
pub(crate) const UV_MUTEX_UNLOCK: usize = code(0x0C3F_4B7C);
pub(crate) const UV_SEM_WAIT: usize = code(0x0C3F_513C);
/// Calls a function after a time, on a task of its own.
pub(crate) const WORK_QUEUE: usize = code(0x0C35_A024);
/// Changes the priority of a task.
pub(crate) const NXSCHED_SET_PARAM: usize = code(0x0C35_4EDC);

// Bluetooth.
/// The heap that the Bluetooth stack uses.
pub(crate) const BT_ALLOC: usize = code(0x0C35_14EC);
pub(crate) const BT_FREE: usize = code(0x0C34_CC7C);
/// Has the Bluetooth task call a function.
pub(crate) const BT_QUEUE_EXTERNAL: usize = code(0x0C86_200C);
/// Frees the argument of such a call that never came.
pub(crate) const BT_QUEUE_FREE: usize = code(0x0C85_6DE0);
/// A packet for L2CAP.
pub(crate) const BT_BUFFER_NEW: usize = code(0x0C86_131A);
/// Receives what the radio chip tells about links.
pub(crate) const GAP_HOST_STOCK_RECEIVE: usize = code(0x0C86_20E0);
/// Opens a channel. Only on the Bluetooth task.
pub(crate) const BT_L2CAP_CONNECT: usize = code(0x0C86_D468);
pub(crate) const BT_L2CAP_DISCONNECT: usize = code(0x0C86_D4EC);
pub(crate) const BT_L2CAP_SUBMIT_CID: usize = code(0x0C86_D514);
pub(crate) const SDP_SET_RAW_ATTRIBUTE: usize = code(0x0C86_D588);
/// Publishes a service record.
pub(crate) const SDP_COMMIT: usize = code(0x0C86_D714);
pub(crate) const SDP_UNREGISTER: usize = code(0x0C86_D828);
/// Adds a table of callbacks to the Bluetooth client.
pub(crate) const BT_ADAPTER_REGISTER: usize = code(0x0C46_A302);
/// Takes one out again.
pub(crate) const BT_ADAPTER_UNREGISTER: usize = code(0x0C46_A36C);
/// The band's own answer to a pairing request.
pub(crate) const CORE_BT_PAIR_REQUEST_CALLBACK: usize = code(0x0C7E_E63C);

// Drawing.
pub(crate) const CREATE: usize = code(0x0C38_1670);
pub(crate) const INITIALIZE: usize = code(0x0C38_2F40);
pub(crate) const DELETE: usize = code(0x0C38_4488);
pub(crate) const CHILD: usize = code(0x0C38_1090);
pub(crate) const CHILDREN: usize = code(0x0C38_10B2);
pub(crate) const INDEX: usize = code(0x0C38_1350);
pub(crate) const ADD_FLAG: usize = code(0x0C38_221A);
pub(crate) const REMOVE_FLAG: usize = code(0x0C38_22A6);
pub(crate) const SET_STYLE: usize = code(0x0C38_3434);
pub(crate) const GET_STYLE: usize = code(0x0C8B_F44E);
pub(crate) const REFRESH_STYLE: usize = code(0x0C38_2878);
pub(crate) const REFRESH_SIZE: usize = code(0x0C91_6FB4);
pub(crate) const LISTEN: usize = code(0x0C37_FBEC);
pub(crate) const SET_SCROLL_DIRECTION: usize = code(0x0C37_F8BE);
pub(crate) const SET_SCROLLBAR: usize = code(0x0C38_2364);
pub(crate) const UPDATE_LAYOUT: usize = code(0x0C38_3F00);
pub(crate) const SCROLLED: usize = code(0x0C37_FF8C);
pub(crate) const SCROLL_BY: usize = code(0x0C38_2408);
pub(crate) const READJUST_SCROLL: usize = code(0x0C38_250C);
pub(crate) const SET_TEXT: usize = code(0x0C3B_38B0);
pub(crate) const SET_LONG_MODE: usize = code(0x0C3B_3EC4);
pub(crate) const SET_IMAGE: usize = code(0x0C3B_2B90);
pub(crate) const CREATE_FONT: usize = code(0x0C49_5010);
pub(crate) const TAKE_PICTURE: usize = code(0x0C6A_2A48);
pub(crate) const FREE_PICTURE: usize = code(0x0C6A_2AA4);
pub(crate) const SET_TITLE: usize = code(0x0C50_D540);
pub(crate) const SCREEN_STATE: usize = code(0x0C6C_3BDC);

// ---- data ----

/// The registration of the band's own callbacks.
pub(crate) const CORE_BT_REGISTRATION_HANDLE: usize = 0;
/// The table of the band's own callbacks.
pub(crate) const STOCK_BT_CALLBACK_DESCRIPTOR: usize = 0;
/// The client of the program "miwear_bluetooth".
pub(crate) const BT_SHARED_ADAPTER: usize = 0x200D_93E8;
/// Leads to the records of the radio links.
pub(crate) const RADIO_LINKS: usize = 0x200B_E73C;
/// The word that holds the function for what the radio chip tells.
pub(crate) const GAP_HOST_RECEIVE_SLOT: usize = 0x200B_D928;
/// The Bluetooth task, once it runs.
pub(crate) const BT_L2CAP_OWNER: usize = 0x200B_E740;
/// Leads to the list of the band's service records.
pub(crate) const SDP_RECORDS: usize = 0x200B_E744;
/// The Classic address of the phone that the band belongs to.
pub(crate) const BOUND_PHONE: usize = 0x200D_93BB;
/// The running task's record.
pub(crate) const THIS_TASK: usize = 0x200B_0364;
/// The lock in front of all files on /data.
pub(crate) const YAFFS_MUTEX: usize = 0x2007_E2D4;
/// The widget classes.
pub(crate) const PLAIN: usize = 0x2CA1_2B0C;
pub(crate) const LABEL: usize = 0x2CA1_59B4;
pub(crate) const IMAGE: usize = 0x2CA1_2E7C;
pub(crate) const TITLE: usize = 0x2CA3_BD0C;
/// `lv_global.style_refresh`, a byte.
pub const STYLE_REFRESH: usize = 0x200B_D0B4;
/// Leads to the heap for pictures.
pub(crate) const STORE: usize = 0x200B_D298;
/// Where the firmware keeps its constants, widget classes among them.
pub(crate) const CONSTANTS: core::ops::Range<usize> = 0x2C0C_0000..0x2CC7_93C4;
/// Where a task's record has its name, and where that of its group has the open files.
pub(crate) const TASK_NAME: usize = 0xa4;
pub(crate) const GROUP_FILES: usize = 0x60;
/// The large memory. It holds the heap.
pub(crate) const PSRAM: core::ops::Range<usize> = 0x3C00_0000..0x3D00_0000;
