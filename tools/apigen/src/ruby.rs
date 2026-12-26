//! Ruby (3.0+, standard library only: `socket` and `json`).
use crate::schema::{json_literal, Api, Command, Field, Message, Ty};
use std::fmt::Write;

pub const RUNTIME: &str = include_str!("../runtime/taunus_runtime.rb");

fn snake(pascal: &str) -> String {
    let mut out = String::new();
    for (i, c) in pascal.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// A name that is safe as an argument or attribute.
fn ident(s: &str) -> String {
    const KEYWORDS: &[&str] = &[
        "alias", "and", "begin", "break", "case", "class", "def", "defined?", "do", "else",
        "elsif", "end", "ensure", "false", "for", "if", "in", "module", "next", "nil", "not", "or",
        "redo", "rescue", "retry", "return", "self", "super", "then", "true", "undef", "unless",
        "until", "when", "while", "yield",
    ];
    if KEYWORDS.contains(&s) {
        format!("{s}_")
    } else {
        s.to_string()
    }
}

fn comment(out: &mut String, indent: &str, doc: &str) {
    for line in doc.lines() {
        let _ = writeln!(out, "{indent}# {line}");
    }
}

/// What a field starts as, so a missing key on the wire gives a usable value.
fn default(t: &Ty) -> String {
    match t {
        Ty::U32 | Ty::U64 | Ty::I64 => "0".into(),
        Ty::Bool => "false".into(),
        Ty::Str => "\"\"".into(),
        Ty::Named(n) => format!("{n}.new"),
        Ty::List(_) => "[]".into(),
        Ty::Array(t, n) => format!("Array.new({n}) {{ {} }}", default(t)),
        Ty::Opt(_) => "nil".into(),
    }
}

/// Ruby expression turning the parsed JSON value `v` into the field's value.
fn from_json(t: &Ty, v: &str) -> String {
    match t {
        Ty::Named(n) => format!("{n}.from_h({v})"),
        Ty::List(t) | Ty::Array(t, _) => match **t {
            Ty::Named(_) => format!("{v}.map {{ |x| {} }}", from_json(t, "x")),
            _ => v.to_string(),
        },
        Ty::Opt(t) => format!("({v}.nil? ? nil : {})", from_json(t, v)),
        _ => v.to_string(),
    }
}

/// Ruby expression turning the field's value `v` into something JSON can write.
fn to_json(t: &Ty, v: &str) -> String {
    match t {
        Ty::Named(_) => format!("{v}.to_h"),
        Ty::List(t) | Ty::Array(t, _) => match **t {
            Ty::Named(_) => format!("{v}.map {{ |x| {} }}", to_json(t, "x")),
            _ => v.to_string(),
        },
        Ty::Opt(t) => format!("({v}.nil? ? nil : {})", to_json(t, v)),
        _ => v.to_string(),
    }
}

fn record(out: &mut String, m: &Message, class: &str) -> Result<(), String> {
    comment(out, "  ", &m.doc);
    let _ = writeln!(out, "  class {class}");
    let fields: Vec<(&Field, Ty, String)> = m
        .fields
        .iter()
        .map(|f| Ty::parse(&f.ty).map(|t| (f, t, ident(&f.name))))
        .collect::<Result<_, _>>()?;
    for (f, _, name) in &fields {
        comment(out, "    ", &f.doc);
        let _ = writeln!(out, "    attr_accessor :{name}");
    }
    let args: Vec<String> = fields.iter().map(|(_, t, n)| format!("{n}: {}", default(t))).collect();
    let _ = writeln!(out, "\n    def initialize({})", args.join(", "));
    for (_, _, n) in &fields {
        let _ = writeln!(out, "      @{n} = {n}");
    }
    out.push_str("    end\n\n    def self.from_h(h)\n      new(\n");
    for (i, (f, t, n)) in fields.iter().enumerate() {
        let get = format!("h[\"{}\"]", f.name);
        // a key the service leaves out keeps the default
        let value = match t {
            Ty::Opt(_) => from_json(t, &get),
            _ => format!("{get}.nil? ? {} : {}", default(t), from_json(t, &get)),
        };
        let comma = if i + 1 < fields.len() { "," } else { "" };
        let _ = writeln!(out, "        {n}: {value}{comma}");
    }
    out.push_str("      )\n    end\n\n    def to_h\n      {\n");
    for (i, (f, t, n)) in fields.iter().enumerate() {
        let comma = if i + 1 < fields.len() { "," } else { "" };
        let _ = writeln!(out, "        \"{}\" => {}{comma}", f.name, to_json(t, &format!("@{n}")));
    }
    out.push_str("      }\n    end\n  end\n\n");
    Ok(())
}

fn literal(v: &toml::Value) -> Result<String, String> {
    match v {
        toml::Value::String(_) | toml::Value::Boolean(_) | toml::Value::Integer(_) => {
            json_literal(v)
        }
        other => Err(format!(
            "a constant of type {}: only text, booleans and integers",
            other.type_str()
        )),
    }
}

fn reply_class(api: &Api, name: &str) -> String {
    if api.replies.iter().any(|m| m.name == name) {
        format!("{name}Reply")
    } else {
        format!("{name}Event")
    }
}

fn request(out: &mut String, api: &Api, r: &Message) -> Result<(), String> {
    comment(out, "    ", &r.doc);
    let mut params: Vec<String> =
        r.fields.iter().map(|f| ident(f.param.as_deref().unwrap_or(&f.name))).collect();
    let mut parts: Vec<String> = Vec::new();
    for (k, v) in &r.constants {
        parts.push(format!("\"{k}\" => {}", literal(v)?));
    }
    for (f, p) in r.fields.iter().zip(&params) {
        parts.push(format!("\"{}\" => {}", f.name, to_json(&Ty::parse(&f.ty)?, p)));
    }
    let hash = format!("{{ {} }}", parts.join(", "));
    match &r.reply {
        None => {
            let args =
                if params.is_empty() { String::new() } else { format!("({})", params.join(", ")) };
            let _ = writeln!(
                out,
                "    def {}{args}\n      send_json({hash})\n    end\n",
                snake(&r.name)
            );
        }
        Some(name) => {
            params.push("timeout: 10".into());
            let _ = writeln!(
                out,
                "    def {}({})\n      {}.from_h(request({hash}, timeout))\n    end\n",
                snake(&r.name),
                params.join(", "),
                reply_class(api, name)
            );
        }
    }
    Ok(())
}

fn command(out: &mut String, socket: &str, c: &Command) {
    comment(out, "    ", &c.doc);
    let params: Vec<String> = c.fields.iter().map(|a| ident(&a.name)).collect();
    let args = if params.is_empty() { String::new() } else { format!("({})", params.join(", ")) };
    let mut line = c.line.replace('\\', "\\\\").replace('"', "\\\"").replace("#{", "\\#{");
    for a in &c.fields {
        line = line.replace(
            &format!("{{{}}}", a.name),
            &format!("#{{Taunus::Command.arg({})}}", ident(&a.name)),
        );
    }
    let call = format!("Taunus::Command.send_line(\"{socket}\", \"{line}\", {})", c.timeout_s);
    let _ = writeln!(
        out,
        "    def {}{args}\n      {call}{}\n    end\n",
        snake(&c.name),
        if c.returns { "" } else { "\n      nil" }
    );
}

/// `taunus/<service>.rb`.
pub fn generate(api: &Api, source: &str) -> Result<String, String> {
    let mut out = String::new();
    let _ = writeln!(out, "# frozen_string_literal: true\n\n# Generated from {source} by tools/apigen. Do not edit; change the api.toml and regenerate.");
    out.push_str("require_relative \"runtime\"\n\nmodule Taunus\n");
    let _ = writeln!(out, "module {}", api.service);
    for t in &api.types {
        record(&mut out, t, &t.name)?;
    }
    for e in &api.events {
        record(&mut out, e, &format!("{}Event", e.name))?;
    }
    for r in &api.replies {
        record(&mut out, r, &format!("{}Reply", r.name))?;
    }
    comment(&mut out, "  ", &api.doc);
    if !api.commands.is_empty() {
        out.push_str("  class Client\n");
        for c in &api.commands {
            command(&mut out, &api.socket, c);
        }
        while out.ends_with("\n\n") {
            out.pop();
        }
        out.push_str("  end\nend\nend\n");
        return Ok(out);
    }
    out.push_str("  class Client < Taunus::Client\n");
    let _ = writeln!(out, "    def initialize\n      super(\"{}\")\n    end\n", api.socket);
    for e in &api.events {
        comment(&mut out, "    ", &e.doc);
        let _ = writeln!(
            out,
            "    def on_{n}(&block)\n      on(:{n}, &block)\n    end\n",
            n = snake(&e.name)
        );
    }
    out.push_str("    private\n\n    def handle(message)\n");
    for e in &api.events {
        let key = &e.fields.first().ok_or(format!("event {} has no fields", e.name))?.name;
        let _ = writeln!(
            out,
            "      return emit(:{}, {}Event.from_h(message)) if message.key?(\"{key}\")",
            snake(&e.name),
            e.name
        );
    }
    out.push_str("    end\n");
    // requests are public, after the private handler
    out.push_str("\n    public\n\n");
    for r in &api.requests {
        request(&mut out, api, r)?;
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out.push_str("  end\nend\nend\n");
    Ok(out)
}

/// `taunus.rb`: requires every generated service.
pub fn index(apis: &[&Api]) -> String {
    let mut out = String::from("# frozen_string_literal: true\n\n# Generated by tools/apigen. Do not edit.\nrequire_relative \"taunus/runtime\"\n");
    for a in apis {
        let _ = writeln!(out, "require_relative \"taunus/{}\"", a.service.to_ascii_lowercase());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(snake("SaveAlarm"), "save_alarm");
        assert_eq!(ident("end"), "end_");
        assert_eq!(ident("id"), "id");
    }
}
