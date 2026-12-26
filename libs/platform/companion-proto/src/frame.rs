//! Lines out of a byte stream: UTF-8, ended by `\n`, at most [`MAX_LINE`] bytes without it. A
//! longer line or bad UTF-8 is fatal: close the connection.

/// The longest line, not counting the `\n`.
pub const MAX_LINE: usize = 64 * 1024;

#[derive(Debug, PartialEq)]
pub enum FrameError {
    TooLong,
    NotUtf8,
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            FrameError::TooLong => "line longer than 64 KiB",
            FrameError::NotUtf8 => "line is not UTF-8",
        })
    }
}

impl std::error::Error for FrameError {}

/// Feed it what arrived with [`push`](Self::push), then take lines until
/// [`next_line`](Self::next_line) says None. Feed in pieces (a read buffer at a time): it holds
/// what it is given until the lines are taken.
#[derive(Default)]
pub struct LineDecoder {
    buf: Vec<u8>,
    /// bytes already searched for `\n`
    seen: usize,
}

impl LineDecoder {
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    pub fn next_line(&mut self) -> Result<Option<String>, FrameError> {
        match self.buf[self.seen..].iter().position(|&b| b == b'\n') {
            Some(i) => {
                let end = self.seen + i;
                if end > MAX_LINE {
                    return Err(FrameError::TooLong);
                }
                let mut line: Vec<u8> = self.buf.drain(..=end).collect();
                line.pop();
                self.seen = 0;
                String::from_utf8(line).map(Some).map_err(|_| FrameError::NotUtf8)
            }
            None => {
                self.seen = self.buf.len();
                if self.seen > MAX_LINE {
                    return Err(FrameError::TooLong);
                }
                Ok(None)
            }
        }
    }

    /// What follows the last line taken: the first raw bytes of a file transfer.
    pub fn take_rest(&mut self) -> Vec<u8> {
        self.seen = 0;
        std::mem::take(&mut self.buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_and_joins() {
        let mut d = LineDecoder::default();
        d.push(b"{\"a\":1}\n{\"b\"");
        assert_eq!(d.next_line().unwrap().as_deref(), Some("{\"a\":1}"));
        assert_eq!(d.next_line().unwrap(), None);
        d.push(b":2}\n\nraw");
        assert_eq!(d.next_line().unwrap().as_deref(), Some("{\"b\":2}"));
        assert_eq!(d.next_line().unwrap().as_deref(), Some(""));
        assert_eq!(d.next_line().unwrap(), None);
        assert_eq!(d.take_rest(), b"raw");
    }

    #[test]
    fn limits() {
        let mut d = LineDecoder::default();
        d.push(&vec![b'a'; MAX_LINE]);
        assert_eq!(d.next_line(), Ok(None));
        d.push(b"\n");
        assert_eq!(d.next_line().unwrap().map(|l| l.len()), Some(MAX_LINE));
        d.push(&vec![b'a'; MAX_LINE + 1]);
        assert_eq!(d.next_line(), Err(FrameError::TooLong));
        let mut d = LineDecoder::default();
        d.push(&vec![b'a'; MAX_LINE + 1]);
        d.push(b"\n");
        assert_eq!(d.next_line(), Err(FrameError::TooLong));
        let mut d = LineDecoder::default();
        d.push(b"\xff\n");
        assert_eq!(d.next_line(), Err(FrameError::NotUtf8));
    }
}
