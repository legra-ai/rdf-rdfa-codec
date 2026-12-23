//! The open-element stack, maintained with lightweight HTML rules.

use html5ever::LocalName;
use html5ever::tokenizer::Tag;

use super::event::{HtmlAttribute, HtmlEvent, StartTag};
use super::event_queue::EventQueue;
use super::names::{ContentModel, ElementNamespace, HtmlName, Scope};

/// One open element.
struct OpenElement {
    name: LocalName,
    namespace: ElementNamespace,
}

impl OpenElement {
    fn is_html(&self, name: &str) -> bool {
        self.namespace == ElementNamespace::Html && &*self.name == name
    }

    /// Whether the children of this element are parsed as HTML.
    fn hosts_html(&self) -> bool {
        self.namespace == ElementNamespace::Html
            || self.namespace.is_html_integration_point(&self.name)
    }
}

/// Tracks open elements and turns tags into element events.
///
/// The rules are local: void elements, implied end tags, scoped end tags and
/// foreign content. Elements are never moved: misnested end tags close what
/// they can reach within their scope, or are ignored. An `<html>` start tag
/// after the document element, a `<head>` after the head or body, and a
/// `<body>` after the body has begun are ignored together with their
/// attributes.
pub(crate) struct OpenElements {
    // bounded: capped by the depth limit.
    stack: Vec<OpenElement>,
    max_depth: usize,
    /// An element passed the depth limit. Its event makes the processor
    /// fail, and everything after it is ignored.
    exceeded: bool,
    head_seen: bool,
    body_begun: bool,
}

impl OpenElements {
    pub(crate) const fn new(max_depth: usize) -> Self {
        Self {
            stack: Vec::new(),
            max_depth,
            exceeded: false,
            head_seen: false,
            body_begun: false,
        }
    }

    /// Handle a start tag and say how its content is tokenized.
    pub(crate) fn start(&mut self, tag: Tag, out: &mut EventQueue) -> ContentModel {
        if self.exceeded {
            return ContentModel::Markup;
        }
        if self.in_foreign_content() && HtmlName(&tag.name).breaks_out_of_foreign_content() {
            while self.stack.last().is_some_and(|top| !top.hosts_html()) {
                self.pop(out);
            }
        }
        let namespace = self.child_namespace(&tag.name);
        if namespace != ElementNamespace::Html {
            let self_closing = tag.self_closing;
            self.push(tag, namespace, out);
            if self_closing {
                self.pop(out);
            }
            return ContentModel::Markup;
        }
        match &*tag.name {
            "html" => {
                if self.stack.is_empty() {
                    self.push(tag, namespace, out);
                }
                return ContentModel::Markup;
            }
            "head" => {
                if !self.head_seen && !self.body_begun {
                    self.ensure_root(out);
                    self.head_seen = true;
                    self.push(tag, namespace, out);
                }
                return ContentModel::Markup;
            }
            "body" => {
                if !self.body_begun {
                    self.ensure_root(out);
                    self.close_head(out);
                    self.begin_body(out);
                    self.push(tag, namespace, out);
                }
                return ContentModel::Markup;
            }
            _ => {}
        }
        self.ensure_root(out);
        if !HtmlName(&tag.name).is_head_content() {
            self.close_head(out);
            self.begin_body(out);
        }
        self.imply_end_tags(&tag.name, out);
        let void = HtmlName(&tag.name).is_void();
        let model = ContentModel::of(&tag.name);
        self.push(tag, namespace, out);
        if void {
            self.pop(out);
            return ContentModel::Markup;
        }
        model
    }

    /// Handle an end tag.
    pub(crate) fn end(&mut self, name: &LocalName, out: &mut EventQueue) {
        if self.exceeded {
            return;
        }
        if self.in_foreign_content() {
            let foreign = self
                .stack
                .iter()
                .rposition(|element| element.namespace == ElementNamespace::Html);
            let start = foreign.map_or(0, |index| index + 1);
            if let Some(index) = self.stack[start..]
                .iter()
                .rposition(|element| element.name.eq_ignore_ascii_case(name))
            {
                self.pop_to(start + index, out);
                return;
            }
        }
        match &**name {
            "html" | "body" | "br" => {}
            "head" => self.close_head(out),
            _ => self.close_in_scope(&[name], Scope::for_end_tag(name), out),
        }
    }

    /// Character data, which implies the document element and body.
    pub(crate) fn characters(&mut self, text: String, out: &mut EventQueue) {
        if self.exceeded {
            return;
        }
        let whitespace = text
            .chars()
            .all(|c| matches!(c, ' ' | '\t' | '\n' | '\x0c' | '\r'));
        if self.stack.is_empty() && whitespace {
            return;
        }
        if !whitespace && !self.body_begun {
            self.ensure_root(out);
            if self
                .stack
                .last()
                .is_some_and(|top| top.is_html("head") || top.is_html("html"))
            {
                self.close_head(out);
                self.begin_body(out);
            }
        }
        out.push_back(HtmlEvent::Text(text));
    }

    /// Close every open element at the end of the document.
    pub(crate) fn finish(&mut self, out: &mut EventQueue) {
        while !self.stack.is_empty() {
            self.pop(out);
        }
    }

    /// Whether the current node is outside the HTML namespace.
    pub(crate) fn in_foreign_content(&self) -> bool {
        self.stack
            .last()
            .is_some_and(|top| top.namespace != ElementNamespace::Html)
    }

    fn child_namespace(&self, name: &str) -> ElementNamespace {
        match self.stack.last() {
            Some(top) if !top.hosts_html() => top.namespace,
            _ => match name {
                "svg" => ElementNamespace::Svg,
                "math" => ElementNamespace::MathMl,
                _ => ElementNamespace::Html,
            },
        }
    }

    fn imply_end_tags(&mut self, name: &str, out: &mut EventQueue) {
        match name {
            "li" => self.close_list_item(&["li"], out),
            "dd" | "dt" => self.close_list_item(&["dd", "dt"], out),
            _ => {}
        }
        if HtmlName(name).closes_paragraph() {
            self.close_in_scope(&["p"], Scope::Button, out);
        }
        match name {
            _ if HtmlName(name).is_heading() => {
                if self
                    .stack
                    .last()
                    .is_some_and(|top| HtmlName(&top.name).is_heading())
                {
                    self.pop(out);
                }
            }
            "option" => self.close_current(&["option"], out),
            "optgroup" => {
                self.close_current(&["option"], out);
                self.close_current(&["optgroup"], out);
            }
            "a" | "button" | "nobr" => self.close_in_scope(&[name], Scope::Default, out),
            "td" | "th" => self.close_in_scope(&["td", "th"], Scope::Table, out),
            "tr" => {
                self.close_in_scope(&["td", "th"], Scope::Table, out);
                self.close_in_scope(&["tr"], Scope::Table, out);
            }
            "tbody" | "thead" | "tfoot" => {
                self.close_in_scope(&["td", "th"], Scope::Table, out);
                self.close_in_scope(&["tr"], Scope::Table, out);
                self.close_in_scope(&["tbody", "thead", "tfoot"], Scope::Table, out);
            }
            _ => {}
        }
    }

    fn close_list_item(&mut self, names: &[&str], out: &mut EventQueue) {
        for index in (0..self.stack.len()).rev() {
            let element = &self.stack[index];
            if names.iter().any(|name| element.is_html(name)) {
                self.pop_to(index, out);
                return;
            }
            if element.namespace == ElementNamespace::Html
                && HtmlName(&element.name).stops_list_item_search()
            {
                return;
            }
        }
    }

    /// Close the nearest open element named in `names`, if `scope` reaches it.
    fn close_in_scope(&mut self, names: &[&str], scope: Scope, out: &mut EventQueue) {
        for index in (0..self.stack.len()).rev() {
            let element = &self.stack[index];
            if names.iter().any(|name| element.is_html(name)) {
                self.pop_to(index, out);
                return;
            }
            if element.namespace == ElementNamespace::Html && scope.bounds(&element.name) {
                return;
            }
        }
    }

    fn close_current(&mut self, names: &[&str], out: &mut EventQueue) {
        if self
            .stack
            .last()
            .is_some_and(|top| names.iter().any(|name| top.is_html(name)))
        {
            self.pop(out);
        }
    }

    fn close_head(&mut self, out: &mut EventQueue) {
        if let Some(index) = self
            .stack
            .iter()
            .position(|element| element.is_html("head"))
        {
            self.pop_to(index, out);
        }
    }

    fn begin_body(&mut self, out: &mut EventQueue) {
        if !self.body_begun {
            self.body_begun = true;
            out.push_back(HtmlEvent::BodyBegins);
        }
    }

    fn ensure_root(&mut self, out: &mut EventQueue) {
        if self.stack.is_empty() {
            let name = LocalName::from("html");
            out.push_back(HtmlEvent::Open(StartTag::implied(name.clone(), None)));
            // bounded: the first element, and the limit is at least one.
            self.stack.push(OpenElement {
                name,
                namespace: ElementNamespace::Html,
            });
        }
    }

    fn push(&mut self, tag: Tag, namespace: ElementNamespace, out: &mut EventQueue) {
        let parent_namespace = self.stack.last().map(|top| top.namespace);
        if self.stack.len() == self.max_depth {
            self.exceeded = true;
        } else {
            self.stack.push(OpenElement {
                name: tag.name.clone(),
                namespace,
            });
        }
        out.push_back(HtmlEvent::Open(StartTag {
            name: tag.name,
            namespace,
            parent_namespace,
            attributes: tag
                .attrs
                .into_iter()
                .map(|attribute| HtmlAttribute {
                    name: String::from(&*attribute.name.local),
                    value: String::from(attribute.value),
                })
                .collect(),
        }));
        if self.exceeded {
            // Nothing can settle the base any more.
            out.push_back(HtmlEvent::BodyBegins);
        }
    }

    fn pop_to(&mut self, index: usize, out: &mut EventQueue) {
        while self.stack.len() > index {
            self.pop(out);
        }
    }

    fn pop(&mut self, out: &mut EventQueue) {
        if self.exceeded {
            self.stack.clear();
        }
        if let Some(element) = self.stack.pop() {
            out.push_back(HtmlEvent::Close(element.name));
        }
    }
}
