//! Whole-document processing for the (X)HTML host languages.
//!
//! bounded: these hosts retain one document at a time. The XHTML readers keep
//! its input bytes, and the HTML reader keeps its settled tree, both capped by
//! the configured byte and node limits. Property copying replays that same
//! document twice; nothing accumulates across documents.

use iri_rfc3987::Iri;
use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use quick_xml::{NsReader, XmlVersion};
use rdf_structural_model::Triple;
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::copy::{PatternOverflow, PatternSurvey};
use crate::host::Host;
use crate::html::{HtmlTree, XmlProjection};
use crate::terms::resolve;
use crate::xml_reader::process;
use crate::{ByteLimit, Config, Error};

const XHTML: &str = "http://www.w3.org/1999/xhtml";

/// A document that can be read more than once.
pub(crate) trait Replay {
    fn replay(&self) -> impl AsyncRead + Unpin + '_;
}

impl Replay for [u8] {
    fn replay(&self) -> impl AsyncRead + Unpin + '_ {
        self
    }
}

impl Replay for HtmlTree {
    fn replay(&self) -> impl AsyncRead + Unpin + '_ {
        XmlProjection::new(self)
    }
}

/// Read at most `limit` bytes of one document.
pub(crate) async fn read_bounded<R, E>(source: R, limit: ByteLimit) -> Result<Vec<u8>, Error<E>>
where
    R: AsyncRead + Unpin,
{
    let mut bytes = Vec::new();
    source
        .take((limit.get() as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() > limit.get() {
        return Err(Error::InputLimit { limit: limit.get() });
    }
    Ok(bytes)
}

/// The `href` of the first XHTML `<base>` element, if any.
pub(crate) fn xhtml_base(bytes: &[u8]) -> Option<String> {
    let mut reader = NsReader::from_reader(bytes);
    let mut buffer = Vec::new();
    loop {
        match reader.read_resolved_event_into(&mut buffer).ok()? {
            (ResolveResult::Bound(namespace), Event::Start(element) | Event::Empty(element))
                if namespace.0 == XHTML && element.local_name().as_ref() == "base" =>
            {
                if let Some(href) = element.try_get_attribute("href").ok()? {
                    return Some(
                        href.normalized_value(XmlVersion::Explicit1_0)
                            .ok()?
                            .into_owned(),
                    );
                }
            }
            (_, Event::Eof) => return None,
            _ => {}
        }
        buffer.clear();
    }
}

/// Apply the host rules to one replayable document and await each triple.
pub(crate) async fn run<D, F, E>(
    document: &D,
    config: &Config,
    host: Host,
    pattern_budget: ByteLimit,
    sink: &mut F,
) -> Result<(), Error<E>>
where
    D: Replay + ?Sized,
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    if !host.copies_properties() {
        return process(document.replay(), config, host, sink).await;
    }
    let mut survey = PatternSurvey::new(pattern_budget.get());
    process(
        document.replay(),
        config,
        host,
        &mut async |triple: Triple| survey.observe(&triple),
    )
    .await
    .map_err(|error| error.flatten_sink(PatternOverflow::into_error))?;
    let mut expander = survey.into_expander();
    if expander.is_empty() {
        return process(document.replay(), config, host, sink).await;
    }
    process(
        document.replay(),
        config,
        host,
        &mut async |triple: Triple| match expander
            .route(triple)
            .map_err(PatternOverflow::into_error)?
        {
            Some(triple) => sink(triple).await.map_err(Error::Sink),
            None => Ok(()),
        },
    )
    .await
    .map_err(|error| error.flatten_sink(|inner| inner))?;
    for triple in expander.expansions() {
        sink(triple).await.map_err(Error::Sink)?;
    }
    Ok(())
}

/// The configuration of a document whose `<base>` names `base`.
pub(crate) fn based<E>(
    config: &Config,
    base: Option<&str>,
    max_bytes: ByteLimit,
) -> Result<Config, Error<E>> {
    let base = match base {
        // The base element sets the document base without its fragment.
        Some(reference) => {
            let mut base = resolve(reference, &config.base)?.as_str().to_owned();
            if let Some(fragment) = base.find('#') {
                base.truncate(fragment);
            }
            Iri::parse_owned(base).map_err(|_| Error::Syntax("invalid base element IRI"))?
        }
        None => config.base.clone(),
    };
    Ok(config.rebased(base, max_bytes))
}
