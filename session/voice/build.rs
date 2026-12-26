// On the device target, link libvosk and libespeak-ng from the sysroot (see
// ../../.cargo/config.toml); host builds (tests of the wake word and the endpointing) go without
// speech recognition and phonemes.
fn main() {
    taunus_i18n::generate::rust();
    println!("cargo::rustc-check-cfg=cfg(stt)");
    println!("cargo::rustc-check-cfg=cfg(tts)");
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.starts_with("aarch64") {
        return;
    }
    let sysroot = concat!(env!("CARGO_MANIFEST_DIR"), "/../../work/sysroot-aarch64");
    println!("cargo:rustc-link-search=native={sysroot}/usr/lib");
    println!("cargo:rustc-link-lib=dylib=vosk");
    println!("cargo:rustc-link-arg=-Wl,-rpath-link,{sysroot}/usr/lib");
    println!("cargo:rustc-cfg=stt");
    println!("cargo:rustc-cfg=tts");
}
