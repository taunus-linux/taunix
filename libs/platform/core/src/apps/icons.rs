//! Icon lookup (freedesktop icon theme, PNG/SVG paths).
use super::data_dirs;
use std::path::{Path, PathBuf};

/// Find an icon file (PNG or SVG) for a themed icon name or an absolute path.
/// Looks in `themes` (then hicolor) at the size closest to `size`, then /usr/share/pixmaps.
pub fn icon_path(name: &str, size: u32, themes: &[&str]) -> Option<PathBuf> {
    icon_path_in(name, size, themes, &data_dirs())
}

pub fn icon_path_in(name: &str, size: u32, themes: &[&str], dirs: &[PathBuf]) -> Option<PathBuf> {
    if name.starts_with('/') {
        return Path::new(name).exists().then(|| PathBuf::from(name));
    }
    let mut chain: Vec<&str> = themes.to_vec();
    if !chain.contains(&"hicolor") {
        chain.push("hicolor");
    }
    chain
        .into_iter()
        .find_map(|theme| in_theme(name, size, theme, dirs))
        .or_else(|| in_pixmaps(name, dirs))
}

/// The best size of `name` in one theme, over all data dirs (the first of equals wins).
fn in_theme(name: &str, size: u32, theme: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let mut best: Option<(u32, PathBuf)> = None;
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(d.join("icons").join(theme)) else { continue };
        for e in rd.flatten() {
            let Some(dsize) = dir_size(&e.file_name().to_string_lossy()) else { continue };
            let Ok(cats) = std::fs::read_dir(e.path()) else { continue };
            let score = score(dsize, size);
            let files = cats.flatten().flat_map(|cat| candidates(&cat.path(), name));
            for f in files.filter(|f| f.exists()) {
                if best.as_ref().is_none_or(|(s, _)| score < *s) {
                    best = Some((score, f));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// The size of a theme directory: "48x48", "48x48@2"; "scalable" is 0.
fn dir_size(dir_name: &str) -> Option<u32> {
    if dir_name == "scalable" {
        return Some(0);
    }
    dir_name.split(['x', '@']).next().and_then(|s| s.parse().ok())
}

/// Lower is better: scalable fits every size; otherwise prefer the smallest size >= wanted.
fn score(dir_size: u32, wanted: u32) -> u32 {
    if dir_size == 0 {
        1
    } else if dir_size >= wanted {
        dir_size - wanted + 2
    } else {
        10_000 + wanted - dir_size
    }
}

fn candidates(dir: &Path, name: &str) -> [PathBuf; 2] {
    ["svg", "png"].map(|ext| dir.join(format!("{name}.{ext}")))
}

fn in_pixmaps(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    dirs.iter()
        .map(|d| d.join("pixmaps"))
        .chain([PathBuf::from("/usr/share/pixmaps")])
        .flat_map(|d| candidates(&d, name))
        .find(|f| f.exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons() {
        let d = tempfile::tempdir().unwrap();
        for p in [
            "icons/hicolor/48x48/apps/a.png",
            "icons/hicolor/128x128/apps/a.png",
            "icons/hicolor/scalable/apps/b.svg",
            "icons/Papirus/64x64/apps/a.svg",
            "pixmaps/c.png",
        ] {
            let f = d.path().join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, "").unwrap();
        }
        let dirs = [d.path().to_path_buf()];
        let rel = |p: Option<PathBuf>| {
            p.map(|p| p.strip_prefix(d.path()).unwrap().to_string_lossy().into_owned())
        };
        assert_eq!(
            rel(icon_path_in("a", 96, &[], &dirs)).as_deref(),
            Some("icons/hicolor/128x128/apps/a.png")
        );
        assert_eq!(
            rel(icon_path_in("a", 96, &["Papirus"], &dirs)).as_deref(),
            Some("icons/Papirus/64x64/apps/a.svg")
        );
        assert_eq!(
            rel(icon_path_in("b", 96, &[], &dirs)).as_deref(),
            Some("icons/hicolor/scalable/apps/b.svg")
        );
        assert_eq!(rel(icon_path_in("c", 96, &[], &dirs)).as_deref(), Some("pixmaps/c.png"));
        assert_eq!(icon_path_in("zzz", 96, &[], &dirs), None);
    }
}
