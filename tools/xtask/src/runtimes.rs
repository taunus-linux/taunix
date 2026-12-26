//! What apps in other languages run on: libtaunus_ui (Slint windows set up as taunus-app does), the
//! design system's sources it compiles against (/usr/share/taunus/theme) and the Ruby SDK on Ruby's
//! default load path.
use crate::config::Config;
use crate::programs::install;
use crate::run::Result;
use std::path::Path;

/// Every file below `from` into `to`, keeping the tree; true when one changed.
fn tree(from: &Path, to: &Path) -> Result<bool> {
    let mut changed = false;
    let entries = std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?;
    for e in entries {
        let p = e.map_err(|e| format!("{}: {e}", from.display()))?.path();
        let name = p.file_name().unwrap_or_default();
        if p.is_dir() {
            changed |= tree(&p, &to.join(name))?;
        } else {
            changed |= install(&p, &to.join(name), 0o644)?;
        }
    }
    Ok(changed)
}

/// After the workspace build: `built` holds libtaunus_ui.so.
pub fn stage(c: &Config, built: &Path) -> Result<Vec<&'static str>> {
    let mut new = Vec::new();
    if install(&built.join("libtaunus_ui.so"), &c.stage("usr/lib/libtaunus_ui.so"), 0o755)? {
        new.push("libtaunus_ui.so");
    }
    let theme = c.root.join("libs/ui/theme");
    if tree(&theme.join("slint"), &c.stage("usr/share/taunus/theme/slint"))?
        | tree(&theme.join("lang"), &c.stage("usr/share/taunus/theme/lang"))?
    {
        new.push("theme sources");
    }
    // site_ruby without a version: on the load path of every Ruby
    if tree(&c.root.join("sdk/ruby/lib"), &c.stage("usr/lib/ruby/site_ruby"))? {
        new.push("Ruby SDK");
    }
    Ok(new)
}
