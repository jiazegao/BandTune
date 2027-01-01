//! The icon files. The band draws pictures only from files, and a Canopus package brings none
//! along, so the app writes them itself when a version starts for the first time.

use core::ffi::CStr;
use core::fmt::Write;

use crate::band::*;
use band_player_core::icons::{self, APP_HEAD, APP_SIZE, HEAD, ICONS, ROW};

use super::files::write_all;

/// The folder that Canopus keeps for this module; its "Clear Env" deletes it.
pub const FOLDER: &str = "/data/canopus/m.bandtune";
const FOLDER_PATH: &CStr = c"/data/canopus/m.bandtune";
pub const APP_ICON: &CStr = c"/data/canopus/m.bandtune/app.bin";
/// Is written last, and holds [`icons::stamp`]. Without it the others may not be whole.
const DONE: &CStr = c"/data/canopus/m.bandtune/icons.ok";

/// Makes sure that all icons are there. False: some are not.
pub fn prepare() -> bool {
    let stamp = icons::stamp().to_le_bytes();
    if read_stamp() == Some(stamp) {
        return true;
    }
    unsafe { nuttx_mkdir(FOLDER_PATH.as_ptr().cast(), 0o777) };
    super::files::delete(DONE);
    let mut row = [0; ROW];
    let mut whole = picture(APP_ICON.as_ptr().cast(), &APP_HEAD, APP_SIZE, |y| {
        icons::app_row(y, &mut row);
        row
    });
    for icon in &ICONS {
        let mut path = Path::new();
        // It always fits.
        let _ = write!(path, "{FOLDER}/{}", icon.name);
        whole &= picture(path.0.as_ptr(), &icon.head(), icon.size(), |y| {
            icon.row(y, &mut row);
            row
        });
    }
    whole && file(DONE.as_ptr().cast(), |fd| write_all(fd, &stamp))
}

/// Takes them all away again, and the folder's other files with them.
pub fn delete_one() -> Result<bool, i32> {
    super::files::delete_one(FOLDER_PATH)
}

fn read_stamp() -> Option<[u8; 4]> {
    let fd = unsafe { nuttx_open(DONE.as_ptr().cast(), O_RDONLY) };
    if fd < 0 {
        return None;
    }
    let mut stamp = [0; 4];
    let read = super::files::read_all(fd, &mut stamp);
    unsafe { nuttx_close(fd) };
    (read == 4).then_some(stamp)
}

/// Writes one picture, `size` pixels wide and high.
fn picture(
    path: *const u8,
    head: &[u8; HEAD],
    size: usize,
    mut row: impl FnMut(usize) -> [u8; ROW],
) -> bool {
    let own = screen::picture_head(head);
    file(path, |fd| {
        write_all(fd, own.as_ref().map_or(head, |own| own))
            && (0..size).all(|y| row(y).get(..size * 4).is_some_and(|row| write_all(fd, row)))
    })
}

fn file(path: *const u8, write: impl FnOnce(i32) -> bool) -> bool {
    unsafe {
        nuttx_unlink(path);
        let fd = nuttx_create(path, 2 | 4, 0o644);
        if fd < 0 {
            return false;
        }
        let written = write(fd);
        nuttx_close(fd) == 0 && written
    }
}

/// A path that ends in a zero.
struct Path([u8; 64], usize);

impl Path {
    const fn new() -> Self {
        Self([0; 64], 0)
    }
}

impl Write for Path {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.1 + text.len();
        if end >= self.0.len() {
            return Err(core::fmt::Error);
        }
        self.0[self.1..end].copy_from_slice(text.as_bytes());
        self.1 = end;
        Ok(())
    }
}
