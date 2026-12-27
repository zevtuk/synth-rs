use std::{env, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=adapter.cpp");
    println!("cargo:rerun-if-env-changed=SLANG_PREFIX");
    println!("cargo:rerun-if-env-changed=CXX");
    if env::var_os("CARGO_FEATURE_SLANG").is_none() {
        return;
    }
    let root = PathBuf::from(
        env::var_os("SLANG_PREFIX").expect("set SLANG_PREFIX as in crates/slang-sys/README.md"),
    );
    assert!(
        std::fs::read_to_string(root.join("share/pkgconfig/sv-lang.pc"))
            .unwrap()
            .lines()
            .any(|l| l == "Version: 9.1.0"),
        "requires slang 9.1.0"
    );
    for file in [
        "include/slang",
        "lib/libsvlang.a",
        "lib/libfmt.a",
        "lib/libmimalloc.a",
    ] {
        println!("cargo:rerun-if-changed={}", root.join(file).display());
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let obj = out.join("adapter.o");
    assert!(
        Command::new(env::var_os("CXX").unwrap_or_else(|| "c++".into()))
            .args([
                "-std=c++20",
                "-fPIC",
                "-DSLANG_STATIC_DEFINE",
                "-DSLANG_USE_THREADS",
                "-DSLANG_USE_MIMALLOC",
                "-DSLANG_BOOST_SINGLE_HEADER",
                "-DNDEBUG",
                "-I"
            ])
            .arg(root.join("include"))
            .args(["-c", "adapter.cpp", "-o"])
            .arg(&obj)
            .status()
            .unwrap()
            .success()
    );
    assert!(Command::new("ar")
        .arg("crs")
        .arg(out.join("libadapter.a"))
        .arg(obj)
        .status()
        .unwrap()
        .success());
    println!("cargo:rustc-link-search=native={}", out.display());
    println!(
        "cargo:rustc-link-search=native={}",
        root.join("lib").display()
    );
    for lib in ["adapter", "svlang", "fmt", "mimalloc"] {
        println!("cargo:rustc-link-lib=static={lib}");
    }
    println!("cargo:rustc-link-lib=stdc++");
}
