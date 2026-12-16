//! Host-language rules layered on RDFa Core processing.

/// The host language whose rules extend RDFa Core for one document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Host {
    /// XML+RDFa 1.1: RDFa Core only.
    Xml,
    /// XHTML+RDFa 1.1 on the XHTML 1.1 family.
    Xhtml1,
    /// HTML+RDFa 1.1 in either the HTML or the XML serialization.
    Html,
}

impl Host {
    /// Whether the host is a member of the (X)HTML family.
    pub(crate) const fn is_html_family(self) -> bool {
        matches!(self, Self::Xhtml1 | Self::Html)
    }

    /// Whether `@lang` supplies a language when `xml:lang` is absent.
    pub(crate) const fn honours_lang(self) -> bool {
        self.is_html_family()
    }

    /// Whether `<time>` and `@datetime` produce typed literals.
    pub(crate) const fn types_time(self) -> bool {
        matches!(self, Self::Html)
    }

    /// Whether `@rel` and `@rev` next to `@property` keep only CURIEs and IRIs.
    pub(crate) const fn filters_link_types(self) -> bool {
        matches!(self, Self::Html)
    }

    /// Whether `rdfa:copy` expands `rdfa:Pattern` resources.
    pub(crate) const fn copies_properties(self) -> bool {
        matches!(self, Self::Html)
    }

    /// Whether `xml:base` sets the base IRI of a subtree.
    pub(crate) const fn honours_xml_base(self) -> bool {
        matches!(self, Self::Xml)
    }

    /// Whether the initial context includes the XHTML vocabulary terms.
    pub(crate) const fn has_xhtml_terms(self) -> bool {
        matches!(self, Self::Xhtml1)
    }
}
