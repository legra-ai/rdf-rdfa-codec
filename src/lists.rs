use std::collections::{BTreeMap, btree_map::Entry};

use iri_rfc3987::Iri;
use rdf_structural_model::{BlankNodeId, Subject, Term, Triple};

use crate::budget::RETAINED_ENTRIES;
use crate::outbox::Outbox;
use crate::resource::Resource;
use crate::statement::{Object, Statement};
use crate::{Config, Error};

const FIRST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#first";
const REST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#rest";
const NIL: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#nil";

#[derive(Default)]
pub(super) struct List {
    nodes: Option<(BlankNodeId, BlankNodeId)>,
}

/// The list mappings of the open elements.
pub(super) type ListScopes = Vec<Option<BTreeMap<Iri<String>, List>>>;

/// An element either owns a fresh list map or uses an ancestor's map.
pub(super) struct Lists {
    scope: Option<Iri<String>>,
    limit: usize,
    scopes: ListScopes,
    entries: usize,
    next_cell: u64,
}

impl Lists {
    /// Lists in the emptied `scopes` of an earlier document.
    pub fn new(config: &Config, scopes: ListScopes) -> Self {
        Self {
            scope: config.blank_node_scope.clone(),
            limit: config.max_list_entries.get(),
            scopes,
            entries: 0,
            next_cell: 0,
        }
    }

    /// The emptied scopes, for another document.
    pub fn into_scopes(mut self) -> ListScopes {
        self.scopes.clear();
        self.scopes.shrink_to(RETAINED_ENTRIES);
        self.scopes
    }

    pub fn open(&mut self, owns_mapping: bool) {
        self.scopes.push(owns_mapping.then(BTreeMap::new));
    }

    pub fn ensure(&mut self, owner: usize, predicate: Iri<String>) -> Result<(), Error> {
        self.entry(owner, predicate).map(|_| ())
    }

    pub fn reserve(
        &mut self,
        owner: usize,
        predicate: Iri<String>,
        out: &mut Outbox,
    ) -> Result<BlankNodeId, Error> {
        let scope = self
            .scope
            .as_ref()
            .ok_or(Error::Unsupported("RDFa list requires a document scope"))?;
        let index = self.next_cell;
        self.next_cell = index
            .checked_add(1)
            .ok_or(Error::Syntax("exhausted RDFa list cell identities"))?;
        // Explicit blank CURIEs cannot contain a space. Other synthetic
        // RDFa identities use distinct prefixes in the same document scope.
        let cell = BlankNodeId::try_new(scope.clone(), format!("list cell {index}"))
            .expect("generated list label is nonempty");
        let list = self.entry(owner, predicate)?;
        if let Some((_, tail)) = &mut list.nodes {
            let previous = std::mem::replace(tail, cell.clone());
            out.push(Statement::resource(Triple::new(
                Subject::BlankNode(previous),
                rdf(REST),
                Term::BlankNode(cell.clone()),
            )))?;
        } else {
            list.nodes = Some((cell.clone(), cell.clone()));
        }
        Ok(cell)
    }

    pub fn append(
        &mut self,
        owner: usize,
        predicate: Iri<String>,
        value: Object,
        out: &mut Outbox,
    ) -> Result<(), Error> {
        let cell = self.reserve(owner, predicate, out)?;
        first(cell, value, out)
    }

    pub fn close(&mut self, subject: &Resource, out: &mut Outbox) -> Result<(), Error> {
        let Some(entries) = self.scopes.pop().expect("list scope matches XML element") else {
            return Ok(());
        };
        self.entries -= entries.len();
        for (predicate, list) in entries {
            let object = if let Some((head, tail)) = list.nodes {
                out.push(Statement::resource(Triple::new(
                    Subject::BlankNode(tail),
                    rdf(REST),
                    Term::Iri(rdf(NIL)),
                )))?;
                Term::BlankNode(head)
            } else {
                Term::Iri(rdf(NIL))
            };
            out.push(Statement::resource(Triple::new(
                subject.subject()?,
                predicate,
                object,
            )))?;
        }
        Ok(())
    }

    fn entry(&mut self, owner: usize, predicate: Iri<String>) -> Result<&mut List, Error> {
        let entries = self.scopes[owner]
            .as_mut()
            .expect("list owner remains open");
        match entries.entry(predicate) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                let limit = self.limit;
                if self.entries == limit {
                    return Err(Error::ListLimit { limit });
                }
                self.entries += 1;
                Ok(entry.insert(List::default()))
            }
        }
    }
}

pub(super) fn first(cell: BlankNodeId, value: Object, out: &mut Outbox) -> Result<(), Error> {
    out.push(value.of(Subject::BlankNode(cell), rdf(FIRST)))?;
    Ok(())
}

fn rdf(iri: &'static str) -> Iri<String> {
    Iri::parse(iri).expect("RDF vocabulary IRI is valid").into()
}
