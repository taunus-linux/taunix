//! The D-Bus object tree as plain data, so that reading it can be tested.
use std::collections::HashMap;
use zbus::zvariant::{OwnedValue, Value};

/// A property value, as far as this crate reads it.
#[derive(Clone, Debug, PartialEq)]
pub enum Prop {
    Bool(bool),
    Str(String),
    Int(i64),
    Other,
}

/// path -> interface -> property -> value (ObjectManager.GetManagedObjects, simplified)
pub type Objects = HashMap<String, HashMap<String, HashMap<String, Prop>>>;

pub(crate) fn props<'a>(
    o: &'a Objects,
    path: &str,
    iface: &str,
) -> Option<&'a HashMap<String, Prop>> {
    o.get(path)?.get(iface)
}

pub(crate) fn flag(p: &HashMap<String, Prop>, k: &str) -> bool {
    matches!(p.get(k), Some(Prop::Bool(true)))
}

pub(crate) fn text<'a>(p: &'a HashMap<String, Prop>, k: &str) -> Option<&'a str> {
    match p.get(k) {
        Some(Prop::Str(s)) if !s.is_empty() => Some(s),
        _ => None,
    }
}

pub(crate) fn int(p: &HashMap<String, Prop>, k: &str) -> Option<i64> {
    match p.get(k) {
        Some(Prop::Int(i)) => Some(*i),
        _ => None,
    }
}

pub(crate) fn with_iface<'a>(
    o: &'a Objects,
    iface: &str,
) -> Vec<(&'a String, &'a HashMap<String, Prop>)> {
    let mut v: Vec<_> = o.iter().filter_map(|(p, i)| Some((p, i.get(iface)?))).collect();
    v.sort_by(|a, b| a.0.cmp(b.0));
    v
}

pub(crate) fn from_value(v: &OwnedValue) -> Prop {
    match &**v {
        Value::Bool(b) => Prop::Bool(*b),
        Value::Str(s) => Prop::Str(s.to_string()),
        Value::ObjectPath(p) => Prop::Str(p.to_string()),
        Value::I16(i) => Prop::Int(*i as i64),
        Value::U16(i) => Prop::Int(*i as i64),
        Value::I32(i) => Prop::Int(*i as i64),
        Value::U32(i) => Prop::Int(*i as i64),
        Value::U8(i) => Prop::Int(*i as i64),
        Value::I64(i) => Prop::Int(*i),
        _ => Prop::Other,
    }
}
