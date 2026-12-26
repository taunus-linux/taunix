//! Asking a question: it goes into the chat, a worker thread gets the answer (online or from the
//! model on the device) while the window shows it grow, then the outcome is kept with the chat.
use crate::{chats::Chats, online, save, show_list, steps::Steps, turns, with};
use crate::{Chat, ChatWindow, ONLINE, SERVER};
use slint::ComponentHandle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use taunus_i18n::t;
use taunus_llm as llm;
use taunus_llm::text;

/// The conversation as the model gets it: (role, text).
type Convo = Vec<(String, String)>;

/// Ok: the tokens per second, if the model reports them.
type Outcome = Result<Option<f64>, String>;

/// The answer and the steps taken, as far as they got.
struct Reply {
    text: Mutex<String>,
    work: Mutex<Steps>,
    window: slint::Weak<ChatWindow>,
}

impl Reply {
    fn show(&self) {
        let text = text::display(&self.text.lock().unwrap());
        let rows = self.work.lock().unwrap().rows();
        let _ = self.window.upgrade_in_event_loop(move |_| {
            with(|s| turns::progress(&s.turns, &text, rows));
        });
    }

    /// A piece of the answer: the reasoning is over.
    fn piece(&self, piece: &str) {
        self.work.lock().unwrap().settle();
        self.text.lock().unwrap().push_str(piece);
    }
}

pub fn send(ui: &ChatWindow, text: String) {
    let c = ui.global::<Chat>();
    if text.is_empty() || c.get_busy() || c.get_model_state() != "ready" {
        return;
    }
    c.set_busy(true);
    let (convo, stop) = begin(ui, &text);
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let reply = Reply { text: Mutex::default(), work: Mutex::default(), window: weak.clone() };
        let outcome = answer(&reply, &convo, &stop);
        let mut work = reply.work.into_inner().unwrap();
        work.finish();
        let answer = reply.text.into_inner().unwrap().trim().to_string();
        let stopped = stop.load(Ordering::Relaxed);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            conclude(&ui, &work, answer, outcome, stopped);
        });
    });
}

/// Put the question into the chat and the window; what to send and the flag that stops it.
fn begin(ui: &ChatWindow, text: &str) -> (Convo, Arc<AtomicBool>) {
    with(|s| {
        s.chats.ask(text.to_string());
        save(s);
        show_list(ui, s);
        s.turns.push(turns::asked(text));
        s.stop.store(false, Ordering::Relaxed);
        let mut convo = vec![("system".to_string(), llm::system_prompt())];
        // earlier tool calls go along (the model on the device gets them too, see llm)
        convo.extend(trimmed(s.chats.history()).iter().cloned());
        (convo, s.stop.clone())
    })
    .unwrap()
}

/// Ask whoever answers (on the worker thread), filling `reply` as it comes.
fn answer(reply: &Reply, convo: &[(String, String)], stop: &Arc<AtomicBool>) -> Outcome {
    let extra = llm::installed().map(|m| m.extra).unwrap_or("");
    let guard = SERVER.lock().unwrap();
    if ONLINE.load(Ordering::Relaxed) {
        // nobody else is to wait for an online answer
        drop(guard);
        return answer_online(reply, convo, stop);
    }
    let Some(server) = guard.as_ref() else { return Err(t!("chat.not-running")) };
    server.chat(
        convo,
        extra,
        stop,
        |piece| {
            reply.piece(piece);
            reply.show();
        },
        |name, input, result| {
            match result {
                None => reply.work.lock().unwrap().tool(name, input),
                Some(r) => reply.work.lock().unwrap().tool_done(r, r.starts_with("error")),
            }
            reply.show();
        },
    )
}

fn answer_online(reply: &Reply, convo: &[(String, String)], stop: &Arc<AtomicBool>) -> Outcome {
    let r = online::ask(convo, stop, &mut |ev| {
        match ev {
            online::Event::Text(piece) => reply.piece(piece),
            online::Event::Thinking(piece) => reply.work.lock().unwrap().thinking(piece),
            online::Event::Tool(name, input) => reply.work.lock().unwrap().tool(name, input),
            online::Event::ToolDone(text, failed) => {
                reply.work.lock().unwrap().tool_done(text, failed)
            }
        }
        reply.show();
    });
    // stopped: what came so far stays
    if stop.load(Ordering::Relaxed) {
        return Ok(None);
    }
    // the final answer is the one to keep (Claude's comes only there)
    r.map(|text| {
        *reply.text.lock().unwrap() = text;
        None
    })
}

/// The answer is complete (or gave up): show it and keep it.
fn conclude(ui: &ChatWindow, work: &Steps, answer: String, outcome: Outcome, stopped: bool) {
    let note = match &outcome {
        Ok(Some(tps)) if ui.global::<Chat>().get_developer() => {
            t!("chat.tokens-per-second", format!("{tps:.1}"))
        }
        Err(e) => e.clone(),
        _ if stopped => t!("chat.stopped"),
        _ => String::new(),
    };
    let failed = outcome.is_err();
    with(|s| {
        turns::finish(&s.turns, &text::display(&answer), work.rows(), &note, failed);
        keep(&mut s.chats, work.records(), answer, failed);
        save(s);
        show_list(ui, s);
    });
    ui.global::<Chat>().set_busy(false);
}

/// What the tools did is kept with the chat, answer or not. A question that failed without an
/// answer or a tool call is taken back.
fn keep(chats: &mut Chats, records: Vec<String>, answer: String, failed: bool) {
    let acted = !records.is_empty();
    records.into_iter().for_each(|t| chats.push("tool", t));
    if !answer.is_empty() {
        chats.push("assistant", answer);
    } else if failed && !acted {
        // the model saw no answer: let it try again next time
        chats.pop();
    }
}

/// The newest messages that fit comfortably in the context (rough: 4 characters per token, room for
/// the answer). Always starts with a user message.
fn trimmed(h: &[(String, String)]) -> &[(String, String)] {
    let budget = (llm::CONTEXT - 700) * 4; // room for the system prompt and the answer
    let mut used = 0;
    let mut start = h.len();
    while start > 0 && used + h[start - 1].1.len() <= budget {
        used += h[start - 1].1.len();
        start -= 1;
    }
    while start < h.len() && h[start].0 != "user" {
        start += 1;
    }
    &h[start.min(h.len().saturating_sub(1))..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimming_keeps_the_newest_from_a_user_message() {
        let m = |r: &str, n: usize| (r.to_string(), "x".repeat(n));
        let h = vec![
            m("user", 3000),
            m("assistant", 3000),
            m("user", 10),
            m("assistant", 10),
            m("user", 10),
        ];
        let t = trimmed(&h);
        assert_eq!(t.len(), 3);
        assert_eq!(t[0].0, "user");
        // one huge question still goes out (the server reports if it does not fit)
        let h = vec![m("user", 99999)];
        assert_eq!(trimmed(&h).len(), 1);
    }
}
