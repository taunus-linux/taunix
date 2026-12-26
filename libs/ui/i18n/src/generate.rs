//! For build.rs: the `lang/*.json` files as a Rust table (for `t!`) and as .po files
//! (for Slint's `@tr`).
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub type Forms = Vec<String>;
/// language -> key -> forms
pub type Languages = BTreeMap<String, BTreeMap<String, Forms>>;

/// One `<code>.json`: a flat object of texts or [one, other] pairs.
pub fn read_file(file: &Path) -> Result<BTreeMap<String, Forms>, String> {
    let fail = |e: String| format!("{}: {e}", file.display());
    let data = std::fs::read(file).map_err(|e| fail(e.to_string()))?;
    let map: serde_json::Map<String, Value> =
        serde_json::from_slice(&data).map_err(|e| fail(e.to_string()))?;
    map.into_iter()
        .map(|(key, v)| {
            let forms = match &v {
                Value::String(s) => Some(vec![s.clone()]),
                Value::Array(a) if a.len() == 2 => {
                    a.iter().map(|v| v.as_str().map(str::to_string)).collect()
                }
                _ => None,
            };
            let forms =
                forms.ok_or_else(|| fail(format!("{key}: must be a text or [one, other]")))?;
            Ok((key, forms))
        })
        .collect()
}

/// The `lang/` folders merged. A key may be in one folder only; a language lacking a key gets the
/// English text (the template gets the key). Fails on an unreadable or malformed folder or file.
pub fn load(dirs: &[PathBuf]) -> Result<Languages, String> {
    let mut all = Languages::new();
    for dir in dirs {
        let fail = |e: std::io::Error| format!("{}: {e}", dir.display());
        let mut files = std::fs::read_dir(dir)
            .map_err(fail)?
            .map(|e| e.map(|e| e.path()).map_err(fail))
            .collect::<Result<Vec<_>, _>>()?;
        files.retain(|f| f.extension().is_some_and(|x| x == "json"));
        files.sort();
        for f in files {
            let code = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let lang = all.entry(code).or_default();
            for (key, forms) in read_file(&f)? {
                if lang.insert(key.clone(), forms).is_some() {
                    return Err(format!(
                        "{}: {key} is already defined in a shared library",
                        f.display()
                    ));
                }
            }
        }
    }
    let english = all.get(crate::DEFAULT).cloned().unwrap_or_default();
    for (code, lang) in &mut all {
        for (key, forms) in &english {
            let fallback =
                if code == "template" { vec![key.clone(); forms.len()] } else { forms.clone() };
            lang.entry(key.clone()).or_insert(fallback);
        }
    }
    Ok(all)
}

fn rust_source(all: &Languages) -> String {
    let mut s = String::from("&[\n");
    for (code, entries) in all {
        s += &format!("({code:?}, &[\n");
        for (key, forms) in entries {
            s += &format!("({key:?}, &{forms:?}),\n");
        }
        s += "]),\n";
    }
    s + "]\n"
}

fn quoted(text: &str) -> String {
    let escaped =
        text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\t', "\\t");
    format!("\"{escaped}\"")
}

fn po_source(entries: &BTreeMap<String, Forms>) -> String {
    let mut s = String::from(concat!(
        "msgid \"\"\nmsgstr \"Content-Type: text/plain; charset=UTF-8\\n",
        "Plural-Forms: nplurals=2; plural=(n != 1);\\n\"\n",
    ));
    for (key, forms) in entries {
        s += &format!("\nmsgid {}\n", quoted(key));
        match forms.as_slice() {
            [one] => s += &format!("msgstr {}\n", quoted(one)),
            _ => {
                s += &format!("msgid_plural {}\n", quoted(key));
                for (i, f) in forms.iter().enumerate() {
                    s += &format!("msgstr[{i}] {}\n", quoted(f));
                }
            }
        }
    }
    s
}

/// Only when different: a rewritten file would make Cargo run the build script again every time.
fn write_changed(file: &Path, text: &str) -> Result<(), String> {
    if std::fs::read_to_string(file).is_ok_and(|old| old == text) {
        return Ok(());
    }
    std::fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))
        .and_then(|_| std::fs::write(file, text))
        .map_err(|e| format!("{}: {e}", file.display()))
}

/// `<out>/<code>/LC_MESSAGES/<domain>.po` for every language of the folders.
pub fn po(dirs: &[PathBuf], domain: &str, out: &Path) -> Result<(), String> {
    for (code, entries) in load(dirs)? {
        write_changed(
            &out.join(code).join("LC_MESSAGES").join(format!("{domain}.po")),
            &po_source(&entries),
        )?;
    }
    Ok(())
}

fn env(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var_os(name)
            .unwrap_or_else(|| panic!("{name} is not set: call this from build.rs")),
    )
}

/// From a build.rs: the crate's `lang/` (none is fine) into `$OUT_DIR/lang.rs`, for `load!()`.
pub fn rust() {
    let dir = env("CARGO_MANIFEST_DIR").join("lang");
    println!("cargo:rerun-if-changed=build.rs");
    let all = if dir.is_dir() {
        println!("cargo:rerun-if-changed={}", dir.display());
        load(&[dir]).unwrap_or_else(|e| panic!("{e}"))
    } else {
        Languages::new()
    };
    write_changed(&env("OUT_DIR").join("lang.rs"), &rust_source(&all))
        .unwrap_or_else(|e| panic!("{e}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(files: &[(&str, &str)]) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for (name, text) in files {
            std::fs::write(d.path().join(name), text).unwrap();
        }
        d
    }

    #[test]
    fn missing_texts_are_filled_in() {
        let d = dir(&[
            ("en.json", r#"{"a.x":"X","a.n":["one","many"]}"#),
            ("de.json", "{}"),
            ("template.json", "{}"),
        ]);
        let all = load(&[d.path().into()]).unwrap();
        assert_eq!(all["de"]["a.x"], ["X"]);
        assert_eq!(all["template"]["a.n"], ["a.n", "a.n"]);
    }

    #[test]
    fn a_key_belongs_to_one_folder() {
        let (a, b) = (dir(&[("en.json", r#"{"a.x":"X"}"#)]), dir(&[("en.json", r#"{"a.x":"Y"}"#)]));
        assert!(load(&[a.path().into(), b.path().into()]).unwrap_err().contains("a.x"));
    }

    #[test]
    fn po_is_escaped() {
        let d = dir(&[("en.json", r#"{"a.q":"say \"hi\"\n","a.n":["one","many"]}"#)]);
        let s = po_source(&load(&[d.path().into()]).unwrap()["en"]);
        assert!(s.contains(r#"msgstr "say \"hi\"\n""#), "{s}");
        assert!(s.contains("msgstr[1] \"many\""), "{s}");
    }
}
