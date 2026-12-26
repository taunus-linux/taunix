//! An app's `.slint` file compiled at run time with the same settings `taunus_theme::build` gives
//! the Rust apps: the design system as `@taunus`, element ids (focus engine, devtools), the texts
//! of the app's `lang/` and the theme's bundled in, keys without context. The entry exports
//! `Theme`, `Focus`, `FocusDir` and `FormFactor` for the app, as `taunus_app_build` does.
use slint_interpreter::{Compiler, ComponentDefinition, DefaultTranslationContext};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The design system's folder (`slint/` and `lang/`): TAUNUS_THEME_DIR, the device's copy, or this
/// checkout's.
pub fn theme_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("TAUNUS_THEME_DIR") {
        return d.into();
    }
    let device = Path::new("/usr/share/taunus/theme");
    if device.join("slint/index.slint").is_file() {
        return device.into();
    }
    Path::new(taunus_theme::SLINT_DIR).parent().unwrap_or(Path::new(".")).into()
}

pub(crate) fn spin<F: std::future::Future>(f: F) -> F::Output {
    // nothing in the compiler waits on anything but files, which it reads synchronously
    let mut f = std::pin::pin!(f);
    let w = std::task::Waker::noop();
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut std::task::Context::from_waker(w)) {
            return v;
        }
    }
}

/// The .po files of the theme's and the app's `lang/` (if any), into a cache folder; None when
/// there are none.
fn translations(lang: Option<&Path>, domain: &str) -> Result<Option<PathBuf>, String> {
    let dirs: Vec<PathBuf> = [Some(theme_dir().join("lang")), lang.map(Path::to_path_buf)]
        .into_iter()
        .flatten()
        .filter(|d| d.is_dir())
        .collect();
    if dirs.is_empty() {
        return Ok(None);
    }
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")));
    let out = cache.unwrap_or_else(std::env::temp_dir).join("taunus-ui").join(domain).join("po");
    taunus_i18n::generate::po(&dirs, domain, &out)?;
    Ok(Some(out))
}

/// The window component of `ui` (`component` names it; else the file's last exported one).
pub fn compile(
    ui: &Path,
    component: Option<&str>,
    lang: Option<&Path>,
    domain: &str,
) -> Result<ComponentDefinition, String> {
    let ui = ui.canonicalize().map_err(|e| format!("{}: {e}", ui.display()))?;
    let mut c = Compiler::default();
    c.set_library_paths(HashMap::from([("taunus".to_string(), theme_dir().join("slint"))]));
    c.compiler_configuration(i_slint_core::InternalToken).debug_info = true;
    if let Some(po) = translations(lang, domain)? {
        c.set_translation_domain(domain.into());
        c.set_default_translation_context(DefaultTranslationContext::None);
        c.set_bundled_translations_path(po);
    }
    let src = format!(
        "export * from {:?};\n\
         import {{ Theme, Focus, FocusDir, FormFactor }} from \"@taunus/index.slint\";\n\
         export {{ Theme, Focus, FocusDir, FormFactor }}\n",
        ui.to_string_lossy()
    );
    let entry = ui.with_file_name(".taunus-entry.slint");
    let r = spin(c.build_from_source(src, entry));
    let errors: Vec<String> = r
        .diagnostics()
        .filter(|d| d.level() == slint_interpreter::DiagnosticLevel::Error)
        .map(|d| d.to_string())
        .collect();
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    match component {
        Some(n) => {
            r.component(n).ok_or_else(|| format!("{} has no exported component {n}", ui.display()))
        }
        None => r
            .component_names()
            .last()
            .and_then(|n| r.component(n))
            .ok_or_else(|| format!("{} exports no component", ui.display())),
    }
}
