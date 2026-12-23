// Compiles the .slint UI. Fonts are imported inside main.slint itself (the
// official Slint pattern: `import "fonts/<file>.ttf";` embeds the family).
//
// Also puts libmpv on the Android link path. It has to happen here, not in
// .cargo/config.toml: cargo-apk2 sets its own RUSTFLAGS, and an env RUSTFLAGS
// makes cargo ignore config-file rustflags (verified: the -L never reached the
// linker). Build-script link directives are additive and cannot be overridden.
fn main() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "android" {
        let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
        let abi = match arch.as_str() {
            "aarch64" => "arm64-v8a",
            "x86_64" => "x86_64",
            other => panic!("no libmpv for Android arch {other}"),
        };
        let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets the manifest dir");
        println!("cargo:rustc-link-search=native={manifest}/libs/{abi}");
    }
    slint_build::compile("ui/main.slint").unwrap();
}
