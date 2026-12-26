//! Slint values <-> JSON, by the declared type: what crosses the C interface. Numbers, strings, bools as they are;
//! colours and brushes as CSS-like strings ("#rrggbbaa", gradients); enums by their value name; images by path;
//! structs as objects (missing fields get their default); arrays as arrays, or `{"$model": id}` for a live model
//! made with `tui_model_new` (changes to it show at once, and edits in the UI land in it).
use crate::model;
use i_slint_compiler::langtype::Type;
use serde_json::{json, Map, Value as J};
use slint::{Image, Model, ModelRc, SharedString, VecModel};
use slint_interpreter::{Struct, Value};
use std::path::Path;

/// Slint names use dashes; Ruby and C# write underscores.
pub fn name(s: &str) -> String {
    s.replace('_', "-")
}

/// The value of a type when nothing is given (a struct's missing field, `nil`).
pub fn default_for(t: &Type) -> Value {
    match t {
        Type::Float32
        | Type::Int32
        | Type::Duration
        | Type::PhysicalLength
        | Type::LogicalLength
        | Type::Rem
        | Type::Angle
        | Type::Percent => Value::Number(0.0),
        Type::String => Value::String(SharedString::default()),
        Type::Bool => Value::Bool(false),
        Type::Color | Type::Brush => Value::Brush(Default::default()),
        Type::Image => Value::Image(Image::default()),
        Type::Array(_) | Type::Model => Value::Model(ModelRc::default()),
        Type::Struct(s) => {
            Value::Struct(s.fields.iter().map(|(k, t)| (k.to_string(), default_for(t))).collect())
        }
        Type::Enumeration(e) => Value::EnumerationValue(
            e.name.to_string(),
            e.values.get(e.default_value).map(|v| v.to_string()).unwrap_or_default(),
        ),
        _ => Value::Void,
    }
}

pub fn from_json(t: &Type, v: &J) -> Result<Value, String> {
    // a live model, wherever an array goes
    if let (Type::Array(_) | Type::Model, Some(id)) = (t, v.get("$model").and_then(J::as_u64)) {
        let elem = if let Type::Array(e) = t { (**e).clone() } else { Type::Invalid };
        return model::get(id).map(|m| {
            m.set_type(elem);
            Value::Model(ModelRc::from(m as std::rc::Rc<dyn Model<Data = Value>>))
        });
    }
    match (t, v) {
        (_, J::Null) => Ok(default_for(t)),
        (Type::Array(e), J::Array(rows)) => {
            let rows = rows.iter().map(|r| from_json(e, r)).collect::<Result<Vec<_>, _>>()?;
            Ok(Value::Model(ModelRc::new(VecModel::from(rows))))
        }
        (Type::Struct(s), J::Object(o)) => {
            let mut out = Struct::default();
            for (k, ft) in &s.fields {
                let given = o.get(k.as_str()).or_else(|| o.get(&k.replace('-', "_")));
                out.set_field(
                    k.to_string(),
                    match given {
                        Some(v) => from_json(ft, v).map_err(|e| format!("{k}: {e}"))?,
                        None => default_for(ft),
                    },
                );
            }
            if let Some(k) = o.keys().find(|k| !s.fields.contains_key(name(k).as_str())) {
                return Err(format!("the struct has no field {k:?}"));
            }
            Ok(Value::Struct(out))
        }
        (Type::Image, J::String(p)) if p.is_empty() => Ok(Value::Image(Image::default())),
        (Type::Image, J::String(p)) => Image::load_from_path(Path::new(p))
            .map(Value::Image)
            .map_err(|e| format!("image {p}: {e}")),
        // a plain enum value name ("tv") as well as "FormFactor.tv"
        (Type::Enumeration(e), J::String(s)) => {
            let v = name(s.rsplit('.').next().unwrap_or(s));
            if e.values.iter().any(|x| *x == v) {
                Ok(Value::EnumerationValue(e.name.to_string(), v))
            } else {
                Err(format!("{s:?} is not a value of {}", e.name))
            }
        }
        (Type::Int32, J::Number(n)) => Ok(Value::Number(n.as_f64().unwrap_or(0.0).trunc())),
        (
            Type::Float32
            | Type::Duration
            | Type::PhysicalLength
            | Type::LogicalLength
            | Type::Rem
            | Type::Angle
            | Type::Percent,
            J::Number(n),
        ) => Ok(Value::Number(n.as_f64().unwrap_or(0.0))),
        (Type::String, J::String(s)) => Ok(Value::String(s.as_str().into())),
        (Type::Bool, J::Bool(b)) => Ok(Value::Bool(*b)),
        (Type::Color | Type::Brush, J::String(_)) => slint_interpreter::json::value_from_json(t, v),
        // no type known (an untyped function argument): the JSON's own
        (Type::Invalid | Type::Void, _) => Ok(untyped(v)),
        _ => Err(format!("{v} does not fit a {t}")),
    }
}

fn untyped(v: &J) -> Value {
    match v {
        J::Bool(b) => Value::Bool(*b),
        J::Number(n) => Value::Number(n.as_f64().unwrap_or(0.0)),
        J::String(s) => Value::String(s.as_str().into()),
        J::Array(a) => {
            Value::Model(ModelRc::new(VecModel::from(a.iter().map(untyped).collect::<Vec<_>>())))
        }
        J::Object(o) => Value::Struct(o.iter().map(|(k, v)| (name(k), untyped(v))).collect()),
        J::Null => Value::Void,
    }
}

fn color(c: slint::Color) -> String {
    format!("#{:02x}{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue(), c.alpha())
}

pub fn to_json(v: &Value) -> J {
    match v {
        Value::Void => J::Null,
        Value::Bool(b) => J::Bool(*b),
        Value::Number(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => json!(*n as i64),
        Value::Number(n) => json!(n),
        Value::String(s) => J::String(s.to_string()),
        Value::EnumerationValue(_, v) => J::String(v.clone()),
        Value::Image(i) => {
            i.path().map(|p| J::String(p.to_string_lossy().into_owned())).unwrap_or(J::Null)
        }
        Value::Brush(slint::Brush::SolidColor(c)) => J::String(color(*c)),
        Value::Model(m) => match model::id_of(m) {
            Some(id) => json!({ "$model": id }),
            None => J::Array(m.iter().map(|r| to_json(&r)).collect()),
        },
        Value::Struct(s) => {
            J::Object(s.iter().map(|(k, v)| (k.to_string(), to_json(v))).collect::<Map<_, _>>())
        }
        // gradients and the rest: the interpreter's own text form
        other => slint_interpreter::json::value_to_json(other).unwrap_or(J::Null),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compile(src: &str) -> slint_interpreter::ComponentDefinition {
        let r = spin(
            slint_interpreter::Compiler::default().build_from_source(src.into(), "t.slint".into()),
        );
        r.diagnostics().for_each(|d| eprintln!("{d}"));
        let d = r.components().next().unwrap();
        d
    }

    fn spin<F: std::future::Future>(f: F) -> F::Output {
        let mut f = std::pin::pin!(f);
        let w = std::task::Waker::noop();
        loop {
            if let std::task::Poll::Ready(v) =
                f.as_mut().poll(&mut std::task::Context::from_waker(w))
            {
                return v;
            }
        }
    }

    fn ty(d: &slint_interpreter::ComponentDefinition, n: &str) -> Type {
        d.properties_and_callbacks().find(|(k, _)| k == n).unwrap().1 .0
    }

    const SRC: &str = r#"
        export enum Kind { plain, fancy-one }
        export struct Row { title: string, done: bool, kind: Kind, n: int }
        export component W inherits Window {
            in-out property <[Row]> rows;
            in-out property <Row> one;
            in-out property <color> c;
            in-out property <length> l;
            in-out property <int> i;
        }"#;

    #[test]
    fn values_round_trip_by_type() {
        let d = compile(SRC);
        let row = json!({"title": "a", "done": true, "kind": "fancy_one", "n": 3});
        let v = from_json(&ty(&d, "one"), &row).unwrap();
        assert_eq!(to_json(&v), json!({"title": "a", "done": true, "kind": "fancy-one", "n": 3}));
        // missing fields: defaults; unknown: refused
        assert_eq!(
            to_json(&from_json(&ty(&d, "one"), &json!({"title": "b"})).unwrap()),
            json!({"title": "b", "done": false, "kind": "plain", "n": 0})
        );
        assert!(from_json(&ty(&d, "one"), &json!({"nope": 1})).is_err());
        assert_eq!(
            to_json(&from_json(&ty(&d, "c"), &json!("#ff000080")).unwrap()),
            json!("#ff000080")
        );
        assert_eq!(to_json(&from_json(&ty(&d, "i"), &json!(2.7)).unwrap()), json!(2));
        assert_eq!(to_json(&from_json(&ty(&d, "l"), &json!(1.5)).unwrap()), json!(1.5));
        assert_eq!(
            to_json(&from_json(&ty(&d, "rows"), &json!([row])).unwrap()).as_array().unwrap().len(),
            1
        );
        assert!(from_json(&ty(&d, "i"), &json!("x")).is_err());
    }
}
