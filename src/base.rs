//! What relative IRI references resolve against.

use iri_rfc3987::{Iri, IriRef};

use crate::Error;
use crate::terms::check_declared;

/// A base IRI, or that nobody told it.
#[derive(Clone, Debug)]
pub(crate) enum Base {
    Known(Iri<String>),
    Unknown,
}

impl Base {
    /// Stands in for an unknown base: an IRI with a scheme resolves to the
    /// same IRI against every base.
    const ANY: &str = "http://any.invalid/";

    /// The base itself, which a statement about the document needs.
    pub(crate) fn iri(&self) -> Result<Iri<String>, Error> {
        match self {
            Self::Known(base) => Ok(base.clone()),
            Self::Unknown => self.resolve(""),
        }
    }

    /// The IRI that `reference` stands for.
    pub(crate) fn resolve(&self, reference: &str) -> Result<Iri<String>, Error> {
        let parsed =
            IriRef::parse(reference).map_err(|_| Error::Syntax("invalid IRI reference"))?;
        let resolved = match self {
            Self::Known(base) => parsed.resolve_against(base),
            Self::Unknown if parsed.has_scheme() => {
                parsed.resolve_against(&Iri::parse(Self::ANY).expect("the stand-in is an IRI"))
            }
            Self::Unknown => {
                return Err(Error::RelativeIri {
                    reference: reference.into(),
                });
            }
        };
        resolved.map_err(|_| Error::Syntax("invalid relative IRI"))
    }

    /// As [`Self::resolve`], for an IRI that the document declares for later
    /// use.
    pub(crate) fn resolve_declared(&self, reference: &str) -> Result<Iri<String>, Error> {
        check_declared(reference)?;
        let iri = self.resolve(reference)?;
        check_declared(iri.as_str())?;
        Ok(iri)
    }

    /// The base that `reference` sets inside this one. A relative reference
    /// leaves an unknown base unknown.
    pub(crate) fn join(&self, reference: &str) -> Result<Self, Error> {
        match self.resolve_declared(reference) {
            Ok(base) => Ok(Self::Known(base)),
            Err(Error::RelativeIri { .. }) => Ok(Self::Unknown),
            Err(error) => Err(error),
        }
    }

    /// This base without its fragment, as an HTML `<base>` sets it.
    pub(crate) fn without_fragment(self) -> Result<Self, Error> {
        let Self::Known(base) = self else {
            return Ok(self);
        };
        let mut base = base.into_string();
        if let Some(fragment) = base.find('#') {
            base.truncate(fragment);
        }
        Iri::parse_owned(base)
            .map(Self::Known)
            .map_err(|_| Error::Syntax("invalid base element IRI"))
    }
}
