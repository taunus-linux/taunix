//! The language files of every crate against what its sources use (`@tr`, `t!`, `tn!`).
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use taunus_i18n::generate::read_file;

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs" || x == "slint") {
            out.push(p);
        }
    }
}

/// A string literal at the start of `s` (after blanks): its content and what follows.
fn literal(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start().strip_prefix('"')?;
    let end = s.find('"')?;
    Some((&s[..end], &s[end + 1..]))
}

/// (key, is it used as a plural, call) of every translation in a source file
fn uses(source: &str, slint: bool) -> Vec<(String, bool, String)> {
    let code: String =
        source.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    let calls: &[&str] = if slint { &["@tr("] } else { &["t!(", "tn!("] };
    let mut found = Vec::new();
    for call in calls {
        for (at, _) in code.match_indices(call) {
            // `assert!(` ends in `t!(` too
            if !slint
                && code[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_')
            {
                continue;
            }
            let shown = code[at..].lines().next().unwrap_or("").to_string();
            match literal(&code[at + call.len()..]) {
                Some((key, rest)) => {
                    let plural =
                        if slint { rest.trim_start().starts_with('|') } else { *call == "tn!(" };
                    found.push((key.to_string(), plural, shown));
                }
                None => found.push((String::new(), false, shown)),
            }
        }
    }
    found
}

fn check(krate: &Path, problems: &mut Vec<String>) {
    let name = krate.display();
    let mut sources = Vec::new();
    for sub in ["src", "ui", "slint"] {
        files(&krate.join(sub), &mut sources);
    }
    let used: Vec<(PathBuf, String, bool, String)> = sources
        .iter()
        .flat_map(|f| {
            let text = std::fs::read_to_string(f).unwrap_or_default();
            uses(&text, f.extension().is_some_and(|x| x == "slint"))
                .into_iter()
                .map(|(k, p, s)| (f.clone(), k, p, s))
        })
        .collect();
    let dir = krate.join("lang");
    if !dir.is_dir() {
        if let Some((f, ..)) = used.first() {
            problems.push(format!("{}: translates, but {name} has no lang/ folder", f.display()));
        }
        return;
    }
    let mut languages = BTreeMap::new();
    for e in std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
    {
        match read_file(&e.path()) {
            Ok(m) => {
                languages.insert(e.path().file_stem().unwrap().to_string_lossy().into_owned(), m);
            }
            Err(e) => problems.push(e),
        }
    }
    let (Some(en), Some(template)) = (languages.get("en"), languages.get("template")) else {
        problems.push(format!("{name}/lang needs en.json and template.json"));
        return;
    };
    for (key, forms) in en {
        match template.get(key) {
            None => problems.push(format!("{name}: {key} is missing in template.json")),
            Some(t) if t.len() != forms.len() || t.iter().any(|v| v != key) => {
                problems.push(format!(
                    "{name}: in template.json the value of {key} must be the key ({} time(s))",
                    forms.len()
                ))
            }
            _ => {}
        }
        if !key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || ".-_".contains(c))
            || !key.contains('.')
        {
            problems.push(format!("{name}: {key} is not a key (<area>.<name>, lower case)"));
        }
        if !used.iter().any(|(_, k, ..)| k == key) {
            problems.push(format!("{name}: {key} is in en.json but nothing uses it"));
        }
    }
    for (code, lang) in &languages {
        if !taunus_i18n::LANGUAGES.iter().any(|(c, _)| c == code) {
            problems.push(format!(
                "{name}: {code}.json is not in taunus_i18n::LANGUAGES, so it cannot be chosen"
            ));
        }
        for key in lang.keys().filter(|k| !en.contains_key(*k)) {
            problems.push(format!("{name}: {key} is in {code}.json but not in en.json"));
        }
    }
    // the count of a plural is `{n}`; `{}` is only for further arguments, so alone it would show as it stands
    for (key, forms) in en.iter() {
        if forms.len() == 2 && forms.iter().any(|f| f.contains("{}") && !f.contains("{n}")) {
            problems
                .push(format!("{name}/lang/en.json: {key}: a plural's number is {{n}}, not {{}}"));
        }
    }
    for (file, key, plural, shown) in &used {
        let at = file.display();
        match en.get(key) {
            None => {
                problems.push(format!("{at}: key {key:?} is not in {name}/lang/en.json: {shown}"))
            }
            Some(forms) if (forms.len() == 2) != *plural => problems
                .push(format!("{at}: {key}: plural use and [one, other] entry must go together")),
            _ => {}
        }
    }
}

#[test]
fn language_files_match_the_sources() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut problems = Vec::new();
    // libs/ has a level of groups (platform, ui, ...) above its crates
    let mut groups = vec![root.join("apps"), root.join("session"), root.join("system")];
    groups.extend(std::fs::read_dir(root.join("libs")).unwrap().flatten().map(|e| e.path()));
    for group in groups {
        for e in std::fs::read_dir(&group).unwrap().flatten() {
            // this crate's sources only hold examples
            if e.path().is_dir() && e.file_name() != "i18n" {
                check(&e.path(), &mut problems);
            }
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

#[test]
fn finds_translations() {
    let found = uses(
        "Text { text: @tr(\"a.x\"); }\n// @tr(\"a.no\")\nt: @tr(\"a.n\" | \"a.n\" % 2);",
        true,
    );
    assert_eq!(
        found.iter().map(|f| (f.0.as_str(), f.1)).collect::<Vec<_>>(),
        [("a.x", false), ("a.n", true)]
    );
    let found =
        uses("assert!(x); let a = t!(\n    \"a.x\", 1); taunus_i18n::tn!(\"a.n\", 2);", false);
    assert_eq!(
        found.iter().map(|f| (f.0.as_str(), f.1)).collect::<Vec<_>>(),
        [("a.x", false), ("a.n", true)]
    );
}
