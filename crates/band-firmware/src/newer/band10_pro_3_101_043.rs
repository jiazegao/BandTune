//! Where things are in firmware 3.101.043 of the Xiaomi Smart Band 10 Pro.
//!
//! Taken from Canopus (`targets/xiaomi-band-10-pro-3.101.043`), where each place was found by
//! reading the firmware, and a few from the notes of the Chaos project (Apache-2.0). Part of the
//! drawing code runs from memory: 0x1C.. and 0x002B.. are such places.

use crate::code;

/// What Canopus calls this firmware.
pub const TARGET_ID: &str = "xiaomi-band-10-pro-3.101.043";
/// Two texts that only this firmware has in these places.
pub(crate) const VERSION: (usize, &[u8]) = (0x0C0C_0810, b"3.101.043");
pub(crate) const BUILD: (usize, &[u8]) = (0x0C0C_0850, b"CONBINE_LTALM078_T3.101.043_08041658");

// ---- functions ----

// Tasks, clock and files.
pub(crate) const CLOCK_GETTIME: usize = code(0x0C20_1FE0);
pub(crate) const ERRNO_LOCATION: usize = code(0x0C1E_45BC);
pub(crate) const OPENDIR: usize = code(0x0C1E_4528);
pub(crate) const READDIR: usize = code(0x0C1E_4590);
pub(crate) const CLOSEDIR: usize = code(0x0C1E_4564);
pub(crate) const OPEN: usize = code(0x0C1D_0A28);
pub(crate) const CLOSE: usize = code(0x0C1B_9D80);
pub(crate) const READ: usize = code(0x0C1D_129C);
pub(crate) const WRITE: usize = code(0x0C1D_2640);
pub(crate) const LSEEK: usize = code(0x0C1D_0524);
pub(crate) const MKDIR: usize = code(0x0C1D_05E8);
pub(crate) const RENAME: usize = code(0x0C1D_12E8);
/// Not certain: Chaos has 0x0C1D_2444 for it. To be looked at in the firmware before it is used.
pub(crate) const UNLINK: usize = code(0x0C1D_2354);
pub(crate) const FSYNC: usize = code(0x0C1D_2A7C);
/// Without it the firmware's own timers are used, see `timers`.
pub(crate) const WORK_QUEUE: usize = 0;
pub(crate) const NXSCHED_SET_PARAM: usize = 0;
/// Without it a file tells the free storage, see `files`.
pub(crate) const STATFS: usize = 0;

// Bluetooth.
pub(crate) const BT_ALLOC: usize = code(0x0C84_0C54);
pub(crate) const BT_FREE: usize = code(0x0C84_0C60);
pub(crate) const BT_QUEUE_EXTERNAL: usize = code(0x0C7E_B9CC);
pub(crate) const BT_QUEUE_FREE: usize = 0;
pub(crate) const BT_BUFFER_NEW: usize = code(0x0C7E_AFBC);
pub(crate) const BT_L2CAP_CONNECT: usize = code(0x0C80_5B0C);
pub(crate) const BT_L2CAP_DISCONNECT: usize = code(0x0C80_5B38);
pub(crate) const BT_L2CAP_SUBMIT_CID: usize = code(0x0C80_5BE8);
pub(crate) const SDP_BUILDER_CREATE: usize = code(0x0C80_A684);
pub(crate) const SDP_SET_RAW_ATTRIBUTE: usize = code(0x0C80_8244);
pub(crate) const SDP_COMMIT: usize = code(0x0C80_8648);
pub(crate) const SDP_UNREGISTER: usize = code(0x0C80_A734);
pub(crate) const GAP_HOST_STOCK_RECEIVE: usize = code(0x0C7E_C47C);
pub(crate) const BT_TIMER_ADD: usize = code(0x0C7E_B270);
pub(crate) const BT_TIMER_CANCEL: usize = code(0x0C7E_B33C);
pub(crate) const BT_ADAPTER_GET_INSTANCE: usize = code(0x0CA4_0F68);
pub(crate) const BT_ADAPTER_REGISTER: usize = code(0x0C3A_F3E8);
pub(crate) const BT_ADAPTER_UNREGISTER: usize = code(0x0C3A_F450);
pub(crate) const BT_ADAPTER_GET_STATE: usize = code(0x0C3A_F4F4);
pub(crate) const BT_DISCOVERY_START: usize = code(0x0C3A_F524);
pub(crate) const BT_DISCOVERY_STOP: usize = code(0x0C3A_F550);
pub(crate) const BT_SET_SCAN_MODE: usize = code(0x0C3B_56A8);
pub(crate) const BT_GET_SCAN_MODE: usize = code(0x0C3B_5698);
pub(crate) const BT_PAIR_REQUEST_REPLY: usize = code(0x0C3B_0050);
pub(crate) const BT_PAIR_DISPLAY_REPLY: usize = code(0x0C3A_FF64);
pub(crate) const BT_GET_BOND_STATE: usize = code(0x0C3B_5A60);
pub(crate) const BT_GET_PAIRING_STATE: usize = code(0x0C3B_60A0);
pub(crate) const BT_CREATE_BOND: usize = code(0x0C3B_6898);
pub(crate) const BT_REMOVE_BOND: usize = code(0x0C3B_697C);
/// The band's own answer to a pairing request.
pub(crate) const CORE_BT_PAIR_REQUEST_CALLBACK: usize = code(0x0C70_9E90);

// Drawing.
/// `lv_obj_create`, from Chaos.
pub(crate) const CREATE_PLAIN: usize = code(0x0C58_81E0);
pub(crate) const CREATE_LABEL: usize = code(0x0C58_8F30);
pub(crate) const CREATE_IMAGE: usize = code(0x1C06_CAC0);
pub(crate) const DELETE: usize = code(0x0C58_8DE8);
pub(crate) const ADD_FLAG: usize = code(0x0CAC_00C0);
pub(crate) const REMOVE_FLAG: usize = code(0x0C58_91B0);
pub(crate) const SET_STYLE: usize = code(0x0CAC_0BB0);
/// Answers the value that counts, whoever set it.
pub(crate) const GET_STYLE: usize = code(0x0C58_9448);
/// Worked out from the table of what is copied: in the flash it is at 0x0C10_70AC.
pub(crate) const REFRESH_STYLE: usize = code(0x002B_D240);
pub(crate) const UPDATE_LAYOUT: usize = code(0x1C02_C760);
pub(crate) const LISTEN: usize = code(0x0C58_83F0);
pub(crate) const SET_SCROLL_DIRECTION: usize = code(0x1C02_CBE8);
pub(crate) const SET_SCROLLBAR: usize = code(0x1C02_CBBC);
pub(crate) const SCROLL_BY: usize = code(0x1C02_D708);
/// Stays inside the page.
pub(crate) const SCROLL_TO: usize = code(0x1C02_DDB0);
pub(crate) const SET_TEXT: usize = code(0x0C58_9490);
pub(crate) const SET_LONG_MODE: usize = code(0x0C58_8BF8);
pub(crate) const SET_IMAGE: usize = code(0x1C06_CEB4);
/// Font manager, then a record with name, pixels and style.
pub(crate) const CREATE_FONT: usize = code(0x0C85_F6CC);
/// Width, height, format, bytes of a row.
pub(crate) const CREATE_BUFFER: usize = code(0x0C58_7F38);
pub(crate) const TAKE_PICTURE: usize = code(0x0CAC_0878);
pub(crate) const FREE_PICTURE: usize = code(0x0CAC_0DB8);
/// Answers 2 when the screen is on.
pub(crate) const SCREEN_STATE: usize = code(0x0CA7_2F3C);

// ---- data ----

/// The client that all programs share, and the band's own registration with it.
pub(crate) const BT_SHARED_ADAPTER: usize = 0x2012_6738;
pub(crate) const CORE_BT_REGISTRATION_HANDLE: usize = 0x2012_6734;
/// The table of the band's own callbacks.
pub(crate) const STOCK_BT_CALLBACK_DESCRIPTOR: usize = 0x2CD4_A744;
/// The Bluetooth task, once it runs.
pub(crate) const BT_L2CAP_OWNER: usize = 0x2013_BDBC;
/// The word that holds the function for what the radio chip tells.
pub(crate) const GAP_HOST_RECEIVE_SLOT: usize = 0x2013_C144;
/// `lv_global.style_refresh`, a byte.
pub(crate) const STYLE_REFRESH: usize = 0x2010_319C;
/// Leads to the record with the font manager in word 7.
pub(crate) const UI_KIT: usize = 0x2010_3174;
pub(crate) const THIS_TASK: usize = 0x200B_24D4;
pub(crate) const YAFFS_MUTEX: usize = 0;
/// From the notes of the original module.
pub(crate) const RADIO_LINKS: usize = 0x2013_BDB4;
/// The constants of the firmware, widget classes among them.
pub(crate) const CONSTANTS: core::ops::Range<usize> = 0x2C0C_0000..0x2D00_0000;
/// The large memory. It holds the heap.
pub(crate) const PSRAM: core::ops::Range<usize> = 0x3C00_0000..0x3E00_0000;
