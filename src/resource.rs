//! The resources that elements stand for.

use rdf_structural_model::Subject;

use crate::Error;
use crate::base::Base;
use crate::statement::Object;
use crate::weight::Weight;

/// A resource of the document.
///
/// Most elements stand for one, such as every link of a page, but few of
/// them make a statement about it. So a relative reference without a base is
/// kept until a statement needs its IRI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Resource {
    Known(Subject),
    /// A relative reference that no base resolves.
    Relative(Box<str>),
}

impl Resource {
    /// What `reference` stands for with `base`.
    pub(crate) fn resolve(reference: &str, base: &Base) -> Result<Self, Error> {
        match base.resolve(reference) {
            Ok(iri) => Ok(Self::Known(Subject::Iri(iri))),
            Err(Error::RelativeIri { reference }) => Ok(Self::Relative(reference)),
            Err(error) => Err(error),
        }
    }

    /// The term for a statement about it.
    pub(crate) fn subject(&self) -> Result<Subject, Error> {
        match self {
            Self::Known(subject) => Ok(subject.clone()),
            Self::Relative(reference) => Err(Error::RelativeIri {
                reference: reference.clone(),
            }),
        }
    }

    /// The term for a statement that refers to it.
    pub(crate) fn object(&self) -> Result<Object, Error> {
        self.subject().map(Object::from)
    }
}

impl Weight for Resource {
    fn weight(&self) -> usize {
        match self {
            Self::Known(subject) => subject.weight(),
            Self::Relative(reference) => reference.len(),
        }
    }
}
