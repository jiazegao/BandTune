//! Where things are in firmware 3.101.043 of the Xiaomi Smart Band 10 Pro, in its editions for China.
//!
//! From Canopus (`targets/xiaomi-band-10-pro-3.101.043`), from the notes of the Chaos project
//! (Apache-2.0), and read in the firmware itself by comparing it with the Band 10's and the
//! Band 11's. Much of the drawing code runs from memory: 0x1C.. and 0x002B.. are such places.

use crate::code;

/// What Canopus calls this firmware.
pub const TARGET_ID: &str = "xiaomi-band-10-pro-3.101.043";
/// Two texts that only this firmware has in these places.
pub(crate) const VERSION: (usize, &[u8]) = (0x0C0C_0810, b"3.101.043");
pub(crate) const BUILD: (usize, &[u8]) = (0x0C0C_0850, b"CONBINE_LTALM078_T3.101.043_08041658");

// ---- functions ----

// Tasks, clock and files.
/// Calls a function for every task.
pub(crate) const NXSCHED_FOREACH: usize = code(0x0C20_5E54);
pub(crate) const CLOCK_GETTIME: usize = code(0x0C20_1FE0);
/// Where the calling task finds `errno`.
pub(crate) const ERRNO_LOCATION: usize = code(0x0C1E_45BC);
pub(crate) const OPENDIR: usize = code(0x0C1E_4528);
pub(crate) const CLOSEDIR: usize = code(0x0C1E_4564);
pub(crate) const READDIR: usize = code(0x0C1E_4590);
pub(crate) const OPEN: usize = code(0x0C1D_0A28);
pub(crate) const CLOSE: usize = code(0x0C1B_9D80);
pub(crate) const READ: usize = code(0x0C1D_129C);
pub(crate) const WRITE: usize = code(0x0C1D_2640);
pub(crate) const LSEEK: usize = code(0x0C1D_0524);
pub(crate) const MKDIR: usize = code(0x0C1D_05E8);
pub(crate) const RENAME: usize = code(0x0C1D_12E8);
pub(crate) const UNLINK: usize = code(0x0C1D_2444);
pub(crate) const FSYNC: usize = code(0x0C1D_2A7C);
pub(crate) const STATFS: usize = code(0x0C1D_2250);
pub(crate) const FILES_GETFILEP: usize = code(0x0C1B_90DC);
pub(crate) const FS_PUTFILEP: usize = code(0x0C1B_979C);
pub(crate) const PSOCK_SENDMSG: usize = code(0x0C1F_D8A0);
pub(crate) const UV_MUTEX_LOCK: usize = code(0x0C2D_CDA8);
pub(crate) const UV_MUTEX_UNLOCK: usize = code(0x0C2D_CDC4);
pub(crate) const UV_SEM_WAIT: usize = code(0x0C2D_CEEC);
/// Calls a function after a time, on a task of its own.
pub(crate) const WORK_QUEUE: usize = code(0x0C20_A59C);
/// Changes the priority of a task.
pub(crate) const NXSCHED_SET_PARAM: usize = code(0x0C20_5A34);

// Bluetooth.
/// The heap that the Bluetooth stack uses.
pub(crate) const BT_ALLOC: usize = code(0x0C84_0C54);
pub(crate) const BT_FREE: usize = code(0x0C84_0C60);
/// Has the Bluetooth task call a function.
pub(crate) const BT_QUEUE_EXTERNAL: usize = code(0x0C7E_B9CC);
/// Frees the argument of such a call that never came.
pub(crate) const BT_QUEUE_FREE: usize = code(0x0C6B_9CF0);
/// A packet for L2CAP.
pub(crate) const BT_BUFFER_NEW: usize = code(0x0C7E_AFBC);
/// Receives what the radio chip tells about links.
pub(crate) const GAP_HOST_STOCK_RECEIVE: usize = code(0x0C7E_C47C);
/// Opens a channel. Only on the Bluetooth task.
pub(crate) const BT_L2CAP_CONNECT: usize = code(0x0C80_5B0C);
pub(crate) const BT_L2CAP_DISCONNECT: usize = code(0x0C80_5B38);
pub(crate) const BT_L2CAP_SUBMIT_CID: usize = code(0x0C80_5BE8);
pub(crate) const SDP_SET_RAW_ATTRIBUTE: usize = code(0x0C80_8244);
/// Publishes a service record.
pub(crate) const SDP_COMMIT: usize = code(0x0C80_8648);
pub(crate) const SDP_UNREGISTER: usize = code(0x0C80_A734);
/// Adds a table of callbacks to the Bluetooth client.
pub(crate) const BT_ADAPTER_REGISTER: usize = code(0x0C3A_F3E8);
/// Takes one out again.
pub(crate) const BT_ADAPTER_UNREGISTER: usize = code(0x0C3A_F450);
/// The band's own answer to a pairing request.
pub(crate) const CORE_BT_PAIR_REQUEST_CALLBACK: usize = code(0x0C70_9E90);

// Drawing.
pub(crate) const CREATE: usize = code(0x1C02_8F80);
pub(crate) const INITIALIZE: usize = code(0x1C02_9074);
pub(crate) const DELETE: usize = code(0x1C02_EB88);
pub(crate) const CHILD: usize = code(0x1C02_F108);
pub(crate) const CHILDREN: usize = code(0x1C02_F1A0);
pub(crate) const INDEX: usize = code(0x1C02_F1F0);
pub(crate) const ADD_FLAG: usize = code(0x1C02_8BD8);
pub(crate) const REMOVE_FLAG: usize = code(0x1C02_8C84);
pub(crate) const SET_STYLE: usize = code(0x002B_D924);
pub(crate) const GET_STYLE: usize = code(0x002B_CA70);
pub(crate) const REFRESH_STYLE: usize = code(0x002B_D240);
pub(crate) const REFRESH_SIZE: usize = code(0x1C02_B374);
pub(crate) const LISTEN: usize = code(0x002B_F7AC);
pub(crate) const SET_SCROLL_DIRECTION: usize = code(0x1C02_CBE8);
pub(crate) const SET_SCROLLBAR: usize = code(0x1C02_CBBC);
pub(crate) const UPDATE_LAYOUT: usize = code(0x1C02_C760);
pub(crate) const SCROLLED: usize = code(0x1C02_CCFC);
pub(crate) const SCROLL_BY: usize = code(0x1C02_D708);
pub(crate) const READJUST_SCROLL: usize = code(0x1C02_E724);
pub(crate) const SET_TEXT: usize = code(0x1C06_F038);
pub(crate) const SET_LONG_MODE: usize = code(0x1C06_F15C);
pub(crate) const SET_IMAGE: usize = code(0x1C06_CEB4);
pub(crate) const CREATE_FONT: usize = code(0x0C86_03B0);
pub(crate) const TAKE_PICTURE: usize = code(0x0CA5_FB18);
pub(crate) const FREE_PICTURE: usize = code(0x0CA5_FB74);
pub(crate) const SET_TITLE: usize = code(0x0C4C_A950);
pub(crate) const SCREEN_STATE: usize = code(0x0CA7_2F3C);

// ---- data ----

/// The registration of the band's own callbacks.
pub(crate) const CORE_BT_REGISTRATION_HANDLE: usize = 0x2012_6734;
/// The table of the band's own callbacks.
pub(crate) const STOCK_BT_CALLBACK_DESCRIPTOR: usize = 0x2CD4_A744;
/// The client of the program "miwear_bluetooth".
pub(crate) const BT_SHARED_ADAPTER: usize = 0x2012_6738;
/// Leads to the records of the radio links.
pub(crate) const RADIO_LINKS: usize = 0x2013_BDB4;
/// The word that holds the function for what the radio chip tells.
pub(crate) const GAP_HOST_RECEIVE_SLOT: usize = 0x2013_C144;
/// The Bluetooth task, once it runs.
pub(crate) const BT_L2CAP_OWNER: usize = 0x2013_BDBC;
/// Leads to the list of the band's service records.
pub(crate) const SDP_RECORDS: usize = 0x2013_C038;
/// The Classic address of the phone that the band belongs to.
pub(crate) const BOUND_PHONE: usize = 0x2012_64A6;
/// The running task's record.
pub(crate) const THIS_TASK: usize = 0x200B_24D4;
/// The lock in front of all files on /data.
pub(crate) const YAFFS_MUTEX: usize = 0x200C_8558;
/// The widget classes.
pub(crate) const PLAIN: usize = 0x2CCE_0308;
pub(crate) const LABEL: usize = 0x2CCE_6880;
pub(crate) const IMAGE: usize = 0x2CCE_61EC;
pub(crate) const TITLE: usize = 0x2CD1_ACA8;
/// `lv_global.style_refresh`, a byte.
pub const STYLE_REFRESH: usize = 0x2010_319C;
/// Leads to the heap for pictures.
pub(crate) const STORE: usize = 0x2010_337C;
/// Where the firmware keeps its constants, widget classes among them.
pub(crate) const CONSTANTS: core::ops::Range<usize> = 0x2C0C_0000..0x2CDE_8190;
/// Where a task's record has its name, and where that of its group has the open files.
pub(crate) const TASK_NAME: usize = 0xc4;
pub(crate) const GROUP_FILES: usize = 0x2d0;
/// The large memory. It holds the heap.
pub(crate) const PSRAM: core::ops::Range<usize> = 0x3C00_0000..0x3E00_0000;
