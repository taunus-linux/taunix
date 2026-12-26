//! The conversation as the window shows it: one `Turn` per question, made from the history and
//! updated while the answer comes in.
use crate::{steps::Steps, Step, Turn};
use slint::{Model as _, ModelRc, VecModel};
use taunus_llm::text;

/// The history (role, text) as turns; a question without an answer, or an answer without a
/// question, stands alone.
pub fn from_history(history: &[(String, String)]) -> Vec<Turn> {
    let mut turns: Vec<Turn> = Vec::new();
    let mut tools = Steps::default();
    for (role, said) in history {
        if role == "tool" {
            tools.restore(said);
            continue;
        }
        if role == "user" {
            attach(&mut turns, std::mem::take(&mut tools));
        }
        let said = text::display(said);
        match turns.last_mut() {
            Some(t) if role == "assistant" && t.answer.is_empty() => t.answer = said.into(),
            _ if role == "user" => turns.push(Turn { question: said.into(), ..Default::default() }),
            _ => turns.push(Turn { answer: said.into(), ..Default::default() }),
        }
    }
    attach(&mut turns, tools);
    turns
}

/// What the tools did for the last turn.
fn attach(turns: &mut [Turn], tools: Steps) {
    let rows = tools.rows();
    if let (false, Some(t)) = (rows.is_empty(), turns.last_mut()) {
        t.steps = ModelRc::new(VecModel::from(rows));
    }
}

/// A question just asked.
pub fn asked(question: &str) -> Turn {
    Turn {
        question: text::display(question).into(),
        pending: true,
        answering: true,
        ..Default::default()
    }
}

fn update_last(turns: &VecModel<Turn>, f: impl FnOnce(&mut Turn)) {
    let Some(last) = turns.row_count().checked_sub(1) else { return };
    let Some(mut t) = turns.row_data(last) else { return };
    f(&mut t);
    turns.set_row_data(last, t);
}

/// The answer so far and the steps taken.
pub fn progress(turns: &VecModel<Turn>, answer: &str, steps: Vec<Step>) {
    update_last(turns, |t| {
        t.answer = answer.into();
        t.pending = answer.is_empty();
        t.steps = ModelRc::new(VecModel::from(steps));
    });
}

/// The answer is complete (or gave up); `note` goes under it.
pub fn finish(turns: &VecModel<Turn>, answer: &str, steps: Vec<Step>, note: &str, failed: bool) {
    progress(turns, answer, steps);
    update_last(turns, |t| {
        t.pending = false;
        t.answering = false;
        t.note = note.into();
        t.failed = failed;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_pairs_up() {
        let h: Vec<(String, String)> =
            [("assistant", "hi"), ("user", "a"), ("user", "b"), ("assistant", "c")]
                .iter()
                .map(|(r, t)| (r.to_string(), t.to_string()))
                .collect();
        let t = from_history(&h);
        let pairs: Vec<_> = t.iter().map(|t| (t.question.as_str(), t.answer.as_str())).collect();
        assert_eq!(pairs, [("", "hi"), ("a", ""), ("b", "c")]);
    }
}
