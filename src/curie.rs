//! RDFa CURIE expansion through the in-scope prefix mappings.

use iri_rfc3987::Iri;

use crate::Error;
use crate::frame::Frame;
use crate::terms::expanded_iri;

/// A CURIE `prefix:reference` whose prefix is not the blank-node prefix.
pub(crate) struct Curie<'a> {
    /// RDFa prefixes match case-insensitively, so the prefix is lower-cased.
    prefix: String,
    reference: &'a str,
}

impl<'a> Curie<'a> {
    /// Split `text` (without safe-CURIE brackets) into a CURIE. `None` when
    /// it has no colon or its reference is a network-path reference, so the
    /// token is an IRI rather than a CURIE. A reference may itself contain a
    /// colon (`ex:column:test`, RDFa test 0293).
    pub(crate) fn parse(text: &'a str) -> Option<Self> {
        let (prefix, reference) = text.split_once(':')?;
        (!reference.starts_with("//")).then(|| Self {
            prefix: prefix.to_lowercase(),
            reference,
        })
    }

    /// Expand against the frames, innermost first, ending with the
    /// document frame that carries the initial context. A scoped binding
    /// may be a relative IRI reference, resolved against `base` after
    /// concatenation. `Ok(None)` when no scope binds the prefix.
    pub(crate) fn expand<'f>(
        &self,
        mut frames: impl Iterator<Item = &'f Frame>,
        base: &Iri<String>,
    ) -> Result<Option<Iri<String>>, Error> {
        let namespace = frames.find_map(|frame| {
            frame.prefix_binding(&self.prefix).or_else(|| {
                frame
                    .initial_context
                    .as_ref()
                    .and_then(|context| context.namespace(&self.prefix))
            })
        });
        namespace
            .map(|namespace| expanded_iri(format!("{namespace}{}", self.reference), base))
            .transpose()
    }
}
