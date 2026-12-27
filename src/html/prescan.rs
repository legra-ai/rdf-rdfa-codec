//! The encoding that an HTML page names, in the bytes that start it.

use memchr::memmem;

use super::label::Label;

/// What a page says about its encoding.
#[derive(Clone, Copy, Debug)]
pub(super) struct Named<'a> {
    /// The name as it is written.
    pub(super) name: &'a str,
    /// What it stands for, unless the HTML standard does not know it.
    pub(super) label: Option<Label>,
}

impl<'a> Named<'a> {
    fn new(name: &'a [u8]) -> Option<Self> {
        let name = std::str::from_utf8(name).ok()?;
        if name.trim_ascii().is_empty() {
            return None;
        }
        Some(Self {
            name,
            label: Label::of_document(name),
        })
    }
}

/// Reads the start of a page as the HTML standard says in "prescan a byte
/// stream to determine its encoding": only so much of the syntax that a
/// `<meta>` in a comment or in an attribute does not count.
///
/// Every step returns `None` where the bytes end.
pub(super) struct Prescan<'a> {
    bytes: &'a [u8],
    at: usize,
    /// Where the markup starts that is read now, or the first `<meta>` with a
    /// name that the standard does not know.
    markup: usize,
    /// The first name that the standard does not know.
    unknown: Option<Named<'a>>,
}

impl<'a> Prescan<'a> {
    /// The most bytes of a page that are looked at.
    pub(super) const LEN: usize = 1024;

    /// What the page names, once `bytes` tell it: the first name that the
    /// standard knows, or else the first of all. Only a `<meta>` with a
    /// known one counts before the `bytes` are `complete`.
    ///
    /// `from` is where to look on, and is moved past what need not be looked
    /// at again when there are more bytes.
    pub(super) fn of(bytes: &'a [u8], from: &mut usize, complete: bool) -> Option<Named<'a>> {
        let mut this = Self {
            bytes,
            at: *from,
            markup: *from,
            unknown: None,
        };
        let known = this.meta();
        if known.is_some() || !complete {
            *from = this.markup;
            return known;
        }
        let declared = Self::xml_declaration(bytes);
        declared
            .filter(|named| named.label.is_some())
            .or(this.unknown)
            .or(declared)
    }

    /// Looks for a `<meta>` that names a known encoding.
    fn meta(&mut self) -> Option<Named<'a>> {
        loop {
            self.at += memchr::memchr(b'<', self.rest())?;
            if self.unknown.is_none() {
                self.markup = self.at;
            }
            let rest = self.rest();
            if rest.starts_with(b"<!--") {
                // The hyphens can be those of the start, as in `<!-->`.
                self.at += 2 + memmem::find(&rest[2..], b"-->")? + 3;
            } else if Self::opens_meta(rest) {
                self.at += b"<meta".len();
                if let Some(named) = self.tag()? {
                    return Some(named);
                }
            } else if matches!(rest, [b'<', b'/', letter, ..] | [b'<', letter, ..] if letter.is_ascii_alphabetic())
            {
                self.at += rest
                    .iter()
                    .position(|byte| Self::is_space(*byte) || *byte == b'>')?;
                while self.attribute()?.is_some() {}
            } else if matches!(rest, [b'<', b'!' | b'/' | b'?', ..]) {
                self.at += memchr::memchr(b'>', rest)? + 1;
            } else {
                self.at += 1;
            }
        }
    }

    fn opens_meta(rest: &[u8]) -> bool {
        rest.len() > 5
            && rest[..5].eq_ignore_ascii_case(b"<meta")
            && (Self::is_space(rest[5]) || rest[5] == b'/')
    }

    /// The known encoding that the attributes of a `<meta>` name.
    fn tag(&mut self) -> Option<Option<Named<'a>>> {
        let mut has_pragma = false;
        let mut charset = None;
        let mut content = None;
        // Of attributes with one name the first counts.
        let mut seen = [false; 3];
        while let Some((name, value)) = self.attribute()? {
            let known = [&b"http-equiv"[..], b"content", b"charset"]
                .iter()
                .position(|known| name.eq_ignore_ascii_case(known));
            let Some(known) = known else { continue };
            if std::mem::replace(&mut seen[known], true) {
                continue;
            }
            match known {
                0 => has_pragma = value.eq_ignore_ascii_case(b"content-type"),
                1 => content = Self::charset_in(value).and_then(Named::new),
                _ => charset = Some(Named::new(value)),
            }
        }
        let named = charset.unwrap_or_else(|| content.filter(|_| has_pragma));
        let Some(named) = named else {
            return Some(None);
        };
        if named.label.is_none() {
            self.unknown.get_or_insert(named);
            return Some(None);
        }
        Some(Some(named))
    }

    /// The name and the value of the next attribute; `Some(None)` at the end
    /// of the tag.
    fn attribute(&mut self) -> Option<Option<(&'a [u8], &'a [u8])>> {
        self.skip(|byte| Self::is_space(byte) || byte == b'/')?;
        if self.peek()? == b'>' {
            return Some(None);
        }
        let start = self.at;
        // A name can start with `=`.
        self.at += 1;
        self.skip(|byte| !Self::is_space(byte) && !matches!(byte, b'=' | b'/' | b'>'))?;
        let name = &self.bytes[start..self.at];
        self.skip(Self::is_space)?;
        if self.peek()? != b'=' {
            return Some(Some((name, b"")));
        }
        self.at += 1;
        self.skip(Self::is_space)?;
        let quote = self.peek()?;
        if matches!(quote, b'"' | b'\'') {
            let start = self.at + 1;
            let len = memchr::memchr(quote, &self.bytes[start..])?;
            self.at = start + len + 1;
            return Some(Some((name, &self.bytes[start..start + len])));
        }
        let start = self.at;
        self.skip(|byte| !Self::is_space(byte) && byte != b'>')?;
        Some(Some((name, &self.bytes[start..self.at])))
    }

    /// The name behind `charset=` in the `content` of a `<meta>`.
    fn charset_in(content: &'a [u8]) -> Option<&'a [u8]> {
        const CHARSET: &[u8] = b"charset";
        let mut rest = content;
        loop {
            let at = rest
                .windows(CHARSET.len())
                .position(|part| part.eq_ignore_ascii_case(CHARSET))?;
            rest = rest[at + CHARSET.len()..].trim_ascii_start();
            let Some(value) = rest.strip_prefix(b"=") else {
                continue;
            };
            let value = value.trim_ascii_start();
            if let [quote @ (b'"' | b'\''), quoted @ ..] = value {
                return Some(&quoted[..memchr::memchr(*quote, quoted)?]);
            }
            let end = value
                .iter()
                .position(|byte| Self::is_space(*byte) || *byte == b';');
            return Some(&value[..end.unwrap_or(value.len())]);
        }
    }

    /// The name in an XML declaration, which counts without a `<meta>`.
    fn xml_declaration(bytes: &'a [u8]) -> Option<Named<'a>> {
        let content = bytes.strip_prefix(b"<?xml")?;
        let content = &content[..memchr::memchr(b'>', content)?];
        let after = &content[memmem::find(content, b"encoding")? + b"encoding".len()..];
        let value = after.trim_ascii_start().strip_prefix(b"=")?;
        let [quote @ (b'"' | b'\''), quoted @ ..] = value.trim_ascii_start() else {
            return None;
        };
        Named::new(&quoted[..memchr::memchr(*quote, quoted)?])
    }

    fn rest(&self) -> &'a [u8] {
        self.bytes.get(self.at..).unwrap_or_default()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    /// Goes to the next byte that is not `passed`.
    fn skip(&mut self, passed: impl Fn(u8) -> bool) -> Option<()> {
        self.at += self.rest().iter().position(|byte| !passed(*byte))?;
        Some(())
    }

    const fn is_space(byte: u8) -> bool {
        matches!(byte, b'\t' | b'\n' | b'\x0C' | b'\r' | b' ')
    }
}
