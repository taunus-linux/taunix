//! C# (.NET 8+, Native AOT safe: System.Text.Json source generation, no reflection).
use crate::schema::{json_literal, Api, Command, Field, Message, Ty};
use std::fmt::Write;

pub const RUNTIME: &str = include_str!("../runtime/Taunus.Runtime.cs");

fn pascal(s: &str) -> String {
    s.split('_')
        .map(|p| {
            let mut c = p.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        })
        .collect()
}

fn camel(s: &str) -> String {
    let p = pascal(s);
    let mut c = p.chars();
    let name =
        c.next().map(|f| f.to_ascii_lowercase().to_string() + c.as_str()).unwrap_or_default();
    // a few C# keywords a wire name can be
    if matches!(
        name.as_str(),
        "ref" | "event" | "params" | "string" | "object" | "base" | "in" | "out" | "delete"
    ) {
        format!("@{name}")
    } else {
        name
    }
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn summary(out: &mut String, indent: &str, doc: &str) {
    if doc.is_empty() {
        return;
    }
    for (i, line) in doc.lines().enumerate() {
        let (open, close) = (if i == 0 { "<summary>" } else { "" }, "");
        let _ = writeln!(out, "{indent}/// {open}{}{close}", xml(line));
    }
    // close on the last line
    let last = out.trim_end_matches('\n').rfind('\n').map(|i| i + 1).unwrap_or(0);
    let tail = out[last..].trim_end().to_string() + "</summary>\n";
    out.truncate(last);
    out.push_str(&tail);
}

fn cs_type(t: &Ty) -> String {
    match t {
        Ty::U32 => "uint".into(),
        Ty::U64 => "ulong".into(),
        Ty::I64 => "long".into(),
        Ty::Bool => "bool".into(),
        Ty::Str => "string".into(),
        Ty::Named(n) => n.clone(),
        Ty::List(t) => format!("List<{}>", cs_type(t)),
        Ty::Array(t, _) => format!("{}[]", cs_type(t)),
        Ty::Opt(t) => format!("{}?", cs_type(t)),
    }
}

/// What a property starts as, so a missing key on the wire gives a usable value.
fn cs_default(t: &Ty) -> Option<String> {
    match t {
        Ty::Str => Some("\"\"".into()),
        Ty::Named(_) | Ty::List(_) => Some("new()".into()),
        Ty::Array(t, n) => Some(format!("new {}[{n}]", cs_type(t))),
        _ => None,
    }
}

fn properties(out: &mut String, m: &Message) -> Result<(), String> {
    for f in &m.fields {
        let ty = Ty::parse(&f.ty)?;
        summary(out, "    ", &f.doc);
        let init = cs_default(&ty).map(|d| format!(" = {d};")).unwrap_or_default();
        let _ = writeln!(
            out,
            "    [JsonPropertyName(\"{}\")] public {} {} {{ get; set; }}{init}",
            f.name,
            cs_type(&ty),
            pascal(&f.name)
        );
    }
    Ok(())
}

/// The request writer for one field.
fn write_field(f: &Field, ctx: &str) -> Result<String, String> {
    let var = camel(f.param.as_deref().unwrap_or(&f.name));
    Ok(match Ty::parse(&f.ty)? {
        Ty::Str => format!("w.WriteString(\"{}\", {var});", f.name),
        Ty::U32 | Ty::U64 | Ty::I64 => format!("w.WriteNumber(\"{}\", {var});", f.name),
        Ty::Bool => format!("w.WriteBoolean(\"{}\", {var});", f.name),
        Ty::Named(n) => format!(
            "w.WritePropertyName(\"{}\"); JsonSerializer.Serialize(w, {var}, {ctx}.Default.{n});",
            f.name
        ),
        _ => {
            return Err(format!(
                "request field {}: only numbers, text, booleans and structs can be sent",
                f.name
            ))
        }
    })
}

/// The C# type of the answer a request waits for.
fn reply_class(api: &Api, name: &str) -> String {
    if api.replies.iter().any(|m| m.name == name) {
        format!("{name}Reply")
    } else {
        format!("{name}Event")
    }
}

fn const_write(
    constants: &std::collections::BTreeMap<String, toml::Value>,
) -> Result<String, String> {
    let mut body = String::new();
    for (k, v) in constants {
        let line = match v {
            toml::Value::String(_) => format!("w.WriteString(\"{k}\", {}); ", json_literal(v)?),
            toml::Value::Boolean(b) => format!("w.WriteBoolean(\"{k}\", {b}); "),
            toml::Value::Integer(i) => format!("w.WriteNumber(\"{k}\", {i}); "),
            _ => return Err(format!("constant {k}: only text, booleans and integers")),
        };
        body.push_str(&line);
    }
    Ok(body)
}

fn request(out: &mut String, api: &Api, r: &Message, ctx: &str) -> Result<(), String> {
    summary(out, "    ", &r.doc);
    let mut params: Vec<String> = r
        .fields
        .iter()
        .map(|f| {
            Ty::parse(&f.ty).map(|t| {
                format!("{} {}", cs_type(&t), camel(f.param.as_deref().unwrap_or(&f.name)))
            })
        })
        .collect::<Result<_, _>>()?;
    let mut body = String::from("w.WriteStartObject(); ");
    if r.reply.is_some() {
        body.push_str("w.WriteNumber(\"rid\", rid); ");
    }
    body.push_str(&const_write(&r.constants)?);
    for f in &r.fields {
        let _ = write!(body, "{} ", write_field(f, ctx)?);
    }
    body.push_str("w.WriteEndObject();");
    match &r.reply {
        None => {
            let _ = writeln!(
                out,
                "    public void {}({}) => Send(w => {{ {body} }});",
                r.name,
                params.join(", ")
            );
        }
        Some(name) => {
            let class = reply_class(api, name);
            params.push("TimeSpan? timeout = null".into());
            let _ = writeln!(
                out,
                "    public async Task<{class}> {}({})\n    {{",
                r.name,
                params.join(", ")
            );
            let _ = writeln!(out, "        var line = await Request((w, rid) => {{ {body} }}, timeout).ConfigureAwait(false);");
            let _ = writeln!(out, "        return JsonSerializer.Deserialize(line, {ctx}.Default.{class}) ?? throw new ApiException(\"empty reply\");\n    }}");
        }
    }
    out.push('\n');
    Ok(())
}

fn command(out: &mut String, socket: &str, c: &Command) {
    summary(out, "    ", &c.doc);
    let params: Vec<String> =
        c.fields.iter().map(|a| format!("string {}", camel(&a.name))).collect();
    let mut line = c.line.replace('\\', "\\\\").replace('"', "\\\"");
    for a in &c.fields {
        line = line.replace(
            &format!("{{{}}}", a.name),
            &format!("{{TaunusCommand.Arg({})}}", camel(&a.name)),
        );
    }
    let call = format!(
        "TaunusCommand.Send(\"{socket}\", $\"{line}\", TimeSpan.FromSeconds({}))",
        c.timeout_s
    );
    if c.returns {
        let _ = writeln!(out, "    public string {}({}) => {call};\n", c.name, params.join(", "));
    } else {
        let _ = writeln!(out, "    public void {}({}) => {call};\n", c.name, params.join(", "));
    }
}

/// The whole `<Service>.g.cs`.
pub fn generate(api: &Api, source: &str) -> Result<String, String> {
    let ns = &api.service;
    let ctx = format!("{ns}Json");
    let mut out = String::new();
    let _ = writeln!(out, "// <auto-generated> from {source} by tools/apigen. Do not edit; change the api.toml and regenerate.");
    out.push_str("#nullable enable\nusing System;\nusing System.Collections.Generic;\nusing System.Text.Json;\nusing System.Text.Json.Serialization;\nusing System.Threading.Tasks;\n\n");
    let _ = writeln!(out, "namespace Taunus.{ns};\n");
    for t in &api.types {
        summary(&mut out, "", &t.doc);
        let _ = writeln!(out, "public sealed class {} {{", t.name);
        properties(&mut out, t)?;
        out.push_str("}\n\n");
    }
    for e in &api.events {
        summary(&mut out, "", &e.doc);
        let _ = writeln!(out, "public sealed class {}Event {{", e.name);
        properties(&mut out, e)?;
        out.push_str("}\n\n");
    }
    for r in &api.replies {
        summary(&mut out, "", &r.doc);
        let _ = writeln!(out, "public sealed class {}Reply {{", r.name);
        properties(&mut out, r)?;
        out.push_str("}\n\n");
    }
    for t in &api.types {
        let _ = writeln!(out, "[JsonSerializable(typeof({}))]", t.name);
    }
    for e in &api.events {
        let _ = writeln!(out, "[JsonSerializable(typeof({}Event))]", e.name);
    }
    for r in &api.replies {
        let _ = writeln!(out, "[JsonSerializable(typeof({}Reply))]", r.name);
    }
    // a service of text commands has nothing to serialize
    if !(api.types.is_empty() && api.events.is_empty() && api.replies.is_empty()) {
        let _ = writeln!(out, "internal partial class {ctx} : JsonSerializerContext {{ }}\n");
    }

    summary(&mut out, "", &api.doc);
    if !api.commands.is_empty() {
        let _ = writeln!(out, "public sealed class {ns}Client {{");
        for c in &api.commands {
            command(&mut out, &api.socket, c);
        }
        while out.ends_with("\n\n") {
            out.pop();
        }
        out.push_str("}\n");
        return Ok(out);
    }
    let _ = writeln!(out, "public sealed class {ns}Client : TaunusClient {{");
    let _ = writeln!(out, "    public {ns}Client() : base(\"{}\") {{ }}\n", api.socket);
    for e in &api.events {
        summary(&mut out, "    ", &e.doc);
        let _ = writeln!(out, "    public event Action<{}Event>? {}Received;", e.name, e.name);
    }
    out.push_str("\n    protected override void OnLine(string line) {\n        using var doc = JsonDocument.Parse(line);\n        var root = doc.RootElement;\n");
    if api.requests.iter().any(|r| r.reply.is_some()) {
        out.push_str("        if (CompleteReply(root, line)) return;\n");
    }
    for e in &api.events {
        let key = e.fields.first().ok_or(format!("event {} has no fields", e.name))?.name.clone();
        let _ = writeln!(
            out,
            "        if (root.TryGetProperty(\"{key}\", out _) && JsonSerializer.Deserialize(line, {ctx}.Default.{n}Event) is {{ }} {v}) {{ {n}Received?.Invoke({v}); return; }}",
            n = e.name,
            v = camel(&e.name)
        );
    }
    out.push_str("    }\n\n");
    for r in &api.requests {
        request(&mut out, api, r, &ctx)?;
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out.push_str("}\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(pascal("end_ms"), "EndMs");
        assert_eq!(camel("timer_ringtone"), "timerRingtone");
        assert_eq!(camel("delete"), "@delete");
    }
}
