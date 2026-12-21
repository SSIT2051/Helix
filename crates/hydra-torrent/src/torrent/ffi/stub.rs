//! A stand-in for platforms without a prebuilt libtorrent bridge. Every call
//! reports `torrent_unsupported`; the rest of the launcher still builds.

use std::ffi::{c_char, c_void};
use std::ptr;

type Raw = *mut c_void;
const ERROR: &[u8] = b"torrent_unsupported\0";

fn fail<T>(out: *mut T, value: T) -> i32 {
    if !out.is_null() {
        unsafe { *out = value };
    }
    1
}

pub unsafe fn ht_error() -> *mut c_char {
    ERROR.as_ptr() as *mut c_char
}

pub unsafe fn ht_string_free(_: *mut c_char) {}

pub unsafe fn ht_session_new(_: u16, out: *mut Raw) -> i32 {
    fail(out, ptr::null_mut())
}

pub unsafe fn ht_session_free(_: Raw) {}

pub unsafe fn ht_settings(_: Raw, _: i32, _: *const c_char, _: *const c_char) -> i32 {
    1
}

pub unsafe fn ht_prepare(_: *const c_char, _: *const c_char, _: i32, _: i32, out: *mut Raw) -> i32 {
    fail(out, ptr::null_mut())
}

pub unsafe fn ht_params_free(_: Raw) {}

pub unsafe fn ht_tracker_count(_: Raw, out: *mut i32) -> i32 {
    fail(out, 0)
}

pub unsafe fn ht_tracker_get(_: Raw, _: i32, url: *mut *mut c_char, tier: *mut i32) -> i32 {
    if !url.is_null() {
        unsafe { *url = ptr::null_mut() };
    }
    fail(tier, 0)
}

pub unsafe fn ht_tracker_append(_: Raw, _: *const c_char, _: i32) -> i32 {
    1
}

pub unsafe fn ht_add(_: Raw, _: Raw, out: *mut Raw) -> i32 {
    fail(out, ptr::null_mut())
}

pub unsafe fn ht_handle_free(_: Raw) {}

pub unsafe fn ht_equal(_: Raw, _: Raw, equal: *mut i32) -> i32 {
    fail(equal, 0)
}

pub unsafe fn ht_remove(_: Raw, _: Raw, _: i32) -> i32 {
    1
}

pub unsafe fn ht_pause(_: Raw) -> i32 {
    1
}

pub unsafe fn ht_resume(_: Raw) -> i32 {
    1
}

pub unsafe fn ht_download_mode(_: Raw, _: i32) -> i32 {
    1
}

pub unsafe fn ht_add_tracker(_: Raw, _: *const c_char) -> i32 {
    1
}

pub unsafe fn ht_get_status(_: Raw, out: *mut super::Status) -> i32 {
    fail(out, super::Status::default())
}

pub unsafe fn ht_info(_: Raw, name: *mut *mut c_char, size: *mut i64, count: *mut i32) -> i32 {
    if !name.is_null() {
        unsafe { *name = ptr::null_mut() };
    }
    if !size.is_null() {
        unsafe { *size = 0 };
    }
    fail(count, 0)
}

pub unsafe fn ht_file(_: Raw, _: i32, path: *mut *mut c_char, size: *mut i64) -> i32 {
    if !path.is_null() {
        unsafe { *path = ptr::null_mut() };
    }
    fail(size, 0)
}

pub unsafe fn ht_priorities(_: Raw, _: *const u8, _: i32) -> i32 {
    1
}

pub unsafe fn ht_priorities_match(_: Raw, _: *const u8, _: i32, matches: *mut i32) -> i32 {
    fail(matches, 0)
}
