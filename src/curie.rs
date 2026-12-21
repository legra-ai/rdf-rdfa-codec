//! RDFa CURIE and safe-CURIE expansion through a scoped [`PrefixMap`].

use std::borrow::Cow;
use std::sync::Arc;

use iri_namespace::{
    ExpansionError, LocalNameError, NameSyntax, PrefixLabel, PrefixMap, RedeclarationPolicy,
};
use iri_rfc3987::{Iri, IriRef};

use crate::Error;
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

/// The prefix mappings in scope at an element: the inherited mappings
/// plus the element's own declarations, a later declaration winning.
#[derive(Clone, Debug)]
pub(crate) struct CurieScope {
    // bounded: one entry per prefix label declared in the document.
    declared: PrefixMap,
    /// The outermost mappings, which every declaration hides.
    initial: InitialContext,
}

impl CurieScope {
    /// The document scope: the RDFa initial context and the base of
    /// relative declarations.
    pub(crate) fn document(initial: InitialContext, base: Iri<String>) -> Self {
        let mut declared = PrefixMap::new(RedeclarationPolicy::Replace);
        declared.set_base(Some(base));
        Self { declared, initial }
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
        let mut scope = self.clone();
        for (label, namespace) in declarations {
            scope
                .declared
                .declare(label, namespace)
                .expect("the Replace policy accepts every declaration");
        }
        scope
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
        let declared = (!self.declared.is_empty())
            .then(|| self.expand_declared(text, syntax, base))
            .filter(|result| !matches!(result, Err(ExpansionError::UnknownPrefix { .. })));
        let expanded =
            declared.unwrap_or_else(|| self.initial.0.expand_prefixed_name(text, syntax));
        match expanded {
            Ok(iri) => Ok(Some(iri)),
            Err(
                ExpansionError::MissingColon
                | ExpansionError::UnknownPrefix { .. }
                | ExpansionError::InvalidLocalName(LocalNameError::AmbiguousWithIri { .. }),
            ) => Ok(None),
            Err(_) => Err(Error::Syntax("invalid CURIE")),
        }
    }

    /// Expand `text` through the mappings the document declares.
    fn expand_declared(
        &self,
        text: &str,
        syntax: NameSyntax,
        base: &Iri<String>,
    ) -> Result<Iri<String>, ExpansionError> {
        let map = if self.declared.base() == Some(base) {
            Cow::Borrowed(&self.declared)
        } else {
            let mut map = self.declared.clone();
            map.set_base(Some(base.clone()));
            Cow::Owned(map)
        };
        map.expand_prefixed_name(text, syntax)
    }
}
