//! Live list models (model.rs) for the program.
use super::*;
use crate::model;

/// # Safety
/// `rows` is a JSON array or NULL.
#[no_mangle]
pub unsafe extern "C" fn tui_model_new(rows: *const c_char) -> u64 {
    match unsafe { json(rows) } {
        Ok(J::Array(r)) => model::new(r),
        Ok(J::Null) => model::new(vec![]),
        Ok(_) => fail("the rows are not an array"),
        Err(e) => fail(e),
    }
}

/// The program is done with the model; an unknown id is ignored.
#[no_mangle]
pub extern "C" fn tui_model_free(id: u64) {
    model::free(id);
}

/// The number of rows, -1 for an unknown model.
#[no_mangle]
pub extern "C" fn tui_model_len(id: u64) -> i64 {
    model::get(id).map(|m| m.len() as i64).unwrap_or_else(|e| {
        fail::<()>(e);
        -1
    })
}

/// Row `i`, or every row with `i` = -1.
#[no_mangle]
pub extern "C" fn tui_model_get(id: u64, i: i64) -> *mut c_char {
    let r = model::get(id).and_then(|m| {
        if i == -1 {
            Ok(m.all())
        } else {
            usize::try_from(i).ok().and_then(|i| m.row(i)).ok_or_else(|| format!("no row {i}"))
        }
    });
    r.map(|j| out(&j)).unwrap_or_else(fail)
}

/// `op`: 0 set row `i`, 1 insert at `i`, 2 remove `i` (row ignored), 3 replace all (row is an
/// array).
///
/// # Safety
/// `row` is JSON or NULL.
#[no_mangle]
pub unsafe extern "C" fn tui_model_edit(id: u64, op: i32, i: i64, row: *const c_char) -> i32 {
    let r = (|| {
        let m = model::get(id)?;
        let j = unsafe { json(row) }?;
        let i = usize::try_from(i).map_err(|_| "negative row".to_string());
        match op {
            0 => m.set(i?, j),
            1 => m.insert(i?, j),
            2 => m.remove(i?).map(|_| ()),
            3 => m.reset(match j {
                J::Array(a) => a,
                _ => return Err("the rows are not an array".into()),
            }),
            _ => Err(format!("unknown model operation {op}")),
        }
    })();
    r.map(|_| 1).unwrap_or_else(fail)
}
