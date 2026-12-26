//! The SDKs in sdk/ are what the generators make of the api.toml files listed in sdk/apis.txt.
//! Regenerate (from the repository root), see README.md:
//! `cargo run --manifest-path tools/apigen/Cargo.toml -- csharp sdk/csharp/src @sdk/apis.txt`
//! and `... -- ruby sdk/ruby/lib @sdk/apis.txt`.
use crate::schema::Api;
use crate::{csharp, ruby};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn apis() -> Vec<(String, Api)> {
    let list = std::fs::read_to_string(root().join("sdk/apis.txt")).unwrap();
    list.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|path| {
            (
                path.to_string(),
                Api::parse(&std::fs::read_to_string(root().join(path)).unwrap())
                    .unwrap_or_else(|e| panic!("{path}: {e}")),
            )
        })
        .collect()
}

fn same(file: &str, made: &str) {
    let on_disk = std::fs::read_to_string(root().join(file))
        .unwrap_or_else(|_| panic!("{file} is missing: regenerate the SDK"));
    assert!(
        on_disk == made,
        "{file} is out of date: regenerate the SDK (see the top of this file)"
    );
}

#[test]
fn csharp_is_up_to_date() {
    same("sdk/csharp/src/Taunus.Runtime.cs", csharp::RUNTIME);
    for (path, api) in apis() {
        same(
            &format!("sdk/csharp/src/{}.g.cs", api.service),
            &csharp::generate(&api, &path).unwrap(),
        );
    }
}

#[test]
fn ruby_is_up_to_date() {
    let apis = apis();
    same("sdk/ruby/lib/taunus/runtime.rb", ruby::RUNTIME);
    for (path, api) in &apis {
        same(
            &format!("sdk/ruby/lib/taunus/{}.rb", api.service.to_ascii_lowercase()),
            &ruby::generate(api, path).unwrap(),
        );
    }
    same("sdk/ruby/lib/taunus.rb", &ruby::index(&apis.iter().map(|(_, a)| a).collect::<Vec<_>>()));
}

#[test]
fn no_two_services_share_a_name() {
    let apis = apis();
    let mut names: Vec<&str> = apis.iter().map(|(_, a)| a.service.as_str()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), apis.len());
}
