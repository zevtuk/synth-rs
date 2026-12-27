//! The sole unsafe boundary. All returned records are owned Rust copies.
#![cfg(feature = "slang")]
use std::{
    ffi::{c_char, c_void, CStr, CString},
    ptr::NonNull,
};
#[repr(C)]
struct View {
    tag: *const c_char,
    text: *const c_char,
    start: usize,
    end: usize,
    width: u32,
    sign: u32,
    ranges: *const i32,
    len: usize,
    children: *const usize,
    count: usize,
}
unsafe extern "C" {
    fn compile_sv(src: *const c_char, top: *const c_char) -> *mut c_void;
    fn get_sv(p: *const c_void, id: usize, out: *mut View) -> bool;
    fn free_sv(p: *mut c_void);
}
struct Snapshot(NonNull<c_void>);
impl Drop for Snapshot {
    fn drop(&mut self) {
        // SAFETY: unique owner of the non-null allocation returned by compile_sv.
        unsafe { free_sv(self.0.as_ptr()) }
    }
}
#[derive(Debug)]
pub struct Node {
    pub tag: String,
    pub text: String,
    pub start: u64,
    pub end: u64,
    pub width: u32,
    pub signed: bool,
    pub array: bool,
    pub ranges: Vec<(i32, i32)>,
    pub children: Vec<Node>,
}
impl Snapshot {
    fn new(src: &str, top: &str) -> Result<Self, &'static str> {
        let src = CString::new(src).map_err(|_| "NUL in source")?;
        let top = CString::new(top).map_err(|_| "NUL in top")?;
        // SAFETY: both strings are live throughout the call, no pointers retained.
        NonNull::new(unsafe { compile_sv(src.as_ptr(), top.as_ptr()) })
            .map(Self)
            .ok_or("slang adapter failure")
    }
    fn copy(&self, id: usize, depth: usize) -> Result<Node, &'static str> {
        if depth > 256 {
            return Err("slang record depth exceeded");
        }
        let mut v = std::mem::MaybeUninit::uninit();
        // SAFETY: the adapter checks the index and writes a complete View on success.
        // The immutable snapshot owns NUL-terminated strings and contiguous arrays
        // until this borrow ends. Empty vectors may have null data pointers.
        let (v, tag, text, ranges, ids) = unsafe {
            if !get_sv(self.0.as_ptr(), id, v.as_mut_ptr()) {
                return Err("invalid slang handle");
            }
            let v = v.assume_init();
            let tag = CStr::from_ptr(v.tag).to_string_lossy().into_owned();
            let text = CStr::from_ptr(v.text).to_string_lossy().into_owned();
            let ranges = if v.len == 0 {
                &[][..]
            } else {
                std::slice::from_raw_parts(v.ranges, v.len)
            };
            let ids = if v.count == 0 {
                &[][..]
            } else {
                std::slice::from_raw_parts(v.children, v.count)
            };
            (v, tag, text, ranges, ids)
        };
        let children = ids
            .iter()
            .map(|&child| self.copy(child, depth + 1))
            .collect::<Result<_, _>>()?;
        Ok(Node {
            tag,
            text,
            start: v.start as u64,
            end: v.end as u64,
            width: v.width,
            signed: v.sign & 1 != 0,
            array: v.sign & 2 != 0,
            ranges: ranges
                .as_chunks::<2>()
                .0
                .iter()
                .map(|r| (r[0], r[1]))
                .collect(),
            children,
        })
    }
}
pub fn compile(src: &str, top: &str) -> Result<Node, &'static str> {
    Snapshot::new(src, top)?.copy(0, 0)
}
#[test]
fn handles_and_ownership() {
    let snapshot = Snapshot::new("module m(input a,output y);assign y=a;endmodule", "m").unwrap();
    assert!(snapshot.copy(usize::MAX, 0).is_err());
    let n = snapshot.copy(0, 0).unwrap();
    drop(snapshot);
    assert_eq!(n.tag, "instance", "{n:?}");
    assert_eq!(n.text, "m");
    assert!(compile("a\0b", "m").is_err());
}
