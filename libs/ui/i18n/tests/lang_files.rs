//! The language files of every crate against what its sources use (`@tr`, `t!`, `tn!`).
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use taunus_i18n::generate::{read_file, Forms, Languages};

/// One translation call in a source file.
struct Use {
    file: PathBuf,
    key: String,
    plural: bool,
    call: String,
}

/// The entries of a folder; one that cannot be listed fails the test instead of passing unchecked.
fn entries(dir: &Path) -> Vec<PathBuf> {
    let fail = |e: std::io::Error| -> ! { panic!("{}: {e}", dir.display()) };
    std::fs::read_dir(dir)
        .unwrap_or_else(|e| fail(e))
        .map(|e| e.unwrap_or_else(|e| fail(e)).path())
        .collect()
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    // not every crate has every source folder
    if !dir.is_dir() {
        return;
    }
    for p in entries(dir) {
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

/// Every translation call in the crate's sources.
fn translations(krate: &Path) -> Vec<Use> {
    let mut sources = Vec::new();
    for sub in ["src", "ui", "slint"] {
        files(&krate.join(sub), &mut sources);
    }
    let mut used = Vec::new();
    for file in &sources {
        let text =
            std::fs::read_to_string(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let slint = file.extension().is_some_and(|x| x == "slint");
        for (key, plural, call) in uses(&text, slint) {
            used.push(Use { file: file.clone(), key, plural, call });
        }
    }
    used
}

fn read_languages(dir: &Path, problems: &mut Vec<String>) -> Languages {
    let mut languages = Languages::new();
    for file in entries(dir).iter().filter(|f| f.extension().is_some_and(|x| x == "json")) {
        match read_file(file) {
            Ok(m) => {
                languages.insert(file.file_stem().unwrap().to_string_lossy().into_owned(), m);
            }
            Err(e) => problems.push(e),
        }
    }
    languages
}

/// Every English key: in the template, well formed and used.
fn check_keys(
    name: &str,
    en: &BTreeMap<String, Forms>,
    template: &BTreeMap<String, Forms>,
    used: &[Use],
    problems: &mut Vec<String>,
) {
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
        if !used.iter().any(|u| u.key == *key) {
            problems.push(format!("{name}: {key} is in en.json but nothing uses it"));
        }
        // the count of a plural is `{n}`; `{}` is only for further arguments, so alone it would
        // show as it stands
        if forms.len() == 2 && forms.iter().any(|f| f.contains("{}") && !f.contains("{n}")) {
            problems
                .push(format!("{name}/lang/en.json: {key}: a plural's number is {{n}}, not {{}}"));
        }
    }
}

/// Every language can be chosen and has no key English lacks.
fn check_languages(name: &str, languages: &Languages, problems: &mut Vec<String>) {
    let en = &languages[taunus_i18n::DEFAULT];
    for (code, lang) in languages {
        if !taunus_i18n::LANGUAGES.iter().any(|(c, _)| c == code) {
            problems.push(format!(
                "{name}: {code}.json is not in taunus_i18n::LANGUAGES, so it cannot be chosen"
            ));
        }
        for key in lang.keys().filter(|k| !en.contains_key(*k)) {
            problems.push(format!("{name}: {key} is in {code}.json but not in en.json"));
        }
    }
}

/// Every call has an English entry of the matching kind.
fn check_uses(name: &str, en: &BTreeMap<String, Forms>, used: &[Use], problems: &mut Vec<String>) {
    for Use { file, key, plural, call } in used {
        let at = file.display();
        match en.get(key) {
            None => {
                problems.push(format!("{at}: key {key:?} is not in {name}/lang/en.json: {call}"))
            }
            Some(forms) if (forms.len() == 2) != *plural => problems
                .push(format!("{at}: {key}: plural use and [one, other] entry must go together")),
            _ => {}
        }
    }
}

fn check(krate: &Path, problems: &mut Vec<String>) {
    let name = krate.display().to_string();
    let used = translations(krate);
    let dir = krate.join("lang");
    if !dir.is_dir() {
        if let Some(Use { file, .. }) = used.first() {
            problems
                .push(format!("{}: translates, but {name} has no lang/ folder", file.display()));
        }
        return;
    }
    let languages = read_languages(&dir, problems);
    let (Some(en), Some(template)) = (languages.get("en"), languages.get("template")) else {
        problems.push(format!("{name}/lang needs en.json and template.json"));
        return;
    };
    check_keys(&name, en, template, &used, problems);
    check_languages(&name, &languages, problems);
    check_uses(&name, en, &used, problems);
}

#[test]
fn language_files_match_the_sources() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut problems = Vec::new();
    // libs/ has a level of groups (platform, ui, ...) above its crates
    let mut groups = vec![root.join("apps"), root.join("session"), root.join("system")];
    groups.extend(entries(&root.join("libs")).into_iter().filter(|p| p.is_dir()));
    for group in groups {
        for krate in entries(&group) {
            // this crate's sources only hold examples
            if krate.is_dir() && krate.file_name().is_some_and(|n| n != "i18n") {
                check(&krate, &mut problems);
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
