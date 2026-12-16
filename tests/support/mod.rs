//! Helpers shared by the pinned W3C RDFa suite harnesses.

use oxigraph::model::{BlankNode, GraphName, Literal, NamedNode, Quad, Term};
use oxigraph::sparql::{QueryResults, SparqlEvaluator};
use oxigraph::store::Store;
use rdf_structural_model::{LiteralFacets, Subject, Term as RdfTerm, Triple};

pub fn evaluate(store: &Store, query: &str, base: &str) -> QueryResults<'static> {
    SparqlEvaluator::new()
        .with_base_iri(base)
        .unwrap()
        .parse_query(query)
        .unwrap_or_else(|error| panic!("query for {base}: {error}"))
        .on_store(store)
        .execute()
        .unwrap()
}

pub fn insert(store: &Store, triple: &Triple) {
    let blank = |label: &str| {
        BlankNode::new(format!(
            "b{}",
            label
                .bytes()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        ))
        .unwrap()
    };
    let named = |iri: &str| NamedNode::new(iri).unwrap();
    let subject = match triple.subject() {
        Subject::Iri(iri) => named(iri.as_str()).into(),
        Subject::BlankNode(id) => blank(id.label()).into(),
        Subject::Extension(never) => match *never {},
    };
    let object = match triple.object() {
        RdfTerm::Iri(iri) => Term::from(named(iri.as_str())),
        RdfTerm::BlankNode(id) => Term::from(blank(id.label())),
        RdfTerm::Literal(literal) => Term::from(match literal.metadata().facets() {
            LiteralFacets::None => Literal::new_typed_literal(
                literal.lexical(),
                named(literal.metadata().datatype().as_str()),
            ),
            LiteralFacets::Language(language) => {
                Literal::new_language_tagged_literal(literal.lexical(), language.as_str()).unwrap()
            }
            LiteralFacets::Directional { .. } => panic!("unexpected directional RDFa literal"),
        }),
        RdfTerm::Triple(_) => panic!("unexpected RDFa triple term"),
        RdfTerm::Extension(never) => match *never {},
    };
    store
        .insert(&Quad {
            subject,
            predicate: named(triple.predicate().as_str()),
            object,
            graph_name: GraphName::DefaultGraph,
        })
        .unwrap();
}
