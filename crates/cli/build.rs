//! Puts the Visual C++ runtime inside the released program, so that it opens on a new Windows, which
//! doesn't have it. The universal C runtime stays outside: every Windows 10 and 11 brings it.
//! `tauri-build` does the same for the app.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let var = |name| std::env::var(name).unwrap_or_default();
    if var("PROFILE") != "release" || var("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    for lib in ["msvcrt", "vcruntime", "libucrt"] {
        println!("cargo:rustc-link-arg-bins=/NODEFAULTLIB:{lib}.lib");
    }
    for lib in ["libcmt", "libvcruntime", "ucrt"] {
        println!("cargo:rustc-link-arg-bins=/DEFAULTLIB:{lib}.lib");
    }
}
