#![no_std]

pub const START: u32 = 1;
pub const CALL: u32 = 2;
pub const STOP: u32 = 3;

pub type Entry = unsafe extern "C" fn(u32, *const u8, usize, *mut u8, usize, *mut usize) -> i32;

pub unsafe fn bytes(data: *const u8, size: usize) -> Option<&'static [u8]> {
    if data.is_null() {
        return None;
    }
    Some(unsafe { core::slice::from_raw_parts(data, size) })
}
