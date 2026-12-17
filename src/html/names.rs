//! HTML element categories used by the lightweight element-stack rules.

use html5ever::tokenizer::states::RawKind;

/// The namespace an HTML document places an element in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ElementNamespace {
    Html,
    Svg,
    MathMl,
}

impl ElementNamespace {
    pub(crate) const fn iri(self) -> &'static str {
        match self {
            Self::Html => "http://www.w3.org/1999/xhtml",
            Self::Svg => "http://www.w3.org/2000/svg",
            Self::MathMl => "http://www.w3.org/1998/Math/MathML",
        }
    }

    /// Whether children of the element `name` in this namespace are HTML.
    pub(crate) fn is_html_integration_point(self, name: &str) -> bool {
        match self {
            Self::Svg => matches!(name, "foreignobject" | "foreignObject" | "desc" | "title"),
            Self::MathMl => matches!(name, "mi" | "mo" | "mn" | "ms" | "mtext"),
            Self::Html => false,
        }
    }
}

/// How far up the stack an end tag or implied end may search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// The default scope of the HTML parsing algorithm.
    Default,
    /// The default scope plus `button`.
    Button,
    /// The default scope plus `ol` and `ul`.
    ListItem,
    /// Only `html`, `table` and `template` bound the search.
    Table,
}

impl Scope {
    /// Whether an open HTML element `name` ends the search.
    pub(crate) fn bounds(self, name: &str) -> bool {
        let table = matches!(name, "html" | "table" | "template");
        match self {
            Self::Table => table,
            Self::Default => table || Self::default_barrier(name),
            Self::Button => table || Self::default_barrier(name) || name == "button",
            Self::ListItem => table || Self::default_barrier(name) || matches!(name, "ol" | "ul"),
        }
    }

    fn default_barrier(name: &str) -> bool {
        matches!(
            name,
            "applet" | "caption" | "td" | "th" | "marquee" | "object"
        )
    }

    /// The scope an end tag of `name` searches.
    pub(crate) fn for_end_tag(name: &str) -> Self {
        match name {
            "p" => Self::Button,
            "li" => Self::ListItem,
            "table" | "tr" | "td" | "th" | "tbody" | "thead" | "tfoot" | "caption" => Self::Table,
            _ => Self::Default,
        }
    }
}

/// The lowercase local name of an HTML element.
#[derive(Clone, Copy)]
pub(crate) struct HtmlName<'a>(pub(crate) &'a str);

impl HtmlName<'_> {
    /// Elements that never have content or an end tag.
    pub(crate) fn is_void(self) -> bool {
        matches!(
            self.0,
            "area"
                | "base"
                | "basefont"
                | "bgsound"
                | "br"
                | "col"
                | "embed"
                | "frame"
                | "hr"
                | "img"
                | "input"
                | "keygen"
                | "link"
                | "meta"
                | "param"
                | "source"
                | "track"
                | "wbr"
        )
    }

    /// Elements that belong in the document head.
    pub(crate) fn is_head_content(self) -> bool {
        matches!(
            self.0,
            "base"
                | "basefont"
                | "bgsound"
                | "link"
                | "meta"
                | "noscript"
                | "script"
                | "style"
                | "template"
                | "title"
                | "noframes"
        )
    }

    /// Start tags that close an open `p` in button scope.
    pub(crate) fn closes_paragraph(self) -> bool {
        matches!(
            self.0,
            "address"
                | "article"
                | "aside"
                | "blockquote"
                | "center"
                | "details"
                | "dialog"
                | "dir"
                | "div"
                | "dl"
                | "dd"
                | "dt"
                | "fieldset"
                | "figcaption"
                | "figure"
                | "footer"
                | "form"
                | "header"
                | "hgroup"
                | "hr"
                | "li"
                | "listing"
                | "main"
                | "menu"
                | "nav"
                | "ol"
                | "p"
                | "plaintext"
                | "pre"
                | "search"
                | "section"
                | "summary"
                | "table"
                | "ul"
                | "xmp"
        ) || self.is_heading()
    }

    pub(crate) fn is_heading(self) -> bool {
        matches!(self.0, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
    }

    /// Elements whose start tag stops the search for an open `li`, `dd` or `dt`.
    pub(crate) fn stops_list_item_search(self) -> bool {
        !matches!(self.0, "address" | "div" | "p") && self.is_special()
    }

    /// A practical subset of the HTML "special" category.
    fn is_special(self) -> bool {
        self.closes_paragraph()
            || self.is_head_content()
            || matches!(
                self.0,
                "applet"
                    | "area"
                    | "body"
                    | "br"
                    | "button"
                    | "caption"
                    | "col"
                    | "colgroup"
                    | "embed"
                    | "frameset"
                    | "head"
                    | "html"
                    | "iframe"
                    | "img"
                    | "input"
                    | "marquee"
                    | "object"
                    | "select"
                    | "tbody"
                    | "td"
                    | "textarea"
                    | "tfoot"
                    | "th"
                    | "thead"
                    | "tr"
                    | "wbr"
            )
    }

    /// HTML start tags that leave SVG and MathML content.
    pub(crate) fn breaks_out_of_foreign_content(self) -> bool {
        matches!(
            self.0,
            "b" | "big"
                | "blockquote"
                | "body"
                | "br"
                | "center"
                | "code"
                | "dd"
                | "div"
                | "dl"
                | "dt"
                | "em"
                | "embed"
                | "head"
                | "hr"
                | "i"
                | "img"
                | "li"
                | "listing"
                | "menu"
                | "meta"
                | "nobr"
                | "ol"
                | "p"
                | "pre"
                | "ruby"
                | "s"
                | "small"
                | "span"
                | "strong"
                | "strike"
                | "sub"
                | "sup"
                | "table"
                | "tt"
                | "u"
                | "ul"
                | "var"
        ) || self.is_heading()
    }
}

/// How the tokenizer reads the content of an HTML element.
pub(crate) enum ContentModel {
    Markup,
    Raw(RawKind),
    Plaintext,
}

impl ContentModel {
    pub(crate) fn of(name: &str) -> Self {
        match name {
            "script" => Self::Raw(RawKind::ScriptData),
            "style" | "xmp" | "iframe" | "noembed" | "noframes" => Self::Raw(RawKind::Rawtext),
            "title" | "textarea" => Self::Raw(RawKind::Rcdata),
            "plaintext" => Self::Plaintext,
            _ => Self::Markup,
        }
    }
}
