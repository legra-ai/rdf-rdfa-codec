//! Counting the attributes of a tag that is not complete yet.

use memchr::memchr;

/// The most attributes one tag may have, repeated ones included. The
/// tokenizer compares each with all before it.
pub(super) const MAX_ATTRIBUTES: usize = 1024;

/// A tag of fewer bytes cannot have more than [`MAX_ATTRIBUTES`].
pub(super) const UNCOUNTED_BYTES: usize = 2 * MAX_ATTRIBUTES;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Before the `<`.
    Before,
    /// After `<` or `</`.
    Opened,
    /// Not a tag, or after its `>`.
    Outside,
    ElementName,
    BeforeName,
    Name,
    AfterName,
    BeforeValue,
    Unquoted,
    Quoted(u8),
}

/// Counts attributes over the pieces of one tag, as the tokenizer does.
pub(super) struct AttributeCount {
    state: State,
    names: usize,
}

impl AttributeCount {
    pub(super) const fn new() -> Self {
        Self {
            state: State::Before,
            names: 0,
        }
    }

    pub(super) const fn exceeds_limit(&self) -> bool {
        self.names > MAX_ATTRIBUTES
    }

    /// Read on through the tag, which starts with `<` in the first piece.
    pub(super) fn read(&mut self, mut bytes: &[u8]) {
        while let Some((&byte, rest)) = bytes.split_first() {
            if self.state == State::Outside {
                return;
            }
            if let State::Quoted(quote) = self.state {
                let Some(end) = memchr(quote, bytes) else {
                    return;
                };
                self.state = State::BeforeName;
                bytes = &bytes[end + 1..];
                continue;
            }
            self.state = self.after(byte);
            bytes = rest;
        }
    }

    fn after(&mut self, byte: u8) -> State {
        let space = matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c');
        match (self.state, byte) {
            (State::Before, b'<') | (State::Opened, b'/') => State::Opened,
            (State::Opened, b'a'..=b'z' | b'A'..=b'Z') => State::ElementName,
            (State::Before | State::Opened | State::Outside, _) => State::Outside,
            (_, b'>') => State::Outside,
            (State::ElementName | State::Unquoted, _) if space => State::BeforeName,
            (State::ElementName, b'/') => State::BeforeName,
            (state @ (State::ElementName | State::Unquoted), _) => state,
            (State::BeforeName, _) if space || byte == b'/' => State::BeforeName,
            (State::Name | State::AfterName, _) if space => State::AfterName,
            (State::Name | State::AfterName, b'/') => State::BeforeName,
            (State::Name | State::AfterName, b'=') => State::BeforeValue,
            (State::Name, _) => State::Name,
            (State::BeforeName | State::AfterName, _) => {
                self.names += 1;
                State::Name
            }
            (State::BeforeValue, _) if space => State::BeforeValue,
            (State::BeforeValue, b'"' | b'\'') => State::Quoted(byte),
            (State::BeforeValue, _) => State::Unquoted,
            (state @ State::Quoted(_), _) => state,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AttributeCount;

    fn count(text: &str) -> usize {
        let mut whole = AttributeCount::new();
        whole.read(text.as_bytes());
        let mut divided = AttributeCount::new();
        for byte in text.as_bytes().chunks(1) {
            divided.read(byte);
        }
        assert_eq!(whole.names, divided.names);
        whole.names
    }

    /// Spec: HTML, 13.2.5.32 to 13.2.5.40 (the attribute tokenization states).
    #[test]
    fn counts_attributes_as_the_tokenizer_does() {
        for (text, expected) in [
            ("<p>", 0),
            ("<p a>b c", 1),
            ("<p a b=c d = e/f g='>' h=\"i j\"k>", 6),
            ("<p/a/b", 2),
            ("<p =a =b", 1),
            ("</p a b>", 2),
            ("<!-- a b -->", 0),
            ("<p a=> b", 1),
            ("<p a a a", 3),
        ] {
            assert_eq!(count(text), expected, "{text}");
        }
    }
}
