//! Statements and objects with what the reader knows beside their terms.

use iri_rfc3987::Iri;
use rdf_structural_model::{DatatypeOrigin, Literal, Subject, Term, Triple};

use crate::Error;
use crate::terms::resource_term;
use crate::weight::Weight;

/// The object of a statement to come.
#[derive(Clone)]
pub(crate) struct Object {
    pub(crate) term: Term,
    /// How a literal got its datatype; `None` for a resource.
    pub(crate) datatype: Option<DatatypeOrigin>,
}

impl From<Subject> for Object {
    fn from(resource: Subject) -> Self {
        Self {
            term: resource_term(resource),
            datatype: None,
        }
    }
}

impl Object {
    /// A literal whose datatype no attribute gave.
    pub(crate) const fn implied(literal: Literal) -> Self {
        Self {
            term: Term::Literal(literal),
            datatype: Some(DatatypeOrigin::Implied),
        }
    }

    pub(crate) fn typed(content: String, datatype: Datatype) -> Result<Self, Error> {
        let literal = Literal::typed(content, datatype.iri)
            .map_err(|_| Error::Syntax("invalid literal metadata"))?;
        Ok(Self {
            term: Term::Literal(literal),
            datatype: Some(datatype.origin),
        })
    }

    pub(crate) fn of(self, subject: Subject, predicate: Iri<String>) -> Statement {
        Statement {
            triple: Triple::new(subject, predicate, self.term),
            datatype: self.datatype,
        }
    }
}

/// The datatype of a literal to come.
pub(crate) struct Datatype {
    pub(crate) iri: Iri<String>,
    pub(crate) origin: DatatypeOrigin,
}

/// A statement on its way to the caller.
pub(crate) struct Statement {
    pub(crate) triple: Triple,
    /// How the object got its datatype, if it is a literal.
    pub(crate) datatype: Option<DatatypeOrigin>,
}

impl Statement {
    /// A statement about a resource, not a literal.
    pub(crate) fn resource(triple: Triple) -> Self {
        debug_assert!(!matches!(triple.object(), Term::Literal(_)));
        Self {
            triple,
            datatype: None,
        }
    }

    /// The same statement about `subject`.
    pub(crate) fn copied_to(&self, subject: Subject) -> Self {
        Self {
            triple: Triple::new(
                subject,
                self.triple.predicate().clone(),
                self.triple.object().clone(),
            ),
            datatype: self.datatype,
        }
    }
}

impl Weight for Statement {
    fn weight(&self) -> usize {
        self.triple.weight()
    }
}
