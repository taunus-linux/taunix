//! For an app's `build.rs`: `taunus_app_build::compile()`.
//!
//! Reads `[package.metadata.taunus]` of the app's Cargo.toml, compiles its UI file with the design
//! system (`@taunus/index.slint`) and the texts of `lang/`, and hands the app ID to the code
//! (`TAUNUS_APP_ID`). The UI file need not export `Theme`, `Focus`, `FocusDir` and `FormFactor`:
//! the entry file made here does.
mod manifest;

pub use manifest::Manifest;
use std::path::PathBuf;

/// Compile the app's UI (see the crate docs). On a broken manifest or UI, ends the build script
/// with a readable message and a failure status.
pub fn compile() {
    if let Err(e) = try_compile() {
        eprintln!("taunus-app-build: {e}");
        std::process::exit(1);
    }
}

fn try_compile() -> Result<(), String> {
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").ok_or("not run by cargo")?);
    let out = PathBuf::from(std::env::var_os("OUT_DIR").ok_or("not run by cargo")?);
    let manifest = Manifest::read(&dir.join("Cargo.toml"))?;
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rustc-env=TAUNUS_APP_ID={}", manifest.app_id);

    let ui = dir.join(&manifest.ui);
    if !ui.is_file() {
        return Err(format!(
            "{}: no such file (set `ui` in [package.metadata.taunus])",
            ui.display()
        ));
    }
    let entry = out.join("taunus-entry.slint");
    let text = format!(
        "export * from \"{}\";\n\
         import {{ Theme, Focus, FocusDir, FormFactor }} from \"@taunus/index.slint\";\n\
         export {{ Theme, Focus, FocusDir, FormFactor }}\n",
        ui.display()
    );
    std::fs::write(&entry, text)
        .and_then(|()| taunus_theme::build::backdate(&entry))
        .map_err(|e| format!("{}: {e}", entry.display()))?;
    taunus_theme::build::compile(entry.to_str().ok_or("path is not UTF-8")?)
        .map_err(|e| e.to_string())
}
