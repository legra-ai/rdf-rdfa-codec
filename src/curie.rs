//! RDFa CURIE and safe-CURIE expansion through scoped [`PrefixMap`]s.

use std::sync::Arc;

use iri_namespace::{
    ExpansionError, LocalNameError, NameSyntax, PrefixLabel, PrefixMap, RedeclarationPolicy,
};
use iri_rfc3987::{Iri, IriRef};

use crate::Error;
use crate::base::Base;
use crate::frame::Frame;

/// The prefix mappings of the RDFa initial context. Every namespace is
/// absolute, so expansion through them never needs a base.
#[derive(Clone, Debug)]
pub(crate) struct InitialContext(Arc<PrefixMap>);

impl InitialContext {
    pub(crate) fn new(prefixes: impl IntoIterator<Item = (&'static str, &'static str)>) -> Self {
        let mut map = PrefixMap::new(RedeclarationPolicy::Replace);
        for (label, namespace) in prefixes {
            let label =
                PrefixLabel::try_new(label.to_owned()).expect("initial context labels are NCNames");
            let namespace = Iri::parse_owned(namespace.to_owned())
                .expect("initial context namespaces are IRIs");
            map.declare(label, namespace)
                .expect("the Replace policy accepts every declaration");
        }
        // The copy has no spare room, which this map keeps for as long as
        // buffers are reused.
        Self(Arc::new(map.clone()))
    }
}

/// The prefix mappings one element declares. They hide those of the
/// elements around it, and all of them hide the initial context.
#[derive(Debug)]
pub(crate) struct CurieScope {
    // bounded: capped by the prefix limit over all open elements.
    declared: PrefixMap,
    /// The declarations of this element and those around it.
    in_scope: usize,
}

impl Frame {
    /// The mappings of this element that bind `prefix`. Those of the
    /// document frame come last and need no check.
    fn prefix_map(&self, prefix: &str, syntax: NameSyntax) -> Option<&PrefixMap> {
        match &self.curie_scope {
            Some(scope) if scope.declared.get_in(prefix, syntax).is_some() => Some(&scope.declared),
            _ => self.initial.as_ref().map(|initial| &*initial.0),
        }
    }
}

impl CurieScope {
    /// The prefix declarations in scope of `frames`, ordered innermost first.
    fn in_scope<'f>(mut frames: impl Iterator<Item = &'f Frame>) -> usize {
        frames
            .find_map(|frame| frame.curie_scope.as_ref())
            .map_or(0, |scope| scope.in_scope)
    }

    /// The scope of an element inside `parents`, ordered innermost first.
    /// Labels are lower-cased NCNames other than `_`; namespaces may be
    /// relative. `None` when the element declares nothing.
    pub(crate) fn declare<'f>(
        parents: impl Iterator<Item = &'f Frame>,
        declarations: Vec<(PrefixLabel<String>, IriRef<String>)>,
        limit: usize,
    ) -> Result<Option<Self>, Error> {
        if declarations.is_empty() {
            return Ok(None);
        }
        let outer = Self::in_scope(parents);
        let mut declared = PrefixMap::new(RedeclarationPolicy::Replace);
        for (label, namespace) in declarations {
            declared
                .declare(label, namespace)
                .expect("the Replace policy accepts every declaration");
            if outer + declared.len() > limit {
                return Err(Error::PrefixLimit { limit });
            }
        }
        Ok(Some(Self {
            in_scope: outer + declared.len(),
            declared,
        }))
    }

    /// Expand `text` as a CURIE (`NameSyntax::Rdfa`) or a bracketed safe
    /// CURIE (`NameSyntax::RdfaSafeCurie`) through the scopes of `frames`,
    /// ordered innermost first, up to the initial context in the document
    /// frame. Relative bindings are joined and resolved against `base`. `Ok(None)` when `text` is not
    /// a CURIE: no colon, an unbound prefix, or a `//` reference.
    pub(crate) fn expand<'f>(
        mut frames: impl Iterator<Item = &'f Frame>,
        text: &str,
        syntax: NameSyntax,
        base: &Base,
    ) -> Result<Option<Iri<String>>, Error> {
        let Some((prefix, _)) = text.trim_start_matches('[').split_once(':') else {
            return Ok(None);
        };
        let Some(map) = frames.find_map(|frame| frame.prefix_map(prefix, syntax)) else {
            return Ok(None);
        };
        match map.expand_prefixed_name(text, syntax) {
            Ok(iri) => Ok(Some(iri)),
            Err(
                ExpansionError::MissingColon
                | ExpansionError::UnknownPrefix { .. }
                | ExpansionError::InvalidLocalName(LocalNameError::AmbiguousWithIri { .. }),
            ) => Ok(None),
            // The maps have no base, so a relative binding ends here.
            Err(ExpansionError::InvalidIri { text }) => match base.resolve(&text) {
                Ok(iri) => Ok(Some(iri)),
                Err(error @ Error::RelativeIri { .. }) => Err(error),
                Err(_) => Err(Error::Syntax("invalid CURIE")),
            },
            Err(_) => Err(Error::Syntax("invalid CURIE")),
        }
    }
}
