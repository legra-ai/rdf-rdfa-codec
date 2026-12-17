//! The XML spelling of HTML markup inside XML literals.

use super::event::StartTag;
use crate::Error;
use crate::attributes::Attributes;
use crate::terms::xml_char;

/// XML markup captured from HTML for an open XML literal.
pub(crate) struct XmlMarkup(String);

impl XmlMarkup {
    /// The XML start tag of `tag`, without its angle brackets.
    pub(crate) fn start_tag(tag: &StartTag) -> Result<Self, Error> {
        if !xsd_datatypes::Xml11Name::ncname(&tag.name) {
            return Err(Error::Unsupported("HTML element name has no XML form"));
        }
        let mut markup = Self(tag.name.to_string());
        if tag.parent_namespace != Some(tag.namespace) {
            markup.attribute("xmlns", tag.namespace.iri())?;
        }
        for attribute in &tag.attributes {
            let name: &str = &attribute.name.local;
            let value: &str = &attribute.value;
            let xml_name = match name.split_once(':') {
                None if name == "xmlns" => continue,
                None => name,
                Some(("xmlns", prefix)) if Attributes::is_binding(prefix, value) => name,
                Some(("xml", "lang")) => name,
                Some(_) => continue,
            };
            if xml_name.split(':').all(xsd_datatypes::Xml11Name::ncname) {
                markup.attribute(xml_name, value)?;
            }
        }
        Ok(markup)
    }

    /// Character data escaped for XML.
    pub(crate) fn text(text: &str) -> Result<Self, Error> {
        let mut markup = Self(String::with_capacity(text.len()));
        markup.escaped(text, false)?;
        Ok(markup)
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether a comment has an XML form.
    pub(crate) fn has_comment_form(text: &str) -> bool {
        !text.contains("--") && !text.ends_with('-') && text.chars().all(xml_char)
    }

    fn attribute(&mut self, name: &str, value: &str) -> Result<(), Error> {
        self.0.push(' ');
        self.0.push_str(name);
        self.0.push_str("=\"");
        self.escaped(value, true)?;
        self.0.push('"');
        Ok(())
    }

    fn escaped(&mut self, text: &str, attribute: bool) -> Result<(), Error> {
        for c in text.chars() {
            let escape = match c {
                '&' => "&amp;",
                '<' => "&lt;",
                '>' => "&gt;",
                '"' if attribute => "&quot;",
                '\t' if attribute => "&#9;",
                '\n' if attribute => "&#10;",
                '\r' => "&#13;",
                c if xml_char(c) => {
                    self.0.push(c);
                    continue;
                }
                _ => return Err(Error::Unsupported("HTML character has no XML form")),
            };
            self.0.push_str(escape);
        }
        Ok(())
    }
}
