//! Where things are in firmware 3.1.190 of the Xiaomi Smart Band 9 Pro, in its edition for China.
//!
//! Found by comparing this firmware with the Band 10's, function by function. The service for
//! searching and pairing was described by Canopus for the older 3.1.175 (commit 79a89d23); its
//! functions are the same here, in other places. Most Bluetooth addresses in
//! `targets/xiaomi-band-9-pro-3.1.190` of Canopus are not right.

use crate::code;

/// What Canopus calls this firmware.
pub const TARGET_ID: &str = "xiaomi-band-9-pro-3.1.190";
/// Two texts that only this firmware has in these places.
pub(crate) const VERSION: (usize, &[u8]) = (0x0C08_0810, b"3.1.190");
pub(crate) const BUILD: (usize, &[u8]) =
    (0x0C08_0850, b"CONBINE_LTALM054_T1190_09161923_release_6006");

// ---- functions ----

// Tasks, clock and files.
pub(crate) const CLOCK_GETTIME: usize = code(0x0C0B_B094);
/// Where the calling task finds `errno`.
pub(crate) const ERRNO_LOCATION: usize = code(0x0C0E_4120);
pub(crate) const OPENDIR: usize = code(0x0C0E_4138);
pub(crate) const CLOSEDIR: usize = code(0x0C0E_4170);
pub(crate) const READDIR: usize = code(0x0C0E_4198);
pub(crate) const OPEN: usize = code(0x0C37_E30C);
pub(crate) const CLOSE: usize = code(0x0C37_DBA4);
pub(crate) const READ: usize = code(0x0C37_F458);
pub(crate) const WRITE: usize = code(0x0C37_F0FC);
pub(crate) const LSEEK: usize = code(0x0C37_E1F4);
pub(crate) const MKDIR: usize = code(0x0C37_E248);
pub(crate) const RENAME: usize = code(0x0C37_F490);
pub(crate) const UNLINK: usize = code(0x0C37_FE00);
pub(crate) const FSYNC: usize = code(0x0C37_FE20);
pub(crate) const STATFS: usize = code(0x0C37_FC74);
/// Calls a function after a time, on a task of its own.
pub(crate) const WORK_QUEUE: usize = code(0x0C0C_26AC);
/// Changes the priority of a task.
pub(crate) const NXSCHED_SET_PARAM: usize = code(0x0C0B_BBC0);

// Bluetooth.
/// The heap that the Bluetooth stack uses.
pub(crate) const BT_ALLOC: usize = code(0x0C0F_1170);
pub(crate) const BT_FREE: usize = code(0x0C0F_0790);
/// Has the Bluetooth task call a function.
pub(crate) const BT_QUEUE_EXTERNAL: usize = code(0x0C39_6B88);
/// Frees the argument of such a call that never came.
pub(crate) const BT_QUEUE_FREE: usize = code(0x0C38_E350);
/// A packet for L2CAP.
pub(crate) const BT_BUFFER_NEW: usize = code(0x0C38_EAC0);
/// Receives what the radio chip tells about links.
pub(crate) const GAP_HOST_STOCK_RECEIVE: usize = code(0x0C39_7A1C);
/// Opens a channel. Only on the Bluetooth task.
pub(crate) const BT_L2CAP_CONNECT: usize = code(0x0C39_A0FC);
pub(crate) const BT_L2CAP_DISCONNECT: usize = code(0x0C39_A180);
pub(crate) const BT_L2CAP_SUBMIT_CID: usize = code(0x0C39_A1A8);
pub(crate) const SDP_SET_RAW_ATTRIBUTE: usize = code(0x0C39_A32E);
/// Publishes a service record.
pub(crate) const SDP_COMMIT: usize = code(0x0C39_A4C0);
pub(crate) const SDP_UNREGISTER: usize = code(0x0C39_A5D8);
/// The Bluetooth service, which a client is made for.
pub(crate) const BT_SERVICE: usize = code(0x0C3B_995C);
/// Makes a client: the service, where to put it, its callbacks.
pub(crate) const BT_CLIENT_NEW: usize = code(0x0C3B_92DC);
pub(crate) const BT_SEARCH_START: usize = code(0x0C3B_D654);
pub(crate) const BT_SEARCH_STOP: usize = code(0x0C3B_D6C0);
pub(crate) const BT_PAIR: usize = code(0x0C3B_D474);
pub(crate) const BT_UNPAIR: usize = code(0x0C3B_D52C);
pub(crate) const BT_ANSWER_PAIRING: usize = code(0x0C3B_D3DC);
pub(crate) const BT_CONFIRM_PAIRING: usize = code(0x0C3B_D428);
/// The devices that the band is paired with.
pub(crate) const BT_BONDED: usize = code(0x0C3B_D578);

// Drawing.
pub(crate) const CREATE: usize = code(0x0C23_EF90);
pub(crate) const INITIALIZE: usize = code(0x0C23_E908);
pub(crate) const REMOVE_STYLE: usize = code(0x0C24_0D2C);
pub(crate) const DELETE: usize = code(0x0C24_2784);
pub(crate) const CHILD: usize = code(0x0C24_073C);
pub(crate) const CHILDREN: usize = code(0x0C24_075E);
pub(crate) const INDEX: usize = code(0x0C24_08D0);
pub(crate) const ADD_FLAG: usize = code(0x0C23_BA44);
pub(crate) const REMOVE_FLAG: usize = code(0x0C23_BABA);
pub(crate) const SET_STYLE: usize = code(0x0C24_2E8A);
pub(crate) const GET_STYLE: usize = code(0x0C4D_9782);
pub(crate) const REFRESH_STYLE: usize = code(0x0C24_0BCC);
pub(crate) const REFRESH_SIZE: usize = code(0x0C50_2318);
pub(crate) const LISTEN: usize = code(0x0C24_1158);
pub(crate) const SET_SCROLL_DIRECTION: usize = code(0x0C23_EA14);
pub(crate) const SET_SCROLLBAR: usize = code(0x0C23_E9EE);
pub(crate) const UPDATE_LAYOUT: usize = code(0x0C23_C880);
pub(crate) const SCROLLED: usize = code(0x0C23_BD02);
pub(crate) const SCROLL_BY: usize = code(0x0C24_24BC);
pub(crate) const READJUST_SCROLL: usize = code(0x0C24_26E4);
pub(crate) const SET_TEXT: usize = code(0x0C26_3E08);
pub(crate) const SET_LONG_MODE: usize = code(0x0C26_44D8);
pub(crate) const SET_IMAGE: usize = code(0x0C26_17D8);
pub(crate) const CREATE_FONT: usize = code(0x0C26_65F0);
pub(crate) const TAKE_PICTURE: usize = code(0x0C43_B6F4);
pub(crate) const FREE_PICTURE: usize = code(0x0C43_478A);
pub(crate) const SET_TITLE: usize = code(0x0C27_01BE);
pub(crate) const SCREEN_STATE: usize = code(0x0C44_8910);

// ---- data ----

/// The table of the band's own callbacks.
pub(crate) const STOCK_BT_CALLBACK_DESCRIPTOR: usize = 0x200A_145C;
/// The band's own client.
pub(crate) const STOCK_CLIENT: usize = 0x200B_AD90;
/// Bits that tell whether Bluetooth is there.
pub(crate) const BT_STACK_STATE: usize = 0x200D_52D4;
/// Leads to the records of the radio links.
pub(crate) const RADIO_LINKS: usize = 0x200D_4E84;
/// The Bluetooth task, once it runs.
pub(crate) const BT_L2CAP_OWNER: usize = 0x200D_4E88;
/// Leads to the list of the band's service records.
pub(crate) const SDP_RECORDS: usize = 0x200D_4EDC;
/// The Classic address of the phone that the band belongs to.
pub(crate) const BOUND_PHONE: usize = 0x200B_A49E;
/// The running task's record.
pub(crate) const THIS_TASK: usize = 0x200B_11D0;
/// The lock in front of all files on /data.
pub(crate) const YAFFS_MUTEX: usize = 0x200A_CE60;
/// The widget classes.
pub(crate) const PLAIN: usize = 0x2C67_D8AC;
pub(crate) const LABEL: usize = 0x2C68_34B0;
pub(crate) const IMAGE: usize = 0x2C68_25BC;
pub(crate) const TITLE: usize = 0x2C68_DAB8;
/// `lv_global.style_refresh`, a byte.
pub const STYLE_REFRESH: usize = 0x200A_1CC5;
/// Where the firmware keeps its constants, widget classes among them.
pub(crate) const CONSTANTS: core::ops::Range<usize> = 0x2C08_0000..0x2C7E_A438;
/// The large memory. It holds the heap.
pub(crate) const PSRAM: core::ops::Range<usize> = 0x3C00_0000..0x3E00_0000;
