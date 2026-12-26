//! `[package.metadata.taunus]` of an app's Cargo.toml.
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Manifest {
    /// Reverse DNS, e.g. `com.example.Hello` (`org.taunus.*` is for the system's own apps).
    pub app_id: String,
    /// Shown under the icon; defaults to the package name.
    pub name: Option<String>,
    /// The launcher icon's file, e.g. `data/icon.svg`.
    pub icon: Option<String>,
    /// The window's file, relative to the package.
    #[serde(default = "default_ui")]
    pub ui: String,
    /// The framework version the app was built for.
    #[serde(default = "default_api")]
    pub api_level: u32,
    /// Reserved: enforced once apps are isolated.
    #[serde(default)]
    pub permissions: Vec<String>,
}

fn default_ui() -> String {
    "ui/app.slint".into()
}

fn default_api() -> u32 {
    1
}

#[derive(Deserialize)]
struct Cargo {
    package: Package,
}

#[derive(Deserialize)]
struct Package {
    metadata: Option<Metadata>,
}

#[derive(Deserialize)]
struct Metadata {
    taunus: Option<Manifest>,
}

impl Manifest {
    pub fn read(cargo_toml: &Path) -> Result<Manifest, String> {
        let text = std::fs::read_to_string(cargo_toml)
            .map_err(|e| format!("{}: {e}", cargo_toml.display()))?;
        Self::parse(&text).map_err(|e| format!("{}: {e}", cargo_toml.display()))
    }

    pub fn parse(text: &str) -> Result<Manifest, String> {
        let cargo: Cargo = toml::from_str(text).map_err(|e| e.to_string())?;
        let m = cargo
            .package
            .metadata
            .and_then(|m| m.taunus)
            .ok_or("no [package.metadata.taunus] (an app needs at least `app-id`)")?;
        m.check()?;
        Ok(m)
    }

    fn check(&self) -> Result<(), String> {
        let parts: Vec<&str> = self.app_id.split('.').collect();
        let ok = parts.len() >= 3
            && parts.iter().all(|p| {
                !p.is_empty()
                    && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            });
        if !ok {
            return Err(format!(
                "app-id \"{}\": use reverse DNS with at least three parts, like com.example.Hello",
                self.app_id
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: &str =
        "[package]\nname = \"hello\"\n[package.metadata.taunus]\napp-id = \"com.example.Hello\"\n";

    #[test]
    fn reads_the_defaults() {
        let m = Manifest::parse(OK).unwrap();
        assert_eq!(
            (m.app_id.as_str(), m.ui.as_str(), m.api_level),
            ("com.example.Hello", "ui/app.slint", 1)
        );
    }

    #[test]
    fn rejects_a_missing_or_short_id_and_unknown_keys() {
        assert!(Manifest::parse("[package]\nname = \"x\"\n").is_err());
        assert!(Manifest::parse(&OK.replace("com.example.Hello", "Hello")).is_err());
        assert!(Manifest::parse(&format!("{OK}colour = 1\n")).is_err());
    }
}
