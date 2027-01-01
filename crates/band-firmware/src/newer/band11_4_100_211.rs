//! Where things are in firmware 4.100.211 of the Xiaomi Smart Band 11, in all its editions for China.
//!
//! Found by comparing this firmware with the Band 10's, function by function. Where Canopus
//! (`targets/xiaomi-band-11-4.100.211`) knows a place, it is the same.

use crate::code;

/// What Canopus calls this firmware.
pub const TARGET_ID: &str = "xiaomi-band-11-4.100.211";
/// Two texts that only this firmware has in these places.
pub(crate) const VERSION: (usize, &[u8]) = (0x0CA1_AF92, b"4.100.211");
pub(crate) const BUILD: (usize, &[u8]) = (0x0CA1_B00A, b"user-4.100.211-cn-202611301900");

// ---- functions ----

// Tasks, clock and files.
/// Calls a function for every task.
pub(crate) const NXSCHED_FOREACH: usize = code(0x0C35_5564);
pub(crate) const CLOCK_GETTIME: usize = code(0x0C34_D58C);
/// Where the calling task finds `errno`.
pub(crate) const ERRNO_LOCATION: usize = code(0x0C34_9538);
pub(crate) const OPENDIR: usize = code(0x0C35_1748);
pub(crate) const CLOSEDIR: usize = code(0x0C34_CD40);
pub(crate) const READDIR: usize = code(0x0C34_956A);
pub(crate) const OPEN: usize = code(0x0C34_2C98);
pub(crate) const CLOSE: usize = code(0x0C33_82C8);
pub(crate) const READ: usize = code(0x0C33_FF54);
pub(crate) const WRITE: usize = code(0x0C34_04CE);
pub(crate) const LSEEK: usize = code(0x0C33_FCE0);
pub(crate) const MKDIR: usize = code(0x0C33_FD34);
pub(crate) const RENAME: usize = code(0x0C33_FF6C);
pub(crate) const UNLINK: usize = code(0x0C34_046C);
pub(crate) const FSYNC: usize = code(0x0C34_04E6);
pub(crate) const STATFS: usize = code(0x0C34_03B8);
pub(crate) const FILES_GETFILEP: usize = code(0x0C33_2C42);
pub(crate) const FS_PUTFILEP: usize = code(0x0C33_4A88);
pub(crate) const PSOCK_SENDMSG: usize = code(0x0C34_D444);
pub(crate) const UV_MUTEX_LOCK: usize = code(0x0C3F_54E0);
pub(crate) const UV_MUTEX_UNLOCK: usize = code(0x0C3F_54FC);
pub(crate) const UV_SEM_WAIT: usize = code(0x0C3F_5ABC);
/// Calls a function after a time, on a task of its own.
pub(crate) const WORK_QUEUE: usize = code(0x0C35_96E4);
/// Changes the priority of a task.
pub(crate) const NXSCHED_SET_PARAM: usize = code(0x0C35_54B4);

// Bluetooth.
/// The heap that the Bluetooth stack uses.
pub(crate) const BT_ALLOC: usize = code(0x0C35_1724);
pub(crate) const BT_FREE: usize = code(0x0C34_CD2C);
/// Has the Bluetooth task call a function.
pub(crate) const BT_QUEUE_EXTERNAL: usize = code(0x0C87_234C);
/// Frees the argument of such a call that never came.
pub(crate) const BT_QUEUE_FREE: usize = code(0x0C86_D5DC);
/// A packet for L2CAP.
pub(crate) const BT_BUFFER_NEW: usize = code(0x0C87_1658);
/// Receives what the radio chip tells about links.
pub(crate) const GAP_HOST_STOCK_RECEIVE: usize = code(0x0C87_2420);
/// Opens a channel. Only on the Bluetooth task.
pub(crate) const BT_L2CAP_CONNECT: usize = code(0x0C88_00F0);
pub(crate) const BT_L2CAP_DISCONNECT: usize = code(0x0C88_0174);
pub(crate) const BT_L2CAP_SUBMIT_CID: usize = code(0x0C88_019C);
pub(crate) const SDP_SET_RAW_ATTRIBUTE: usize = code(0x0C88_0210);
/// Publishes a service record.
pub(crate) const SDP_COMMIT: usize = code(0x0C88_039C);
pub(crate) const SDP_UNREGISTER: usize = code(0x0C88_04B0);
/// Adds a table of callbacks to the Bluetooth client.
pub(crate) const BT_ADAPTER_REGISTER: usize = code(0x0C46_AD4E);
/// Takes one out again.
pub(crate) const BT_ADAPTER_UNREGISTER: usize = code(0x0C46_ADB8);
/// The band's own answer to a pairing request.
pub(crate) const CORE_BT_PAIR_REQUEST_CALLBACK: usize = code(0x0C7F_DE00);

// Drawing.
pub(crate) const CREATE: usize = code(0x0C38_3158);
pub(crate) const INITIALIZE: usize = code(0x0C38_A4C8);
pub(crate) const DELETE: usize = code(0x0C38_9FE8);
pub(crate) const CHILD: usize = code(0x0C38_2D8C);
pub(crate) const CHILDREN: usize = code(0x0C38_2DAE);
pub(crate) const INDEX: usize = code(0x0C38_2E14);
pub(crate) const ADD_FLAG: usize = code(0x0C37_A170);
pub(crate) const REMOVE_FLAG: usize = code(0x0C37_A1FC);
pub(crate) const SET_STYLE: usize = code(0x0C38_C270);
pub(crate) const GET_STYLE: usize = code(0x0C8D_0072);
pub(crate) const REFRESH_STYLE: usize = code(0x0C38_A3D8);
pub(crate) const REFRESH_SIZE: usize = code(0x0C92_8A50);
pub(crate) const LISTEN: usize = code(0x0C38_2228);
pub(crate) const SET_SCROLL_DIRECTION: usize = code(0x0C38_1044);
pub(crate) const SET_SCROLLBAR: usize = code(0x0C38_9312);
pub(crate) const UPDATE_LAYOUT: usize = code(0x0C38_9DC8);
pub(crate) const SCROLLED: usize = code(0x0C38_2566);
pub(crate) const SCROLL_BY: usize = code(0x0C38_93B8);
pub(crate) const READJUST_SCROLL: usize = code(0x0C38_94BC);
pub(crate) const SET_TEXT: usize = code(0x0C3B_556C);
pub(crate) const SET_LONG_MODE: usize = code(0x0C3B_5A44);
pub(crate) const SET_IMAGE: usize = code(0x0C3B_486C);
pub(crate) const CREATE_FONT: usize = code(0x0C49_5AF0);
pub(crate) const TAKE_PICTURE: usize = code(0x0C6A_FF58);
pub(crate) const FREE_PICTURE: usize = code(0x0C6A_FFB4);
pub(crate) const SET_TITLE: usize = code(0x0C51_08D0);
pub(crate) const SCREEN_STATE: usize = code(0x0C6D_0618);

// ---- data ----

/// The registration of the band's own callbacks.
pub(crate) const CORE_BT_REGISTRATION_HANDLE: usize = 0;
/// The table of the band's own callbacks.
pub(crate) const STOCK_BT_CALLBACK_DESCRIPTOR: usize = 0;
/// The client of the program "miwear_bluetooth".
pub(crate) const BT_SHARED_ADAPTER: usize = 0x200D_B0F8;
/// Leads to the records of the radio links.
pub(crate) const RADIO_LINKS: usize = 0x200B_E96C;
/// The word that holds the function for what the radio chip tells.
pub(crate) const GAP_HOST_RECEIVE_SLOT: usize = 0x200B_DB60;
/// The Bluetooth task, once it runs.
pub(crate) const BT_L2CAP_OWNER: usize = 0x200B_E970;
/// Leads to the list of the band's service records.
pub(crate) const SDP_RECORDS: usize = 0x200B_E974;
/// The Classic address of the phone that the band belongs to.
pub(crate) const BOUND_PHONE: usize = 0x200D_B0CB;
/// The running task's record.
pub(crate) const THIS_TASK: usize = 0x200B_058C;
/// The lock in front of all files on /data.
pub(crate) const YAFFS_MUTEX: usize = 0x2007_E2F4;
/// The widget classes.
pub(crate) const PLAIN: usize = 0x2CA2_1490;
pub(crate) const LABEL: usize = 0x2CA2_74E8;
pub(crate) const IMAGE: usize = 0x2CA2_65DC;
pub(crate) const TITLE: usize = 0x2CA4_EF28;
/// `lv_global.style_refresh`, a byte.
pub const STYLE_REFRESH: usize = 0x200B_D2F0;
/// Leads to the heap for pictures.
pub(crate) const STORE: usize = 0x200B_D4D4;
/// Where the firmware keeps its constants, widget classes among them.
pub(crate) const CONSTANTS: core::ops::Range<usize> = 0x2C0C_0000..0x2CC9_027C;
/// Where a task's record has its name, and where that of its group has the open files.
pub(crate) const TASK_NAME: usize = 0xa4;
pub(crate) const GROUP_FILES: usize = 0x60;
/// The large memory. It holds the heap.
pub(crate) const PSRAM: core::ops::Range<usize> = 0x3C00_0000..0x3D00_0000;
