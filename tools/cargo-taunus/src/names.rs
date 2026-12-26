//! The names one app name gives (package, component, text keys, app ID), and the checks of the
//! text a user gives: it goes into TOML, JSON, shell and source files as it is.

/// `my-app` / `my_app` → `MyApp`.
pub fn pascal(name: &str) -> String {
    name.split(['-', '_'])
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        })
        .collect()
}

/// Cargo-style package name: letters, digits, `-` and `_`, starting with a letter.
pub fn check_package(name: &str) -> Result<(), String> {
    let ok = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "\"{name}\" is not a package name: use letters, digits, - and _, starting with a letter"
        ))
    }
}

/// Prefix of the app's text keys: `my-app` → `my-app` (the lowercase package name, dashes kept).
pub fn key(name: &str) -> String {
    name.to_ascii_lowercase().replace('_', "-")
}

/// Reverse-DNS app ID, the form of a D-Bus name: `com.example.MyApp` (two parts or more; each
/// starts with a letter or `_`, then letters, digits, `_` and `-`).
pub fn check_app_id(id: &str) -> Result<(), String> {
    let part_ok = |p: &str| {
        p.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    let parts: Vec<&str> = id.split('.').collect();
    if id.len() <= 255 && parts.len() >= 2 && parts.iter().all(|p| part_ok(p)) {
        Ok(())
    } else {
        Err(format!("\"{id}\" is not an app ID: use a reverse domain name like com.example.MyApp"))
    }
}

/// No quotes, backslashes or control characters: they would end the string the text goes into.
fn is_literal(s: &str) -> bool {
    !s.chars().any(|c| c == '"' || c == '\\' || c.is_control())
}

/// Display name: not empty, safe inside a quoted string.
pub fn check_title(title: &str) -> Result<(), String> {
    if title.is_empty() {
        Err("it needs a name".into())
    } else if !is_literal(title) {
        Err("a name without \", \\ or control characters".into())
    } else {
        Ok(())
    }
}

/// File name of a service's socket.
pub fn check_socket(socket: &str) -> Result<(), String> {
    if socket.is_empty() || socket.contains('/') || !is_literal(socket) {
        Err("a file name, without /, \", \\ or control characters".into())
    } else {
        Ok(())
    }
}

/// SDK folder or git URL: also goes into `run.sh`, so nothing the shell expands in quotes.
pub fn check_source(source: &str) -> Result<(), String> {
    if is_literal(source) && !source.contains(['$', '`']) {
        Ok(())
    } else {
        Err(format!(
            "{source:?}: an SDK path or URL cannot hold \", \\, $, ` or control characters"
        ))
    }
}

/// The name a language model calls a function by: `my-app` → `my_app`.
pub fn function_name(name: &str) -> String {
    name.to_ascii_lowercase().replace('-', "_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(pascal("my-app_two"), "MyAppTwo");
        assert_eq!(key("My_App"), "my-app");
        assert!(check_package("hello").is_ok());
        assert!(check_package("1app").is_err());
        assert!(check_package("a b").is_err());
        assert!(check_app_id("com.example.MyApp").is_ok());
        assert!(check_app_id("org.taunus.my_app-2").is_ok());
        assert!(check_app_id("MyApp").is_err());
        assert!(check_app_id("com..x").is_err());
        assert!(check_app_id("com.1x").is_err());
        assert_eq!(function_name("My-App"), "my_app");
    }
}
