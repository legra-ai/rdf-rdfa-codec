//! The bytes a statement holds.

use rdf_structural_model::{Literal, LiteralFacets, Subject, Term, Triple};

/// The size of a value for the limits, in bytes.
pub(crate) trait Weight {
    fn weight(&self) -> usize;
}

impl Weight for Subject {
    fn weight(&self) -> usize {
        match self {
            Self::Iri(iri) => iri.as_str().len(),
            Self::BlankNode(blank) => blank.label().len() + blank.scope().as_str().len(),
            Self::Extension(never) => match *never {},
        }
    }
}

impl Weight for Literal {
    fn weight(&self) -> usize {
        let metadata = self.metadata();
        let language = match metadata.facets() {
            LiteralFacets::None => 0,
            LiteralFacets::Language(language) | LiteralFacets::Directional { language, .. } => {
                language.as_str().len()
            }
        };
        self.lexical().len() + metadata.datatype().as_str().len() + language
    }
}

impl Weight for Triple {
    fn weight(&self) -> usize {
        let object = match self.object() {
            Term::Iri(iri) => iri.as_str().len(),
            Term::BlankNode(blank) => blank.label().len() + blank.scope().as_str().len(),
            Term::Literal(literal) => literal.weight(),
            _ => 0,
        };
        self.subject().weight() + self.predicate().as_str().len() + object
    }
}
