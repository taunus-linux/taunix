//! apigen: language bindings from a service's `api.toml`.
//!
//!     apigen csharp OUT_DIR API.toml...    OUT_DIR/Taunus.Runtime.cs and OUT_DIR/<Service>.g.cs
//!     apigen ruby OUT_DIR API.toml...      OUT_DIR/taunus.rb and taunus/{runtime,<service>}.rb
//!     apigen check API.toml...             parses and checks only
mod csharp;
mod ruby;
mod schema;

#[cfg(test)]
mod sdk_test;

use schema::Api;
use std::path::{Path, PathBuf};

/// `@file` stands for the api.toml paths listed in it (one per line, `#` starts a comment).
fn expand(args: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for a in args {
        match a.strip_prefix('@') {
            Some(list) => {
                let text = std::fs::read_to_string(list).map_err(|e| format!("{list}: {e}"))?;
                out.extend(
                    text.lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty() && !l.starts_with('#'))
                        .map(String::from),
                );
            }
            None => out.push(a.clone()),
        }
    }
    Ok(out)
}

fn load(path: &str) -> Result<Api, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    Api::parse(&text).map_err(|e| format!("{path}: {e}"))
}

fn write(path: PathBuf, text: &str) -> Result<(), String> {
    // leave an unchanged file alone, so builds that watch it do not restart
    if std::fs::read_to_string(&path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn create_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

fn write_csharp(out: &Path, paths: &[String]) -> Result<(), String> {
    create_dir(out)?;
    write(out.join("Taunus.Runtime.cs"), csharp::RUNTIME)?;
    for path in paths {
        let api = load(path)?;
        write(out.join(format!("{}.g.cs", api.service)), &csharp::generate(&api, path)?)?;
    }
    Ok(())
}

fn write_ruby(out: &Path, paths: &[String]) -> Result<(), String> {
    create_dir(&out.join("taunus"))?;
    write(out.join("taunus/runtime.rb"), ruby::RUNTIME)?;
    let apis: Vec<Api> = paths.iter().map(|p| load(p)).collect::<Result<_, _>>()?;
    for (path, api) in paths.iter().zip(&apis) {
        write(
            out.join(format!("taunus/{}.rb", api.service.to_ascii_lowercase())),
            &ruby::generate(api, path)?,
        )?;
    }
    write(out.join("taunus.rb"), &ruby::index(&apis.iter().collect::<Vec<_>>()))
}

fn run(args: &[String]) -> Result<(), String> {
    let args = &expand(args)?;
    match args.first().map(String::as_str) {
        Some("csharp") if args.len() >= 3 => write_csharp(Path::new(&args[1]), &args[2..]),
        Some("ruby") if args.len() >= 3 => write_ruby(Path::new(&args[1]), &args[2..]),
        Some("check") if args.len() >= 2 => args[1..].iter().try_for_each(|p| load(p).map(|_| ())),
        _ => Err("usage: apigen csharp|ruby OUT_DIR API.toml... | apigen check API.toml...".into()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("apigen: {e}");
        std::process::exit(1);
    }
}
