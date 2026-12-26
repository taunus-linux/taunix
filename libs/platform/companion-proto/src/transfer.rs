//! A file transfer connection (Wi-Fi, companions): the first line is a header instead of `hello`,
//! raw bytes follow.
//!
//! put: `{"put":{..}}` → `{"ok":{"offset":N}}` → the phone sends `size - N` bytes →
//!      `{"done":{"path":".."}}`. With `conflict: "skip"` and a file of that name:
//!      `{"done":{"path":"..","skipped":true}}` at once; with `"ask"`:
//!      `{"err":{"code":"exists",..}}`.
//! get: `{"get":{..}}` → `{"ok":{"size":S,"sha256":".."}}` → `S - offset` bytes.
//! Any failure: `{"err":{..}}` and the device closes.
use crate::error::Error;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Conflict {
    #[default]
    Ask,
    KeepBoth,
    Replace,
    Skip,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Put {
    /// relative to the home folder, e.g. "Downloads"; made if missing
    pub dir: String,
    pub name: String,
    pub size: u64,
    /// of the whole file, lower case hex
    pub sha256: String,
    #[serde(default)]
    pub conflict: Conflict,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Get {
    pub path: String,
    #[serde(default)]
    pub offset: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Header {
    Put(Put),
    Get(Get),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Accept {
    Put { offset: u64 },
    Get { size: u64, sha256: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Done {
    /// where the file is, relative to the home folder
    pub path: String,
    #[serde(default)]
    pub skipped: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Ok(Accept),
    Done(Done),
    Err(Error),
}

fn line(v: &impl Serialize) -> String {
    let mut s = serde_json::to_string(v).unwrap_or_default();
    s.push('\n');
    s
}

impl Header {
    /// None: not a transfer header (a `hello`, or nonsense).
    pub fn parse(text: &str) -> Option<Header> {
        serde_json::from_str(text).ok()
    }
    pub fn to_line(&self) -> String {
        line(self)
    }
}

impl Reply {
    pub fn parse(text: &str) -> Option<Reply> {
        serde_json::from_str(text).ok()
    }
    pub fn to_line(&self) -> String {
        line(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn the_examples_of_the_spec() {
        let same = |a: &str, b: &str| {
            assert_eq!(
                serde_json::from_str::<Value>(a.trim()).unwrap(),
                serde_json::from_str::<Value>(b).unwrap()
            )
        };
        for l in [
            concat!(
                r#"{"put":{"dir":"Downloads","name":"a.jpg","size":123,"#,
                r#""sha256":"..","conflict":"keep_both"}}"#,
            ),
            r#"{"get":{"path":"Pictures/a.jpg","offset":0}}"#,
        ] {
            same(&Header::parse(l).unwrap().to_line(), l);
        }
        for l in [
            r#"{"ok":{"offset":0}}"#,
            r#"{"ok":{"size":123,"sha256":".."}}"#,
            r#"{"done":{"path":"..","skipped":false}}"#,
            r#"{"err":{"code":"exists","text":"x"}}"#,
        ] {
            same(&Reply::parse(l).unwrap().to_line(), l);
        }
        assert_eq!(Header::parse(r#"{"hello":1,"name":"x"}"#), None);
    }
}
