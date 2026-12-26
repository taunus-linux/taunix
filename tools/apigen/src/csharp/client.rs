//! The `<Service>Client` class: requests, commands and event dispatch.
use super::{camel, cs_type, summary};
use crate::schema::{json_literal, Api, Command, Field, Message, Ty};
use std::fmt::Write;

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
            let class = api.reply_class(name);
            params.push("TimeSpan? timeout = null".into());
            let _ = writeln!(
                out,
                "    public async Task<{class}> {}({})\n    {{",
                r.name,
                params.join(", ")
            );
            let _ = writeln!(
                out,
                "        var line = await Request((w, rid) => {{ {body} }}, timeout)\
                 .ConfigureAwait(false);"
            );
            let _ = writeln!(
                out,
                "        return JsonSerializer.Deserialize(line, {ctx}.Default.{class}) \
                 ?? throw new ApiException(\"empty reply\");\n    }}"
            );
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
    let ret = if c.returns { "string" } else { "void" };
    let _ = writeln!(out, "    public {ret} {}({}) => {call};\n", c.name, params.join(", "));
}

/// Ends the class after its last member, without the blank line that follows it.
fn close_class(out: &mut String) {
    while out.ends_with("\n\n") {
        out.pop();
    }
    out.push_str("}\n");
}

/// The client of a service that takes text commands.
pub(super) fn command_client(out: &mut String, api: &Api) {
    let _ = writeln!(out, "public sealed class {}Client {{", api.service);
    for c in &api.commands {
        command(out, &api.socket, c);
    }
    close_class(out);
}

/// Hands each line from the service to the reply or the event it is.
fn on_line(out: &mut String, api: &Api, ctx: &str) -> Result<(), String> {
    out.push_str(
        "\n    protected override void OnLine(string line) {\n        \
         using var doc = JsonDocument.Parse(line);\n        var root = doc.RootElement;\n",
    );
    if api.requests.iter().any(|r| r.reply.is_some()) {
        out.push_str("        if (CompleteReply(root, line)) return;\n");
    }
    for e in &api.events {
        let key = e.fields.first().ok_or(format!("event {} has no fields", e.name))?.name.clone();
        let _ = writeln!(
            out,
            "        if (root.TryGetProperty(\"{key}\", out _) \
             && JsonSerializer.Deserialize(line, {ctx}.Default.{n}Event) is {{ }} {v}) \
             {{ {n}Received?.Invoke({v}); return; }}",
            n = e.name,
            v = camel(&e.name)
        );
    }
    out.push_str("    }\n\n");
    Ok(())
}

/// The client of a service that speaks JSON lines.
pub(super) fn socket_client(out: &mut String, api: &Api, ctx: &str) -> Result<(), String> {
    let ns = &api.service;
    let _ = writeln!(out, "public sealed class {ns}Client : TaunusClient {{");
    let _ = writeln!(out, "    public {ns}Client() : base(\"{}\") {{ }}\n", api.socket);
    for e in &api.events {
        summary(out, "    ", &e.doc);
        let _ = writeln!(out, "    public event Action<{}Event>? {}Received;", e.name, e.name);
    }
    on_line(out, api, ctx)?;
    for r in &api.requests {
        request(out, api, r, ctx)?;
    }
    close_class(out);
    Ok(())
}
