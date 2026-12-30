pub mod d2d;
pub mod dock;
pub mod flyout;
pub mod motion;
pub mod notch;
pub mod preview;
pub mod theme;
pub mod ui_kit;

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

pub fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}
