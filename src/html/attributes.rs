//! RDFa attributes of one HTML start tag.

use iri_rfc3987::IriRef;

use super::event::StartTag;
use crate::Error;
use crate::attributes::{Attributes, ElementRole, XML, XMLNS};
use crate::host::Host;

impl Attributes {
    /// Read the RDFa attributes of an HTML element.
    ///
    /// `xmlns:prefix` attributes with a valid binding declare prefixes, and
    /// `xml:lang` sets the language. Other prefixed attribute names are
    /// ignored.
    pub(crate) fn of_html(tag: &StartTag) -> Result<Self, Error> {
        let host = Host::Html;
        let mut attrs = Self::default();
        attrs.role = ElementRole::of(host, Some(tag.namespace.iri()), &tag.name);
        if tag.parent_namespace != Some(tag.namespace) {
            attrs
                .xml_namespaces
                .push((String::new(), tag.namespace.iri().to_owned()));
        }
        for attribute in &tag.attributes {
            let name: &str = &attribute.name.local;
            let value: &str = &attribute.value;
            match name.split_once(':') {
                None if name == "xmlns" => {}
                None => attrs.assign(host, name, value.to_owned())?,
                Some(("xmlns", prefix)) if Self::is_binding(prefix, value) => {
                    attrs.bind(Some(prefix), value.to_owned())?;
                }
                Some(("xml", "lang")) if attrs.language.is_none() => {
                    attrs.language = Some(value.to_owned());
                }
                Some(_) => {}
            }
        }
        attrs.apply_host_rules(host);
        Ok(attrs)
    }

    /// Whether `xmlns:prefix="value"` is a namespace binding XML accepts.
    pub(crate) fn is_binding(prefix: &str, value: &str) -> bool {
        xsd_datatypes::Xml11Name::ncname(prefix)
            && !matches!(prefix, "xml" | "xmlns")
            && !matches!(value, XML | XMLNS)
            && IriRef::parse(value).is_ok()
    }
}
