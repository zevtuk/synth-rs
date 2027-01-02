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
    file: usize,
    start: usize,
    end: usize,
    width: u32,
    sign: u32,
    field_offset: u32,
    unpacked: u32,
    ranges: *const i32,
    len: usize,
    children: *const usize,
    count: usize,
}
#[derive(Default)]
pub struct Options<'a> {
    pub includes: Vec<&'a str>,
    pub defines: Vec<&'a str>,
    /// Top-level integer value parameter overrides.
    pub parameters: Vec<(&'a str, i32)>,
    pub single_unit: bool,
    pub sv2023: bool,
    pub settled: bool,
}
pub struct Compilation {
    pub files: Vec<(String, Vec<u8>)>,
    pub root: Node,
}

#[repr(C)]
struct Project {
    paths: *const *const c_char,
    texts: *const *const c_char,
    count: usize,
    includes: *const *const c_char,
    include_count: usize,
    defines: *const *const c_char,
    define_count: usize,
    parameters: *const *const c_char,
    parameter_count: usize,
    top: *const c_char,
    single_unit: bool,
    sv2023: bool,
    settled: bool,
    inactive_only: bool,
}
unsafe extern "C" {
    fn compile_sv(project: *const Project) -> *mut c_void;
    fn get_file_sv(
        p: *const c_void,
        id: usize,
        name: *mut *const c_char,
        data: *mut *const u8,
        len: *mut usize,
    ) -> bool;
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
#[derive(Clone, Debug)]
pub struct Node {
    pub tag: String,
    pub text: String,
    pub file: usize,
    pub start: u64,
    pub end: u64,
    pub width: u32,
    pub field_offset: u32,
    pub signed: bool,
    /// Number of outer unpacked dimensions at the front of ranges.
    pub unpacked: usize,
    pub ranges: Vec<(i32, i32)>,
    pub children: Vec<Node>,
}
impl Snapshot {
    fn new(
        sources: &[(&str, &str)],
        top: &str,
        options: &Options<'_>,
        inactive_only: bool,
    ) -> Result<Self, &'static str> {
        if sources.is_empty() {
            return Err("empty project");
        }
        let mut seen = std::collections::HashSet::new();
        for &(path, _) in sources {
            if path.is_empty() || !seen.insert(path) {
                return Err("empty or duplicate source path");
            }
        }
        let mut storage = Vec::new();
        let mut store = |s: &str| {
            let value = CString::new(s).map_err(|_| "NUL in project input")?;
            let ptr = value.as_ptr();
            storage.push(value);
            Ok::<_, &'static str>(ptr)
        };
        let paths = sources
            .iter()
            .map(|s| store(s.0))
            .collect::<Result<Vec<_>, _>>()?;
        let texts = sources
            .iter()
            .map(|s| store(s.1))
            .collect::<Result<Vec<_>, _>>()?;
        let includes = options
            .includes
            .iter()
            .map(|s| store(s))
            .collect::<Result<Vec<_>, _>>()?;
        let defines = options
            .defines
            .iter()
            .map(|s| store(s))
            .collect::<Result<Vec<_>, _>>()?;
        let mut names = std::collections::HashSet::new();
        let mut parameters = Vec::new();
        for &(name, value) in &options.parameters {
            if !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                || !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$'))
                || !names.insert(name)
            {
                return Err("invalid or duplicate top parameter");
            }
            parameters.push(store(&format!("{name}={value}"))?);
        }
        let project = Project {
            paths: paths.as_ptr(),
            texts: texts.as_ptr(),
            count: sources.len(),
            includes: includes.as_ptr(),
            include_count: includes.len(),
            defines: defines.as_ptr(),
            define_count: defines.len(),
            parameters: parameters.as_ptr(),
            parameter_count: parameters.len(),
            top: store(top)?,
            single_unit: options.single_unit,
            sv2023: options.sv2023,
            settled: options.settled,
            inactive_only,
        };
        // SAFETY: storage owns each CString allocation for the duration of the
        // call. Arrays have the indicated lengths and no pointers are retained.
        NonNull::new(unsafe { compile_sv(&project) })
            .map(Self)
            .ok_or("slang adapter failure")
    }
    fn files(&self) -> Vec<(String, Vec<u8>)> {
        let mut files = Vec::new();
        loop {
            let mut name = std::ptr::null();
            let mut data = std::ptr::null();
            let mut len = 0;
            // SAFETY: on success both buffers belong to this immutable snapshot.
            // Copy the NUL-terminated name and the length-delimited file now.
            unsafe {
                if !get_file_sv(self.0.as_ptr(), files.len(), &mut name, &mut data, &mut len) {
                    return files;
                }
                files.push((
                    CStr::from_ptr(name).to_string_lossy().into_owned(),
                    std::slice::from_raw_parts(data, len).to_vec(),
                ));
            }
        }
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
            file: v.file,
            start: v.start as u64,
            end: v.end as u64,
            width: v.width,
            field_offset: v.field_offset,
            signed: v.sign & 1 != 0,
            unpacked: v.unpacked as usize,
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
    Snapshot::new(&[("source", src)], top, &Options::default(), false)?.copy(0, 0)
}
#[derive(Default)]
pub struct SourceRanges {
    pub skipped: Vec<std::ops::Range<usize>>,
    /// Complete diagnostic syntax and whether a statement placeholder is required.
    pub diagnostics: Vec<(std::ops::Range<usize>, bool)>,
}

pub fn source_ranges(
    sources: &[(&str, &str)],
    options: &Options<'_>,
) -> Result<Vec<SourceRanges>, &'static str> {
    let root = Snapshot::new(sources, "", options, true)?.copy(0, 0)?;
    if root.tag != "inactive" {
        return Err("cannot identify inactive source ranges");
    }
    let mut ranges: Vec<_> = sources.iter().map(|_| SourceRanges::default()).collect();
    for n in root.children {
        let file = ranges.get_mut(n.file).ok_or("invalid source")?;
        let span = n.start as usize..n.end as usize;
        if sources[n.file].1.get(span.clone()).is_none() {
            return Err("invalid source range");
        }
        match n.tag.as_str() {
            "skipped" if file.skipped.last().is_none_or(|r| r.end <= span.start) => {
                file.skipped.push(span)
            }
            "statement" | "member" if !span.is_empty() => {
                file.diagnostics.push((span, n.tag == "statement"))
            }
            _ => return Err("invalid source range"),
        }
    }
    for file in &mut ranges {
        file.diagnostics.sort_unstable_by_key(|(r, _)| r.start);
    }
    Ok(ranges)
}

/// Byte ranges skipped by conditional compilation in each direct source buffer.
pub fn inactive_ranges(
    sources: &[(&str, &str)],
    options: &Options<'_>,
) -> Result<Vec<Vec<std::ops::Range<usize>>>, &'static str> {
    Ok(source_ranges(sources, options)?
        .into_iter()
        .map(|r| r.skipped)
        .collect())
}
pub fn compile_project(
    sources: &[(&str, &str)],
    top: &str,
    options: &Options<'_>,
) -> Result<Compilation, &'static str> {
    let snapshot = Snapshot::new(sources, top, options, false)?;
    Ok(Compilation {
        files: snapshot.files(),
        root: snapshot.copy(0, 0)?,
    })
}
#[test]
fn handles_and_ownership() {
    let snapshot = Snapshot::new(
        &[("m.sv", "module m(input a,output y);assign y=a;endmodule")],
        "m",
        &Options::default(),
        false,
    )
    .unwrap();
    assert!(snapshot.copy(usize::MAX, 0).is_err());
    let n = snapshot.copy(0, 0).unwrap();
    drop(snapshot);
    assert_eq!(n.tag, "instance", "{n:?}");
    assert_eq!(n.text, "m");
    assert!(compile("a\0b", "m").is_err());
}
