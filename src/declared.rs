//! The prefixes that a document declares, kept for the caller.

use std::collections::HashMap;
use std::num::NonZeroUsize;

use iri_namespace::PrefixLabel;
use iri_rfc3987::IriRef;

use crate::Error;

/// The first binding of every prefix, in document order.
pub(crate) struct DeclaredPrefixes {
    // bounded: labels and namespaces are capped by `limit` bytes.
    bindings: Vec<(PrefixLabel<String>, IriRef<String>)>,
    /// Where each label is in `bindings`.
    // bounded: one entry per binding, counted with it.
    places: HashMap<Box<str>, usize>,
    bytes: usize,
    limit: NonZeroUsize,
}

impl DeclaredPrefixes {
    /// What a binding costs beside its text.
    const ENTRY: usize =
        size_of::<(PrefixLabel<String>, IriRef<String>)>() + size_of::<(Box<str>, usize)>();

    pub(crate) fn new(limit: NonZeroUsize) -> Self {
        Self {
            bindings: Vec::new(),
            places: HashMap::new(),
            bytes: 0,
            limit,
        }
    }

    /// Keep the prefixes of one element that no earlier element declared.
    /// The last binding of a prefix counts for the element.
    pub(crate) fn record(
        &mut self,
        element: &[(PrefixLabel<String>, IriRef<String>)],
    ) -> Result<(), Error> {
        let earlier = self.bindings.len();
        for (label, namespace) in element {
            let text = label.as_str();
            match self.places.get(text) {
                Some(&place) if place < earlier => {}
                Some(&place) => {
                    self.charge(namespace.as_str().len())?;
                    self.bindings[place].1 = namespace.clone();
                }
                None => {
                    // The label is held twice.
                    self.charge(Self::ENTRY + 2 * text.len() + namespace.as_str().len())?;
                    self.places.insert(text.into(), self.bindings.len());
                    self.bindings.push((label.clone(), namespace.clone()));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&PrefixLabel<String>, &IriRef<String>)> {
        self.bindings
            .iter()
            .map(|(label, namespace)| (label, namespace))
    }

    fn charge(&mut self, bytes: usize) -> Result<(), Error> {
        self.bytes = self.bytes.saturating_add(bytes);
        if self.bytes > self.limit.get() {
            return Err(Error::DeclaredPrefixLimit {
                limit: self.limit.get(),
            });
        }
        Ok(())
    }
}
