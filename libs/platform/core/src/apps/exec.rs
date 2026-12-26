//! The Exec= line of a desktop entry: splitting it into argv and dropping field codes.
use std::path::Path;

/// Split Exec= into argv: double quotes group, `\` escapes inside them, field codes dropped
/// (%f %F %u %U and the deprecated ones), %c = name, %i = --icon <icon>, %k = file, %% = %.
pub fn exec_argv(exec: &str, name: &str, icon: Option<&str>, file: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for a in split_quoted(exec) {
        match a.as_str() {
            "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
            "%i" => {
                if let Some(i) = icon {
                    out.push("--icon".into());
                    out.push(i.into());
                }
            }
            "%c" => out.push(name.into()),
            "%k" => out.push(file.to_string_lossy().into_owned()),
            _ => out.push(expand_codes(&a, name, file)),
        }
    }
    out
}

/// The words of an Exec= line, quotes and escapes resolved.
fn split_quoted(exec: &str) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut have = false;
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                have = true;
            }
            '\\' if quoted => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            ' ' | '\t' if !quoted => {
                if have || !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                    have = false;
                }
            }
            _ => cur.push(c),
        }
    }
    if have || !cur.is_empty() {
        args.push(cur);
    }
    args
}

/// Field codes inside a longer word: %c and %k are replaced, other letters dropped.
fn expand_codes(word: &str, name: &str, file: &Path) -> String {
    let s = word.replace("%%", "\u{0}").replace("%c", name).replace("%k", &file.to_string_lossy());
    let mut r = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '%' && it.peek().is_some_and(|n| n.is_ascii_alphabetic()) {
            it.next();
        } else {
            r.push(c);
        }
    }
    r.replace('\u{0}', "%")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_parsing() {
        let f = Path::new("/a/b.desktop");
        assert_eq!(exec_argv("firefox %u", "Firefox", None, f), ["firefox"]);
        assert_eq!(
            exec_argv(r#"sh -c "echo \"hi there\"" %F"#, "x", None, f),
            ["sh", "-c", "echo \"hi there\""]
        );
        assert_eq!(
            exec_argv("app %i --name=%c 100%%", "My App", Some("ic"), f),
            ["app", "--icon", "ic", "--name=My App", "100%"]
        );
        assert_eq!(
            exec_argv(r#"/usr/bin/env --unset=X prog --mode=full @@u %U @@"#, "B", None, f),
            ["/usr/bin/env", "--unset=X", "prog", "--mode=full", "@@u", "@@"]
        );
        assert_eq!(exec_argv(r#"prog """#, "x", None, f), ["prog", ""]);
    }
}
