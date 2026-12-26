//! One-finger touch sequences ("down 640 790; move 640 560 200; wait 300; up").
//!
//! down X Y | move X Y [MS] | up | wait MS | tap X Y [HOLD_MS] | swipe X1 Y1 X2 Y2 [MS]
//! Steps are separated by `;` or newlines, `#` starts a comment.

/// Larger than any coordinate or useful duration in ms (31 years).
const MAX_NUMBER: f64 = 1e12;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Step {
    Down(f64, f64),
    /// target, duration in ms (0 = jump)
    Move(f64, f64, f64),
    Up,
    Wait(f64),
}

pub fn parse(text: &str) -> Result<Vec<Step>, String> {
    let mut out = Vec::new();
    for raw in text.split([';', '\n']) {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut it = line.split_whitespace();
        let op = it.next().unwrap();
        let nums: Result<Vec<f64>, _> = it.map(|v| v.parse::<f64>()).collect();
        let n = nums.map_err(|_| format!("bad number in `{line}`"))?;
        // the player turns these into durations: a huge one, inf or NaN would abort the daemon
        if n.iter().any(|v| !v.is_finite() || v.abs() > MAX_NUMBER) {
            return Err(format!("bad number in `{line}`"));
        }
        let need = |k: usize| {
            if n.len() >= k {
                Ok(())
            } else {
                Err(format!("`{op}` needs {k} numbers: `{line}`"))
            }
        };
        match op {
            "down" => {
                need(2)?;
                out.push(Step::Down(n[0], n[1]));
            }
            "move" => {
                need(2)?;
                out.push(Step::Move(n[0], n[1], n.get(2).copied().unwrap_or(0.0).max(0.0)));
            }
            "up" => out.push(Step::Up),
            "wait" => {
                need(1)?;
                out.push(Step::Wait(n[0]));
            }
            "tap" => {
                need(2)?;
                out.extend([
                    Step::Down(n[0], n[1]),
                    Step::Wait(n.get(2).copied().unwrap_or(50.0)),
                    Step::Up,
                ]);
            }
            "swipe" => {
                need(4)?;
                out.extend([
                    Step::Down(n[0], n[1]),
                    Step::Move(n[2], n[3], n.get(4).copied().unwrap_or(250.0).max(0.0)),
                    Step::Up,
                ]);
            }
            _ => return Err(format!("unknown step `{op}`")),
        }
    }
    if out.is_empty() {
        return Err("empty sequence".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_shorthands() {
        assert_eq!(
            parse("tap 10 20").unwrap(),
            vec![Step::Down(10.0, 20.0), Step::Wait(50.0), Step::Up]
        );
        assert_eq!(
            parse("swipe 1 2 3 4 100 # comment").unwrap(),
            vec![Step::Down(1.0, 2.0), Step::Move(3.0, 4.0, 100.0), Step::Up]
        );
        assert_eq!(parse("down 5 5\nmove 6 6\nup").unwrap().len(), 3);
    }

    #[test]
    fn numbers_that_would_panic_the_player_are_refused_or_clamped() {
        for bad in ["wait inf", "wait 1e30", "move 1 1 1e30", "tap 1 nan", "down -inf 0"] {
            assert!(parse(bad).unwrap_err().contains("bad number"), "{bad}");
        }
        assert_eq!(parse("move 1 2 -5").unwrap(), vec![Step::Move(1.0, 2.0, 0.0)]);
        assert_eq!(parse("swipe 1 2 3 4 -5").unwrap()[1], Step::Move(3.0, 4.0, 0.0));
    }

    #[test]
    fn rejects_bad_input() {
        for bad in ["", "tap 1", "fly 1 2", "down a b", "swipe 1 2 3"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
