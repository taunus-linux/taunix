//! Live list models for the other languages: the rows are kept as JSON and turned into Slint values
//! when the UI reads them, with the element type of the property the model was given to. Changes
//! from the program notify the UI; edits in the UI (a two-way bound field of a row) are written
//! back, so the program reads them.
use crate::convert::{from_json, to_json};
use i_slint_compiler::langtype::Type;
use serde_json::Value as J;
use slint::{Model, ModelNotify, ModelRc, ModelTracker};
use slint_interpreter::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

pub struct JsonModel {
    id: u64,
    rows: RefCell<Vec<J>>,
    ty: RefCell<Type>,
    notify: ModelNotify,
}

thread_local! {
    static MODELS: RefCell<HashMap<u64, Rc<JsonModel>>> = RefCell::new(HashMap::new());
    static NEXT: Cell<u64> = const { Cell::new(1) };
}

pub fn new(rows: Vec<J>) -> u64 {
    let id = NEXT.with(|n| n.replace(n.get() + 1));
    let m = Rc::new(JsonModel {
        id,
        rows: RefCell::new(rows),
        ty: RefCell::new(Type::Invalid),
        notify: ModelNotify::default(),
    });
    MODELS.with(|r| r.borrow_mut().insert(id, m));
    id
}

pub fn get(id: u64) -> Result<Rc<JsonModel>, String> {
    MODELS.with(|r| r.borrow().get(&id).cloned()).ok_or_else(|| format!("no model {id}"))
}

/// The program is done with it (the UI may still hold it).
pub fn free(id: u64) {
    MODELS.with(|r| r.borrow_mut().remove(&id));
}

/// The id of a model made here, so reading a property gives back the same model.
pub fn id_of(m: &ModelRc<Value>) -> Option<u64> {
    m.as_any().downcast_ref::<JsonModel>().map(|m| m.id)
}

impl JsonModel {
    /// The element type, once the model is given to a property: the rows so far are brought into
    /// its form.
    pub fn set_type(&self, t: Type) {
        if t == Type::Invalid || *self.ty.borrow() == t {
            return;
        }
        *self.ty.borrow_mut() = t;
        let rows: Vec<J> = self
            .rows
            .borrow()
            .iter()
            .enumerate()
            .map(|(i, r)| {
                self.norm(r.clone()).unwrap_or_else(|e| {
                    eprintln!("taunus-ui: model row {i}: {e}");
                    r.clone()
                })
            })
            .collect();
        *self.rows.borrow_mut() = rows;
    }

    /// A row in the element type's form (defaults filled in, enum names), so the program reads back
    /// what the UI shows; a row the type does not take fails at the program's call.
    fn norm(&self, row: J) -> Result<J, String> {
        let t = self.ty.borrow();
        if *t == Type::Invalid {
            Ok(row)
        } else {
            from_json(&t, &row).map(|v| to_json(&v))
        }
    }

    pub fn len(&self) -> usize {
        self.rows.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn row(&self, i: usize) -> Option<J> {
        self.rows.borrow().get(i).cloned()
    }

    pub fn all(&self) -> J {
        J::Array(self.rows.borrow().clone())
    }

    pub fn reset(&self, rows: Vec<J>) -> Result<(), String> {
        let rows = rows.into_iter().map(|r| self.norm(r)).collect::<Result<Vec<_>, _>>()?;
        *self.rows.borrow_mut() = rows;
        self.notify.reset();
        Ok(())
    }

    pub fn set(&self, i: usize, row: J) -> Result<(), String> {
        let row = self.norm(row)?;
        *self.rows.borrow_mut().get_mut(i).ok_or_else(|| format!("no row {i}"))? = row;
        self.notify.row_changed(i);
        Ok(())
    }

    pub fn insert(&self, i: usize, row: J) -> Result<(), String> {
        let row = self.norm(row)?;
        let len = self.len();
        if i > len {
            return Err(format!("row {i} is past the end ({len})"));
        }
        self.rows.borrow_mut().insert(i, row);
        self.notify.row_added(i, 1);
        Ok(())
    }

    pub fn remove(&self, i: usize) -> Result<J, String> {
        if i >= self.len() {
            return Err(format!("no row {i}"));
        }
        let r = self.rows.borrow_mut().remove(i);
        self.notify.row_removed(i, 1);
        Ok(r)
    }
}

impl Model for JsonModel {
    type Data = Value;

    fn row_count(&self) -> usize {
        self.len()
    }

    fn row_data(&self, row: usize) -> Option<Value> {
        let r = self.row(row)?;
        // a row the type does not accept (set before the model was given to a property): skipped,
        // not a crash
        from_json(&self.ty.borrow(), &r).ok()
    }

    fn set_row_data(&self, row: usize, data: Value) {
        if let Some(r) = self.rows.borrow_mut().get_mut(row) {
            *r = to_json(&data);
        }
        self.notify.row_changed(row);
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_row_the_type_does_not_take_stays_for_the_program_and_is_not_shown() {
        let m = get(new(vec![json!("yes"), json!(true)])).unwrap();
        m.set_type(Type::Bool);
        assert_eq!(m.all(), json!(["yes", true]));
        assert!(m.row_data(0).is_none());
        assert!(m.row_data(1).is_some());
        assert!(m.set(1, json!("no")).is_err());
    }
}
