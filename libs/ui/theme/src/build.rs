//! For an app's build.rs (feature `build`): compile a `.slint` file that imports `@taunus/...`,
//! with the texts of the app's `lang/` folder and of the libraries' (see taunus-i18n).
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The compiler configuration of an app: `@taunus` mapped, debug info, translations bundled in.
pub fn config() -> slint_build::CompilerConfiguration {
    config_with(&[])
}

/// Like [`config`], with more `@name` libraries (e.g. `("browser", taunus-browser's ui dir)` for
/// its WebView).
pub fn config_with(libs: &[(&str, &str)]) -> slint_build::CompilerConfiguration {
    let mut paths =
        HashMap::from([("taunus".to_string(), std::path::PathBuf::from(crate::SLINT_DIR))]);
    for (name, dir) in libs {
        paths.insert(name.to_string(), dir.into());
    }
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths(paths)
        // element names and ids for taunus-devtools (layout bounds, `tdt layout`)
        .with_debug_info(true);
    match translations(libs) {
        // keys stand alone, without the component's name as context
        Some(dir) => config
            .with_bundled_translations(dir)
            .with_default_translation_context(slint_build::DefaultTranslationContext::None),
        None => config,
    }
}

/// The .po files Slint compiles in, made from the `lang/` of this crate, of the design system and
/// of the other libraries (next to their ui dir). None for a crate without `lang/`.
fn translations(libs: &[(&str, &str)]) -> Option<PathBuf> {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR")?);
    let own = manifest.join("lang");
    if !own.is_dir() {
        return None;
    }
    let beside = |ui: &Path| manifest.join(ui).join("../lang");
    let mut dirs: Vec<PathBuf> = Vec::new();
    for dir in std::iter::once(beside(Path::new(crate::SLINT_DIR)))
        .chain(libs.iter().map(|(_, ui)| beside(Path::new(ui))))
        .chain([own])
    {
        if let Ok(dir) = dir.canonicalize() {
            println!("cargo:rerun-if-changed={}", dir.display());
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR")?).join("lang-po");
    let domain = std::env::var("CARGO_PKG_NAME").ok()?;
    taunus_i18n::generate::po(&dirs, &domain, &out).unwrap_or_else(|e| panic!("{e}"));
    backdate(&out).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
    Some(out)
}

/// Date a file or folder a build script generated like the crate's Cargo.toml. Slint has cargo
/// watch these, and anything written during the build script looks changed on the next run: the
/// program would rebuild every time.
pub fn backdate(path: &Path) -> std::io::Result<()> {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let date = std::fs::metadata(manifest.join("Cargo.toml"))?.modified()?;
    set_dates(path, date)
}

fn set_dates(path: &Path, date: std::time::SystemTime) -> std::io::Result<()> {
    if path.is_dir() {
        for entry in std::fs::read_dir(path)? {
            set_dates(&entry?.path(), date)?;
        }
    }
    std::fs::File::open(path)?.set_modified(date)
}

/// What an app's build.rs calls; fails with Slint's compile errors, panics on a bad `lang/` file.
pub fn compile(ui: &str) -> Result<(), slint_build::CompileError> {
    compile_with(ui, &[])
}

/// [`compile`] with more `@name` libraries, see [`config_with`].
pub fn compile_with(ui: &str, libs: &[(&str, &str)]) -> Result<(), slint_build::CompileError> {
    // for the Rust side's `t!`
    taunus_i18n::generate::rust();
    slint_build::compile_with_config(ui, config_with(libs))
}
