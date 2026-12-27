//! RDFa processing of HTML element events.

use std::collections::VecDeque;

use rdf_structural_model::DocumentPosition;
use tokio::io::AsyncRead;
use xml_input::CharacterEncoding;

use super::event::{HtmlEvent, StartTag};
use super::markup::XmlMarkup;
use super::names::ElementNamespace;
use super::tokens::HtmlTokens;
use crate::attributes::Attributes;
use crate::buffers::{ProcessorBuffers, XmlScratch};
use crate::declared::DeclaredPrefixes;
use crate::document::based;
use crate::extraction::Events;
use crate::host::Host;
use crate::outbox::Outbox;
use crate::processor::Processor;
use crate::{Config, Error, ReaderBuffers};

/// The most tags, texts and comments before the body that are held until the
/// base IRI is settled.
const MAX_HEAD_EVENTS: usize = 65_536;

/// Where an HTML document's processing stands.
enum Stage {
    /// Reading ahead until the base IRI is settled.
    Head {
        config: Box<Config>,
        buffers: Box<ProcessorBuffers>,
        // bounded: the events before the body begins, capped by
        // `MAX_HEAD_EVENTS`.
        lookahead: VecDeque<(HtmlEvent, DocumentPosition)>,
    },
    /// Processing events, the held head events first.
    Body {
        processor: Box<Processor>,
        // bounded: the events before the body begins, capped by
        // `MAX_HEAD_EVENTS`.
        replay: VecDeque<(HtmlEvent, DocumentPosition)>,
    },
}

/// One HTML document read event by event through the RDFa processor.
///
/// The events before the body are held until a `<base>` element or the
/// start of the body settles the base IRI; a later `<base>` is ignored.
pub(crate) struct HtmlEvents<R> {
    tokens: HtmlTokens<R>,
    stage: Stage,
    /// The number of elements opened so far, which labels generated nodes.
    opened: u64,
    /// Where the current event starts, when it was held.
    replayed: Option<DocumentPosition>,
    /// Room for the next XML document; unused by this one.
    xml: XmlScratch,
}

impl<R: AsyncRead + Unpin> HtmlEvents<R> {
    /// Reads in `buffers`, whose outbox is the caller's.
    pub(crate) fn new(source: R, config: Config, buffers: ReaderBuffers) -> Self {
        Self {
            tokens: HtmlTokens::new(source, &config, buffers.input),
            stage: Stage::Head {
                config: Box::new(config),
                buffers: Box::new(buffers.processor),
                lookahead: VecDeque::new(),
            },
            opened: 0,
            replayed: None,
            xml: buffers.xml,
        }
    }

    /// The emptied buffers.
    pub(crate) fn into_buffers(self) -> ReaderBuffers {
        ReaderBuffers {
            input: self.tokens.into_input(),
            xml: self.xml,
            processor: match self.stage {
                Stage::Head { buffers, .. } => *buffers,
                Stage::Body { processor, .. } => processor.into_buffers(),
            },
            out: Outbox::default(),
        }
    }

    /// Read up to the `<base>` element or the body, then start processing.
    async fn settle_base(&mut self) -> Result<(), Error> {
        let Stage::Head {
            config,
            buffers,
            lookahead,
        } = &mut self.stage
        else {
            return Ok(());
        };
        let mut base = None;
        while let Some(event) = self.tokens.next().await? {
            let settled = match &event {
                HtmlEvent::BodyBegins => true,
                HtmlEvent::Open(tag) => {
                    base = tag.base_reference().map(str::to_owned);
                    base.is_some()
                }
                _ => false,
            };
            let held = lookahead.len();
            match (&event, lookahead.back_mut()) {
                // The tokenizer divides text, at every line at least.
                (HtmlEvent::Text(more), Some((HtmlEvent::Text(text), _))) => text.push_str(more),
                _ if held == MAX_HEAD_EVENTS => {
                    return Err(Error::HeadLimit {
                        limit: MAX_HEAD_EVENTS,
                    });
                }
                _ => lookahead.push_back((event, self.tokens.position())),
            }
            if settled {
                break;
            }
        }
        let based_config = based(config, base.as_deref(), config.max_bytes)?;
        self.stage = Stage::Body {
            processor: Box::new(Processor::new(
                based_config,
                Host::Html,
                std::mem::take(buffers),
            )),
            replay: std::mem::take(lookahead),
        };
        Ok(())
    }

    fn apply(&mut self, event: HtmlEvent, out: &mut Outbox) -> Result<(), Error> {
        let Stage::Body { processor, .. } = &mut self.stage else {
            unreachable!("events are applied once the base is settled");
        };
        match event {
            HtmlEvent::Open(tag) => {
                processor.check_depth()?;
                if processor.captures_xml() {
                    let markup = XmlMarkup::start_tag(&tag)?;
                    processor.capture(&["<", markup.as_str(), ">"])?;
                }
                let attrs = Attributes::of_html(tag)?;
                self.opened += 1;
                processor.open(attrs, self.opened, out)
            }
            HtmlEvent::Close(name) => processor.end(&name, out),
            HtmlEvent::Text(text) if processor.captures_xml() => {
                let markup = XmlMarkup::text(&text)?;
                processor.characters(&[markup.as_str()], &text)
            }
            HtmlEvent::Text(text) => processor.characters(&[], &text),
            HtmlEvent::Comment(text) if XmlMarkup::has_comment_form(&text) => {
                processor.capture(&["<!--", &text, "-->"])
            }
            HtmlEvent::Comment(_) | HtmlEvent::BodyBegins => Ok(()),
        }
    }
}

impl<R: AsyncRead + Unpin> Events for HtmlEvents<R> {
    const RESUMES: bool = true;

    fn declared(&self) -> Option<&DeclaredPrefixes> {
        match &self.stage {
            Stage::Body { processor, .. } => processor.declared.as_ref(),
            Stage::Head { .. } => None,
        }
    }

    fn encoding(&self) -> Option<CharacterEncoding> {
        self.tokens.encoding()
    }

    fn declared_encoding(&self) -> Option<&str> {
        self.tokens.declared_encoding()
    }

    fn position(&self) -> DocumentPosition {
        self.replayed.unwrap_or_else(|| self.tokens.position())
    }

    async fn step(&mut self, out: &mut Outbox) -> Result<bool, Error> {
        self.replayed = None;
        let replayed = match &mut self.stage {
            Stage::Head { .. } => {
                self.settle_base().await?;
                return Ok(true);
            }
            Stage::Body { replay, .. } => replay.pop_front(),
        };
        let event = match replayed {
            Some((event, position)) => {
                self.replayed = Some(position);
                event
            }
            None => match self.tokens.next().await? {
                Some(event) => event,
                None => return Ok(false),
            },
        };
        out.expansion.read_to(self.tokens.consumed());
        self.apply(event, out)?;
        Ok(true)
    }
}

impl StartTag {
    /// The `href` of an HTML `<base>` element.
    fn base_reference(&self) -> Option<&str> {
        (self.namespace == ElementNamespace::Html && &*self.name == "base")
            .then(|| self.attribute("href"))
            .flatten()
    }
}
