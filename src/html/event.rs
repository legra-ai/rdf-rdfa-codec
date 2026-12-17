//! Element-level events produced by the HTML element stack.

use html5ever::LocalName;

use super::names::ElementNamespace;

/// One attribute of a start tag, owned so events can cross threads.
pub(crate) struct HtmlAttribute {
    pub(crate) name: String,
    pub(crate) value: String,
}

/// One HTML element opened by a start tag or implied by the stack rules.
pub(crate) struct StartTag {
    pub(crate) name: LocalName,
    pub(crate) namespace: ElementNamespace,
    /// The namespace of the enclosing element, if any.
    pub(crate) parent_namespace: Option<ElementNamespace>,
    // bounded: the attributes of one start tag, capped by the byte limit.
    pub(crate) attributes: Vec<HtmlAttribute>,
}

impl StartTag {
    /// An element implied without a start tag of its own.
    pub(crate) fn implied(name: LocalName, parent_namespace: Option<ElementNamespace>) -> Self {
        Self {
            name,
            namespace: ElementNamespace::Html,
            parent_namespace,
            attributes: Vec::new(),
        }
    }

    /// The value of the attribute spelled `name`, without a namespace.
    pub(crate) fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|attribute| attribute.name == name)
            .map(|attribute| attribute.value.as_str())
    }
}

/// What the element stack reports to RDFa processing, in document order.
pub(crate) enum HtmlEvent {
    Open(StartTag),
    Close(LocalName),
    Text(String),
    Comment(String),
    /// The document body has begun; a later `<base>` is not honoured.
    BodyBegins,
}
