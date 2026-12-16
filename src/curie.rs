//! RDFa CURIE and safe-CURIE expansion through a scoped [`PrefixMap`].

use std::borrow::Cow;

use iri_namespace::{
    ExpansionError, LocalNameError, NameSyntax, PrefixLabel, PrefixMap, RedeclarationPolicy,
};
use iri_rfc3987::{Iri, IriRef};

use crate::Error;
use crate::frame::Frame;

/// The prefix mappings in scope at an element: the inherited mappings
/// plus the element's own declarations, a later declaration winning.
#[derive(Clone, Debug)]
pub(crate) struct CurieScope(PrefixMap);

impl CurieScope {
    /// The document scope: the RDFa initial context and its base.
    pub(crate) fn document(
        prefixes: impl IntoIterator<Item = (&'static str, &'static str)>,
        base: Iri<String>,
    ) -> Self {
        let mut map = PrefixMap::new(RedeclarationPolicy::Replace);
        for (label, namespace) in prefixes {
            let label =
                PrefixLabel::try_new(label.to_owned()).expect("initial context labels are NCNames");
            let namespace = Iri::parse_owned(namespace.to_owned())
                .expect("initial context namespaces are IRIs");
            map.declare(label, namespace)
                .expect("the Replace policy accepts every declaration");
        }
        map.set_base(Some(base));
        Self(map)
    }

    /// The innermost scope among `frames`, ordered innermost first.
    pub(crate) fn innermost<'f>(mut frames: impl Iterator<Item = &'f Frame>) -> &'f Self {
        frames
            .find_map(|frame| frame.curie_scope.as_ref())
            .expect("the document frame holds the initial context")
    }

    /// This scope extended with an element's declarations. Labels are
    /// lower-cased NCNames other than `_`; namespaces may be relative.
    pub(crate) fn declare(
        &self,
        declarations: impl IntoIterator<Item = (PrefixLabel<String>, IriRef<String>)>,
    ) -> Self {
        // bounded: one entry per prefix label declared in the document.
        let mut map = self.0.clone();
        for (label, namespace) in declarations {
            map.declare(label, namespace)
                .expect("the Replace policy accepts every declaration");
        }
        Self(map)
    }

    /// Expand `text` as a CURIE (`NameSyntax::Rdfa`) or a bracketed safe
    /// CURIE (`NameSyntax::RdfaSafeCurie`), joining relative bindings and
    /// resolving against `base`. `Ok(None)` when `text` is not a CURIE:
    /// no colon, an unbound prefix, or a `//` reference.
    pub(crate) fn expand(
        &self,
        text: &str,
        syntax: NameSyntax,
        base: &Iri<String>,
    ) -> Result<Option<Iri<String>>, Error> {
        let map = if self.0.base() == Some(base) {
            Cow::Borrowed(&self.0)
        } else {
            // bounded: one entry per prefix label declared in the document.
            let mut map = self.0.clone();
            map.set_base(Some(base.clone()));
            Cow::Owned(map)
        };
        match map.expand_prefixed_name(text, syntax) {
            Ok(iri) => Ok(Some(iri)),
            Err(
                ExpansionError::MissingColon
                | ExpansionError::UnknownPrefix { .. }
                | ExpansionError::InvalidLocalName(LocalNameError::AmbiguousWithIri { .. }),
            ) => Ok(None),
            Err(_) => Err(Error::Syntax("invalid CURIE")),
        }
    }
}
