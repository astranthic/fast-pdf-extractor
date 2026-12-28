//! What `_ocr.py` needs: which pages are pictures of text, and the pictures.

use fast_pdf_extractor::scan::Scan;
use std::panic::{catch_unwind, AssertUnwindSafe};

/// Bytes for the caller, given back with `fast_pdf_extractor_release`.
fn hand(v: Vec<u8>, len: *mut usize) -> *mut u8 {
    let v = v.into_boxed_slice();
    if v.is_empty() {
        return std::ptr::null_mut();
    }
    // SAFETY: the caller gave a place for one number.
    unsafe { *len = v.len() };
    Box::into_raw(v).cast()
}

/// Null if the file cannot be read.
/// SAFETY: `data` must point to `len` bytes that stay as they are until
/// `fast_pdf_extractor_scan_close`.
#[no_mangle]
pub unsafe extern "C" fn fast_pdf_extractor_scan_open(data: *const u8, len: usize) -> *mut Scan<'static> {
    let data: &'static [u8] = if len == 0 || data.is_null() { &[] } else { std::slice::from_raw_parts(data, len) };
    match catch_unwind(|| Scan::open(data)) {
        Ok(Ok(s)) => Box::into_raw(Box::new(s)),
        _ => std::ptr::null_mut(),
    }
}

/// The pages to read, see `Scan::plan`. Null if there are none.
/// SAFETY, here and below: `s` came from `fast_pdf_extractor_scan_open` and is
/// still open; `len` points to one number.
#[no_mangle]
pub unsafe extern "C" fn fast_pdf_extractor_scan_plan(s: *const Scan<'static>, threads: usize, len: *mut usize) -> *mut u8 {
    let s = &*s;
    catch_unwind(AssertUnwindSafe(|| hand(s.plan(threads).into_bytes(), len))).unwrap_or(std::ptr::null_mut())
}

/// A picture, see `Raster::pack`. Null if it cannot be had. May be called from
/// several threads at once.
#[no_mangle]
pub unsafe extern "C" fn fast_pdf_extractor_scan_picture(s: *const Scan<'static>, object: u32, len: *mut usize) -> *mut u8 {
    let s = &*s;
    catch_unwind(AssertUnwindSafe(|| {
        let Some(r) = s.picture(object) else { return std::ptr::null_mut() };
        let mut out = Vec::new();
        r.pack(&mut out);
        hand(out, len)
    }))
    .unwrap_or(std::ptr::null_mut())
}

/// SAFETY: `s` came from `fast_pdf_extractor_scan_open` and was not closed yet.
#[no_mangle]
pub unsafe extern "C" fn fast_pdf_extractor_scan_close(s: *mut Scan<'static>) {
    if !s.is_null() {
        drop(Box::from_raw(s));
    }
}
