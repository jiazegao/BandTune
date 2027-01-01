//! Where things are in firmware 3.1.33 of the Xiaomi Smart Band 10, build
//! `e1fe402:nx_bestbsp_ap`, SHA-256 of its image
//! `f8d5e314c6297e43d24078c5dc1f3b7205612d9a49f8d29d2ec45a2f959b9df7`.
//!
//! Every address was read from exactly this image and belongs to no other one. None of the
//! firmware itself is in this project.

use crate::code;

/// What Canopus calls this firmware.
pub const TARGET_ID: &str = "xiaomi-band-10-3.1.33";
/// Two texts that only this firmware has in these places.
pub(crate) const VERSION: (usize, &[u8]) = (0x0C64_D8F9, b"3.1.33");
pub(crate) const BUILD: (usize, &[u8]) = (0x0C7C_CA47, b"e1fe402:nx_bestbsp_ap");

// ---- functions ----

/// Calls a function for every task.
pub(crate) const NXSCHED_FOREACH: usize = code(0x0C0E_877C);
pub(crate) const CLOCK_GETTIME: usize = code(0x0C0E_A200);
/// Where the calling task finds `errno`.
pub(crate) const ERRNO_LOCATION: usize = code(0x0C11_2E00);
pub(crate) const OPENDIR: usize = code(0x0C11_2E18);
pub(crate) const CLOSEDIR: usize = code(0x0C11_2E50);
pub(crate) const READDIR: usize = code(0x0C11_2E78);
pub(crate) const BT_FREE: usize = code(0x0C11_EEE8);
/// The heap that the Bluetooth stack uses.
pub(crate) const BT_ALLOC: usize = code(0x0C12_1DC8);
pub(crate) const UV_MUTEX_LOCK: usize = code(0x0C1C_13BC);
pub(crate) const UV_MUTEX_UNLOCK: usize = code(0x0C1C_13D8);
pub(crate) const UV_SEM_WAIT: usize = code(0x0C1C_2CB8);
/// The band's own answer to a pairing request.
pub(crate) const CORE_BT_PAIR_REQUEST_CALLBACK: usize = code(0x0C1C_F520);
pub(crate) const FILES_GETFILEP: usize = code(0x0C38_F664);
pub(crate) const FS_PUTFILEP: usize = code(0x0C39_2774);
pub(crate) const CLOSE: usize = code(0x0C39_4D10);
pub(crate) const LSEEK: usize = code(0x0C39_5374);
pub(crate) const MKDIR: usize = code(0x0C39_53C0);
pub(crate) const OPEN: usize = code(0x0C39_547C);
pub(crate) const READ: usize = code(0x0C39_55DC);
pub(crate) const RENAME: usize = code(0x0C39_561C);
pub(crate) const UNLINK: usize = code(0x0C39_5AA8);
pub(crate) const WRITE: usize = code(0x0C39_5AC6);
pub(crate) const FSYNC: usize = code(0x0C39_5B0E);
/// Frees the argument of such a call that never came.
pub(crate) const BT_QUEUE_FREE: usize = code(0x0C3B_0C38);
/// A packet for L2CAP.
pub(crate) const BT_BUFFER_NEW: usize = code(0x0C3B_2BE4);
/// Has the Bluetooth task call a function.
pub(crate) const BT_QUEUE_EXTERNAL: usize = code(0x0C3B_3DA0);
/// Receives what the radio chip tells about links.
pub(crate) const GAP_HOST_STOCK_RECEIVE: usize = code(0x0C3B_4AD4);
/// Opens a channel. Only on the Bluetooth task.
pub(crate) const BT_L2CAP_CONNECT: usize = code(0x0C3C_49C8);
pub(crate) const BT_L2CAP_DISCONNECT: usize = code(0x0C3C_4A18);
pub(crate) const BT_L2CAP_SUBMIT_CID: usize = code(0x0C3C_4A40);
pub(crate) const SDP_SET_RAW_ATTRIBUTE: usize = code(0x0C3C_AE52);
/// Publishes a service record.
pub(crate) const SDP_COMMIT: usize = code(0x0C3C_B078);
pub(crate) const SDP_UNREGISTER: usize = code(0x0C3C_B190);
/// Adds a table of callbacks to the Bluetooth client.
pub(crate) const BT_ADAPTER_REGISTER: usize = code(0x0C4C_8852);
/// Takes one out again.
pub(crate) const BT_ADAPTER_UNREGISTER: usize = code(0x0C4C_88A8);
pub(crate) const PSOCK_SENDMSG: usize = code(0x0C51_07EC);
/// Calls a function after a time, on a task of its own.
pub(crate) const WORK_QUEUE: usize = code(0x0C0E_A02C);
/// Changes the priority of a task.
pub(crate) const NXSCHED_SET_PARAM: usize = code(0x0C0E_86CC);
/// Names itself: it asserts with "vfs/fs_statfs.c".
pub(crate) const STATFS: usize = code(0x0C39_59F4);

// Drawing.
//
// Many records of this target's symbol files that look right are not (`lvx_object_delete` is
// `strlen` there), so each one was identified again by what its code does.
pub(crate) const CREATE: usize = code(0x0C26_A360);
pub(crate) const INITIALIZE: usize = code(0x0C26_C614);
pub(crate) const DELETE: usize = code(0x0C26_D960);
pub(crate) const CHILD: usize = code(0x0C26_9F08);
pub(crate) const CHILDREN: usize = code(0x0C26_9F2A);
pub(crate) const INDEX: usize = code(0x0C26_A0A0);
pub(crate) const ADD_FLAG: usize = code(0x0C26_0EFC);
pub(crate) const REMOVE_FLAG: usize = code(0x0C26_1020);
pub(crate) const SET_STYLE: usize = code(0x0C26_C9D8);
pub(crate) const GET_STYLE: usize = code(0x0C4F_F8CC);
pub(crate) const REFRESH_STYLE: usize = code(0x0C26_C51C);
pub(crate) const REFRESH_SIZE: usize = code(0x0C54_01E0);
pub(crate) const LISTEN: usize = code(0x0C26_8964);
pub(crate) const SET_SCROLL_DIRECTION: usize = code(0x0C26_8598);
pub(crate) const SET_SCROLLBAR: usize = code(0x0C26_C02E);
pub(crate) const UPDATE_LAYOUT: usize = code(0x0C26_D3C0);
pub(crate) const SCROLLED: usize = code(0x0C26_8CCC);
pub(crate) const SCROLL_BY: usize = code(0x0C26_C0BC);
pub(crate) const READJUST_SCROLL: usize = code(0x0C26_C1C0);
pub(crate) const SET_TEXT: usize = code(0x0C30_C730);
pub(crate) const SET_LONG_MODE: usize = code(0x0C30_D3D0);
pub(crate) const SET_IMAGE: usize = code(0x0C30_B8BC);
pub(crate) const CREATE_FONT: usize = code(0x0C31_59FC);
pub(crate) const TAKE_PICTURE: usize = code(0x0C46_A450);
pub(crate) const FREE_PICTURE: usize = code(0x0C46_A4C8);
pub(crate) const SET_TITLE: usize = code(0x0C37_6BBC);
pub(crate) const SCREEN_STATE: usize = code(0x0C47_2B20);

// ---- data ----

/// The registration of the band's own callbacks.
pub(crate) const CORE_BT_REGISTRATION_HANDLE: usize = 0x2009_CBD4;
/// The client that all programs share.
pub(crate) const BT_SHARED_ADAPTER: usize = 0x2009_CEEC;
/// Leads to the state of the lowest layer of the stack, with the records of the radio links.
pub(crate) const RADIO_LINKS: usize = 0x200B_7610;
/// The Bluetooth task, once it runs.
pub(crate) const BT_L2CAP_OWNER: usize = 0x200B_7864;
/// The table of the band's own callbacks.
pub(crate) const STOCK_BT_CALLBACK_DESCRIPTOR: usize = 0x2C78_2CEC;
/// The running task's record.
pub(crate) const THIS_TASK: usize = 0x2009_3A80;
/// The lock in front of all files on /data.
pub(crate) const YAFFS_MUTEX: usize = 0x2008_EAD4;
/// Leads to the list of the band's service records.
pub(crate) const SDP_RECORDS: usize = 0x200B_7890;
/// The Classic address of the phone that the band belongs to.
pub(crate) const BOUND_PHONE: usize = 0x2009_CD42;
/// The large memory. It holds the heap.
pub(crate) const PSRAM: core::ops::Range<usize> = 0x3C00_0000..0x3D00_0000;
/// Where the firmware keeps its constants, widget classes among them.
pub(crate) const CONSTANTS: core::ops::Range<usize> = 0x2C0A_0000..0x2C80_0000;
/// The widget classes. Each `lv_..._create` passes its own; their names
/// ("obj", "label", "image") are at 0x14.
pub(crate) const PLAIN: usize = 0x2C68_BBA0;
pub(crate) const LABEL: usize = 0x2C6C_BD3C;
pub(crate) const IMAGE: usize = 0x2C6A_8AF4;
/// The class of the page title; `lvx_page_title_create` passes it.
pub(crate) const TITLE: usize = 0x2C6D_A824;
/// `lv_global.style_refresh`, a byte. `lv_obj_class_init_obj` clears it
/// while it applies the theme, so that not every property is taken up alone.
pub const STYLE_REFRESH: usize = 0x200A_234C;
/// Leads to the heap for pictures.
pub(crate) const STORE: usize = 0x200A_2508;
