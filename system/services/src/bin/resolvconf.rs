//! resolvconf for iwd (NameResolvingService=resolvconf):
//!   resolvconf -a <if>   nameserver/search lines on stdin
//!   resolvconf -d <if>   drop that interface's entries
//!   resolvconf -u        merge again
use std::io::Read;
use std::path::Path;
use taunus_system::resolv::{self, Cmd, DIR};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = resolv::parse(&args) else {
        eprintln!("usage: resolvconf -a|-d <interface> | -u");
        std::process::exit(1)
    };
    let dir = Path::new(DIR);
    let _ = std::fs::create_dir_all(dir);
    match cmd {
        Cmd::Add(i) => {
            let mut text = String::new();
            if let Err(e) = std::io::stdin().read_to_string(&mut text) {
                eprintln!("resolvconf: {e}");
                std::process::exit(1)
            }
            if let Err(e) = std::fs::write(dir.join(i), text) {
                eprintln!("resolvconf: {e}");
                std::process::exit(1)
            }
        }
        Cmd::Delete(i) => match std::fs::remove_file(dir.join(i)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                eprintln!("resolvconf: {e}");
                std::process::exit(1)
            }
            _ => {}
        },
        Cmd::Update => {}
    }
    let entries: Vec<(String, String)> = std::fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .filter_map(|e| {
                    Some((
                        e.file_name().into_string().ok()?,
                        std::fs::read_to_string(e.path()).ok()?,
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    if let Some(text) = resolv::merge(&entries) {
        if let Err(e) =
            taunus_system::write_atomic(Path::new("/etc/resolv.conf"), text.as_bytes(), 0o644)
        {
            eprintln!("resolvconf: /etc/resolv.conf: {e}");
            std::process::exit(1)
        }
    }
}
