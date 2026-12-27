//! The entities and attributes that a document declares in its DOCTYPE.

use std::borrow::Cow;

use quick_xml::events::BytesStart;
use xml_input::{Doctype, InvalidDoctype};

use crate::Error;

/// What the DOCTYPE of one document declares.
///
/// It rewrites start tags to what they say without a DOCTYPE, so that nothing
/// behind it needs to know the declarations.
pub(crate) struct DocumentType {
    declared: Doctype,
    /// The most bytes one start tag may have.
    limit: usize,
}

impl DocumentType {
    /// Parse the content of one `<!DOCTYPE ...>` event. `standalone` tells
    /// whether the XML declaration calls the document that.
    pub(crate) fn parse(content: &str, standalone: bool, limit: usize) -> Result<Self, Error> {
        match Doctype::parse(content, standalone) {
            Ok(declared) => Ok(Self { declared, limit }),
            Err(InvalidDoctype { error, .. }) => Err(error.into()),
        }
    }

    /// The text of a reference in the content of an element.
    pub(crate) fn expand(&mut self, name: &str) -> Result<&str, Error> {
        Ok(self.declared.expand(name)?)
    }

    /// Refuse a document that grows out of proportion to the `read` bytes.
    pub(crate) fn check_growth(&self, read: u64) -> Result<(), Error> {
        Ok(self.declared.check_growth(|| read)?)
    }

    /// The start tag with the attributes that the DOCTYPE gives it, and
    /// without references to the entities it declares.
    pub(crate) fn plain<'e>(&mut self, element: BytesStart<'e>) -> Result<BytesStart<'e>, Error> {
        let mut element = element;
        if self.declared.has_attributes() {
            let name = element.name().0;
            let completed = self
                .declared
                .complete(name, Self::written(&element), self.limit)?;
            if let Some(tag) = completed {
                let len = name.len();
                element = BytesStart::from_content(tag.content, len);
            }
        }
        if !Self::refers_to_entities(element.attributes_raw()) {
            return Ok(element);
        }
        let values = Self::written(&element).map(|attribute| Ok::<_, Error>(attribute?.1));
        self.declared.check_values(values, self.limit)?;
        let name = element.name().0;
        let mut content = name.to_owned();
        for attribute in Self::written(&element) {
            let (key, value) = attribute?;
            content.push(' ');
            content.push_str(key);
            content.push_str("=\"");
            Self::escape(&mut content, &self.declared.normalize(&value)?);
            content.push('"');
        }
        let len = name.len();
        Ok(BytesStart::from_content(content, len))
    }

    /// Whether `attributes` has a reference that XML itself does not define.
    fn refers_to_entities(attributes: &str) -> bool {
        attributes.split('&').skip(1).any(|rest| {
            !["#", "amp;", "lt;", "gt;", "quot;", "apos;"]
                .iter()
                .any(|known| rest.starts_with(known))
        })
    }

    /// The attributes of `element` as they are written.
    fn written<'a>(
        element: &'a BytesStart<'_>,
    ) -> impl Iterator<Item = Result<(&'a str, Cow<'a, str>), Error>> {
        element.attributes().map(|attribute| {
            let attribute = attribute.map_err(|_| Error::Syntax("invalid XML attribute"))?;
            Ok((attribute.key.0, attribute.value))
        })
    }

    /// Append `text` as markup that stands for it, in content and between
    /// double quotes.
    pub(crate) fn escape(markup: &mut String, text: &str) {
        for character in text.chars() {
            match character {
                '&' => markup.push_str("&amp;"),
                '<' => markup.push_str("&lt;"),
                '>' => markup.push_str("&gt;"),
                '"' => markup.push_str("&quot;"),
                '\t' => markup.push_str("&#9;"),
                '\n' => markup.push_str("&#10;"),
                '\r' => markup.push_str("&#13;"),
                character => markup.push(character),
            }
        }
    }
}
