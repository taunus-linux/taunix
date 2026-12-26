//! Finding a key and filling in its arguments (same placeholders as Slint's `@tr`).
use std::fmt::{Display, Write};

/// (key, forms), sorted by key; one form, or [one, other]
pub type Entries = &'static [(&'static str, &'static [&'static str])];
/// (language code, entries)
pub type Catalog = &'static [(&'static str, Entries)];

fn find(catalog: Catalog, lang: &str, key: &str) -> Option<&'static [&'static str]> {
    let (_, entries) = catalog.iter().find(|(code, _)| *code == lang)?;
    entries.binary_search_by(|(k, _)| (*k).cmp(key)).ok().map(|i| entries[i].1)
}

/// In `lang`, else in English, else the key itself.
fn form<'a>(catalog: Catalog, lang: &str, key: &'a str, index: usize) -> &'a str {
    find(catalog, lang, key)
        .or_else(|| find(catalog, crate::DEFAULT, key))
        .and_then(|f| f.get(index).or_else(|| f.first()).copied())
        .unwrap_or(key)
}

/// `{}` takes the next argument, `{0}` a numbered one, `{n}` the count; `{{` and `}}` are braces.
fn fill(text: &str, n: Option<i64>, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut rest, mut next) = (text, 0);
    while let Some(p) = rest.find(['{', '}']) {
        out.push_str(&rest[..p]);
        let brace = &rest[p..p + 1];
        rest = &rest[p + 1..];
        if rest.starts_with(brace) {
            out.push_str(brace);
            rest = &rest[1..];
            continue;
        }
        let end = if brace == "{" { rest.find('}') } else { None };
        let Some(end) = end else {
            out.push_str(brace);
            continue;
        };
        let name = &rest[..end];
        let arg = match name {
            "n" if n.is_some() => {
                let _ = write!(out, "{}", n.unwrap_or_default());
                rest = &rest[end + 1..];
                continue;
            }
            "" => {
                next += 1;
                args.get(next - 1)
            }
            _ => name.parse::<usize>().ok().and_then(|i| args.get(i)),
        };
        match arg {
            Some(a) => {
                let _ = write!(out, "{a}");
            }
            None => {
                let _ = write!(out, "{{{name}}}");
            }
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

pub fn text(catalog: Catalog, key: &str, args: &[&dyn Display]) -> String {
    fill(form(catalog, &crate::current(), key, 0), None, args)
}

pub fn plural(catalog: Catalog, key: &str, n: i64, args: &[&dyn Display]) -> String {
    // the English rule; a language that needs another gets it here
    fill(form(catalog, &crate::current(), key, usize::from(n != 1)), Some(n), args)
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: Catalog = &[
        ("de", &[("a.hello", &["Hallo {}"])]),
        (
            "en",
            &[
                ("a.count", &["{n} alarm", "{n} alarms"]),
                ("a.hello", &["Hello {}"]),
                ("a.only", &["Only"]),
            ],
        ),
    ];

    #[test]
    fn language_then_english_then_key() {
        assert_eq!(form(C, "de", "a.hello", 0), "Hallo {}");
        assert_eq!(form(C, "de", "a.only", 0), "Only");
        assert_eq!(form(C, "fr", "a.count", 1), "{n} alarms");
        assert_eq!(form(C, "en", "a.none", 0), "a.none");
    }

    #[test]
    fn placeholders() {
        assert_eq!(fill("{} and {}", None, &[&"a", &2]), "a and 2");
        assert_eq!(fill("{1} {0}", None, &[&"a", &"b"]), "b a");
        assert_eq!(fill("{n} of {}", Some(3), &[&"x"]), "3 of x");
        assert_eq!(fill("{{}} {} {}", None, &[&"é"]), "{} é {}");
    }
}
