//! RDFa attributes of one XML element, as seen by a host language.

use std::borrow::Cow;

use iri_namespace::PrefixLabel;
use iri_rfc3987::IriRef;
use quick_xml::XmlVersion;
use quick_xml::events::BytesStart;
use quick_xml::events::attributes::Attribute;
use quick_xml::name::{NamespaceResolver, PrefixDeclaration, ResolveResult};

use crate::Error;
use crate::host::Host;
use crate::json_ld_scripts::JsonLdScripts;
use crate::terms::{check_xml, tokens};

pub(crate) const XML: &str = "http://www.w3.org/XML/1998/namespace";
pub(crate) const XMLNS: &str = "http://www.w3.org/2000/xmlns/";
pub(crate) const XHTML: &str = "http://www.w3.org/1999/xhtml";

/// The host-language role of an element name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ElementRole {
    Head,
    Body,
    Time,
    Script,
    #[default]
    Other,
}

impl ElementRole {
    pub(crate) fn of(host: Host, namespace: Option<&str>, local: &str) -> Self {
        // An XHTML script keeps its meaning in any XML document.
        if local == "script"
            && namespace.map_or(host.is_html_family(), |namespace| namespace == XHTML)
        {
            return Self::Script;
        }
        if !host.is_html_family() || namespace.is_some_and(|namespace| namespace != XHTML) {
            return Self::Other;
        }
        match local {
            "head" => Self::Head,
            "body" => Self::Body,
            "time" => Self::Time,
            _ => Self::Other,
        }
    }
}

#[derive(Default)]
pub(crate) struct Attributes {
    pub(crate) role: ElementRole,
    pub(crate) vocab: Option<String>,
    pub(crate) base: Option<String>,
    pub(crate) language: Option<String>,
    html_language: Option<String>,
    datetime: Option<String>,
    /// The literal datatype follows from the lexical form of a `<time>`.
    pub(crate) time_datatype: bool,
    pub(crate) about: Option<String>,
    pub(crate) prefix: Option<String>,
    pub(crate) property: Option<String>,
    pub(crate) content: Option<String>,
    pub(crate) datatype: Option<String>,
    pub(crate) types: Option<String>,
    pub(crate) rel: Option<String>,
    pub(crate) rev: Option<String>,
    pub(crate) resource: Option<String>,
    pub(crate) href: Option<String>,
    pub(crate) src: Option<String>,
    pub(crate) namespaces: Vec<(PrefixLabel<String>, IriRef<String>)>,
    pub(crate) xml_namespaces: Vec<(String, String)>,
    pub(crate) inlist: bool,
    /// The `type` attribute names the media type of JSON-LD.
    json_ld_type: bool,
}

impl Attributes {
    pub(crate) fn read(
        host: Host,
        resolver: &NamespaceResolver,
        element: &BytesStart<'_>,
    ) -> Result<Self, Error> {
        let mut attrs = Self::default();
        let (namespace, local) = resolver.resolve_element(element.name());
        let namespace = match namespace {
            ResolveResult::Bound(namespace) => Some(normalized(element, namespace.0)?),
            _ => None,
        };
        attrs.role = ElementRole::of(host, namespace.as_deref(), local.as_ref());
        for attribute in element.attributes() {
            let attribute = attribute.map_err(|_| Error::Syntax("invalid XML attribute"))?;
            attrs.add(host, resolver, attribute)?;
        }
        attrs.apply_host_rules(host);
        Ok(attrs)
    }

    fn add(
        &mut self,
        host: Host,
        resolver: &NamespaceResolver,
        attribute: Attribute<'_>,
    ) -> Result<(), Error> {
        let value = attribute.normalized_value(XmlVersion::Explicit1_0)?;
        check_xml(&value)?;
        if let Some(binding) = attribute.key.as_namespace_binding() {
            let prefix = match binding {
                PrefixDeclaration::Default => None,
                PrefixDeclaration::Named(prefix) => Some(prefix),
            };
            return self.bind(prefix, value.into_owned());
        }
        let (namespace, local) = resolver.resolve_attribute(attribute.key);
        let namespace = match namespace {
            ResolveResult::Unknown(_) => return Err(Error::Syntax("unbound attribute prefix")),
            ResolveResult::Unbound => None,
            // The resolver stores the lexical spelling of the binding.
            ResolveResult::Bound(namespace) => Some(normalized_binding(&attribute, namespace.0)?),
        };
        let destination = match namespace.as_deref() {
            Some(XML) => match local.as_ref() {
                "base" if host.honours_xml_base() => &mut self.base,
                "lang" => &mut self.language,
                _ => return Ok(()),
            },
            Some(namespace) if namespace != XHTML => return Ok(()),
            _ => return self.assign(host, local.as_ref(), value.into_owned()),
        };
        if destination.replace(value.into_owned()).is_some() {
            return Err(Error::Syntax("duplicate RDFa attribute"));
        }
        Ok(())
    }

    /// Record an XML namespace binding; a named one is also an RDFa prefix.
    pub(crate) fn bind(&mut self, prefix: Option<&str>, value: String) -> Result<(), Error> {
        let xml_prefix = prefix == Some("xml");
        if value == XMLNS || (value == XML) != xml_prefix {
            return Err(Error::Syntax("invalid reserved XML namespace binding"));
        }
        self.xml_namespaces
            .push((prefix.unwrap_or_default().to_owned(), value.clone()));
        if let Some(prefix) = prefix
            && prefix != "_"
        {
            let namespace =
                IriRef::parse_owned(value).map_err(|_| Error::Syntax("invalid namespace IRI"))?;
            let label = PrefixLabel::try_new(prefix.to_lowercase())
                .map_err(|_| Error::Syntax("invalid namespace prefix"))?;
            self.namespaces.push((label, namespace));
        }
        Ok(())
    }

    /// Record an attribute that has no namespace, by its local name.
    pub(crate) fn assign(&mut self, host: Host, local: &str, value: String) -> Result<(), Error> {
        let destination = match local {
            "about" => &mut self.about,
            "prefix" => &mut self.prefix,
            "property" => &mut self.property,
            "content" => &mut self.content,
            "datatype" => &mut self.datatype,
            "rel" => &mut self.rel,
            "rev" => &mut self.rev,
            "typeof" => &mut self.types,
            "vocab" => &mut self.vocab,
            "inlist" => {
                if self.inlist {
                    return Err(Error::Syntax("duplicate RDFa attribute"));
                }
                self.inlist = true;
                return Ok(());
            }
            "type" => {
                self.json_ld_type = JsonLdScripts::is_media_type(&value);
                return Ok(());
            }
            "resource" => &mut self.resource,
            "href" => &mut self.href,
            "src" => &mut self.src,
            "lang" if host.honours_lang() => &mut self.html_language,
            "datetime" if host.types_time() => &mut self.datetime,
            _ => return Ok(()),
        };
        if destination.replace(value).is_some() {
            return Err(Error::Syntax("duplicate RDFa attribute"));
        }
        Ok(())
    }

    /// Whether the element is a script that holds JSON-LD.
    pub(crate) fn is_json_ld_script(&self) -> bool {
        self.role == ElementRole::Script && self.json_ld_type
    }

    /// Apply the HTML+RDFa and XHTML+RDFa extensions to RDFa Core.
    pub(crate) fn apply_host_rules(&mut self, host: Host) {
        if self.language.is_none() {
            self.language = self.html_language.take();
        }
        if matches!(self.role, ElementRole::Head | ElementRole::Body)
            && self.about.is_none()
            && self.types.is_some()
        {
            self.about = Some(String::new());
        }
        if host.filters_link_types() && self.property.is_some() {
            // HTML+RDFa: next to @property, only CURIE and IRI link types count.
            for links in [&mut self.rel, &mut self.rev] {
                if let Some(value) = links.take() {
                    let kept = tokens(&value)
                        .filter(|token| token.contains(':'))
                        .collect::<Vec<_>>()
                        .join(" ");
                    *links = (!kept.is_empty()).then_some(kept);
                }
            }
        }
        if host.types_time() && self.role == ElementRole::Time && self.content.is_none() {
            self.time_datatype = self.datatype.is_none();
            self.content = self.datetime.take();
        }
    }
}

fn normalized(element: &BytesStart<'_>, namespace: &str) -> Result<String, Error> {
    let attribute = Attribute {
        key: element.name(),
        value: Cow::Borrowed(namespace),
    };
    normalized_binding(&attribute, namespace)
}

fn normalized_binding(attribute: &Attribute<'_>, namespace: &str) -> Result<String, Error> {
    let binding = Attribute {
        key: attribute.key,
        value: Cow::Borrowed(namespace),
    };
    Ok(binding
        .normalized_value(XmlVersion::Explicit1_0)?
        .into_owned())
}
