use std::collections::{BTreeMap, btree_map::Entry};

use iri_rfc3987::Iri;
use rdf_structural_model::{BlankNodeId, Subject, Term, Triple};

use crate::{Config, Error};

const FIRST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#first";
const REST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#rest";
const NIL: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#nil";

#[derive(Default)]
struct List {
    nodes: Option<(BlankNodeId, BlankNodeId)>,
}

/// An element either owns a fresh list map or uses an ancestor's map.
pub(super) struct Lists<'a> {
    config: &'a Config,
    scopes: Vec<Option<BTreeMap<Iri<String>, List>>>,
    entries: usize,
    next_cell: u64,
}

impl<'a> Lists<'a> {
    pub fn new(config: &'a Config) -> Self {
        Self {
            config,
            scopes: Vec::new(),
            entries: 0,
            next_cell: 0,
        }
    }

    pub fn open(&mut self, owns_mapping: bool) {
        self.scopes.push(owns_mapping.then(BTreeMap::new));
    }

    pub fn ensure<E>(&mut self, owner: usize, predicate: Iri<String>) -> Result<(), Error<E>> {
        self.entry(owner, predicate).map(|_| ())
    }

    pub async fn reserve<F, E>(
        &mut self,
        owner: usize,
        predicate: Iri<String>,
        sink: &mut F,
    ) -> Result<BlankNodeId, Error<E>>
    where
        F: AsyncFnMut(Triple) -> Result<(), E>,
    {
        let scope = self
            .config
            .blank_node_scope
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
            sink(Triple::new(
                Subject::BlankNode(previous),
                rdf(REST),
                Term::BlankNode(cell.clone()),
            ))
            .await
            .map_err(Error::Sink)?;
        } else {
            list.nodes = Some((cell.clone(), cell.clone()));
        }
        Ok(cell)
    }

    pub async fn append<F, E>(
        &mut self,
        owner: usize,
        predicate: Iri<String>,
        value: Term,
        sink: &mut F,
    ) -> Result<(), Error<E>>
    where
        F: AsyncFnMut(Triple) -> Result<(), E>,
    {
        let cell = self.reserve(owner, predicate, sink).await?;
        first(cell, value, sink).await
    }

    pub async fn close<F, E>(&mut self, subject: &Subject, sink: &mut F) -> Result<(), Error<E>>
    where
        F: AsyncFnMut(Triple) -> Result<(), E>,
    {
        let Some(entries) = self.scopes.pop().expect("list scope matches XML element") else {
            return Ok(());
        };
        self.entries -= entries.len();
        for (predicate, list) in entries {
            let object = if let Some((head, tail)) = list.nodes {
                sink(Triple::new(
                    Subject::BlankNode(tail),
                    rdf(REST),
                    Term::Iri(rdf(NIL)),
                ))
                .await
                .map_err(Error::Sink)?;
                Term::BlankNode(head)
            } else {
                Term::Iri(rdf(NIL))
            };
            sink(Triple::new(subject.clone(), predicate, object))
                .await
                .map_err(Error::Sink)?;
        }
        Ok(())
    }

    fn entry<E>(&mut self, owner: usize, predicate: Iri<String>) -> Result<&mut List, Error<E>> {
        let entries = self.scopes[owner]
            .as_mut()
            .expect("list owner remains open");
        match entries.entry(predicate) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                let limit = self.config.max_list_entries.get();
                if self.entries == limit {
                    return Err(Error::ListLimit { limit });
                }
                self.entries += 1;
                Ok(entry.insert(List::default()))
            }
        }
    }
}

pub(super) async fn first<F, E>(
    cell: BlankNodeId,
    value: Term,
    sink: &mut F,
) -> Result<(), Error<E>>
where
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    sink(Triple::new(Subject::BlankNode(cell), rdf(FIRST), value))
        .await
        .map_err(Error::Sink)
}

fn rdf(iri: &'static str) -> Iri<String> {
    Iri::parse(iri).expect("RDF vocabulary IRI is valid").into()
}
