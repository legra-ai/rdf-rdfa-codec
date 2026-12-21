//! RDFa processing of HTML element events.

use std::collections::VecDeque;

use tokio::io::AsyncRead;

use super::event::{HtmlEvent, StartTag};
use super::markup::XmlMarkup;
use super::names::ElementNamespace;
use super::tokens::HtmlTokens;
use crate::attributes::Attributes;
use crate::buffers::{ProcessorBuffers, XmlScratch};
use crate::document::based;
use crate::extraction::Events;
use crate::host::Host;
use crate::outbox::Outbox;
use crate::processor::Processor;
use crate::{Config, Error, ReaderBuffers};

/// Where an HTML document's processing stands.
enum Stage {
    /// Reading ahead until the base IRI is settled.
    Head {
        config: Box<Config>,
        buffers: Box<ProcessorBuffers>,
        // bounded: the events before the body begins.
        lookahead: VecDeque<HtmlEvent>,
    },
    /// Processing events, the held head events first.
    Body {
        processor: Box<Processor>,
        // bounded: the events before the body begins.
        replay: VecDeque<HtmlEvent>,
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
    /// Room for the next XML document; unused by this one.
    xml: XmlScratch,
}

impl<R: AsyncRead + Unpin> HtmlEvents<R> {
    /// Reads in `buffers`, whose outbox is the caller's.
    pub(crate) fn new(source: R, config: Config, buffers: ReaderBuffers) -> Self {
        Self {
            tokens: HtmlTokens::new(source, config.max_bytes, config.memory, buffers.input),
            stage: Stage::Head {
                config: Box::new(config),
                buffers: Box::new(buffers.processor),
                lookahead: VecDeque::new(),
            },
            opened: 0,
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
            lookahead.push_back(event);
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
                let attrs = Attributes::of_html(&tag)?;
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
    async fn step(&mut self, out: &mut Outbox) -> Result<bool, Error> {
        let replayed = match &mut self.stage {
            Stage::Head { .. } => {
                self.settle_base().await?;
                return Ok(true);
            }
            Stage::Body { replay, .. } => replay.pop_front(),
        };
        let event = match replayed {
            Some(event) => event,
            None => match self.tokens.next().await? {
                Some(event) => event,
                None => return Ok(false),
            },
        };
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
