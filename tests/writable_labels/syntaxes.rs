//! Statements written with their labels in each RDF syntax, and read again.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_jsonld_codec::{JsonLdReader, JsonLdWriter, ReadOptions, WriteOptions};
use rdf_line_codec::{LineSyntax, LineWriter, RecordReader};
use rdf_structural_model::{DatasetItem, GraphName, Quad, Subject, Triple};
use rdf_turtle_codec::{RdfVersion, ReadLimits, Syntax, TurtleReader, TurtleWriter, WriterLimits};
use rdf_xml_codec::{RdfXmlReader, Writer};

const ROOM: NonZeroUsize = NonZeroUsize::new(1 << 16).unwrap();

/// The labels and statements of one scope.
pub struct Written {
    pub scope: Iri<String>,
    pub triples: Vec<Triple>,
}

impl Written {
    /// The statements in graphs named by their own blank subjects, so that a
    /// label is a graph name too.
    fn quads(&self) -> Vec<Quad> {
        Self::in_own_graphs(&self.triples)
    }

    fn in_own_graphs(triples: &[Triple]) -> Vec<Quad> {
        let graph = |triple: &Triple| match triple.subject() {
            Subject::BlankNode(blank) => GraphName::BlankNode(blank.clone()),
            _ => GraphName::Default,
        };
        let quad = |triple: &Triple| Quad::new(triple.clone(), graph(triple));
        triples.iter().map(quad).collect()
    }

    pub async fn n_triples(&self) -> Vec<Triple> {
        let version = rdf_line_codec::RdfVersion::V12;
        let mut writer = LineWriter::preserving_blank_node_labels(
            Vec::new(),
            version,
            ROOM,
            0,
            self.scope.clone(),
        );
        for triple in &self.triples {
            writer.stage_ntriple(triple).expect("N-Triples");
            writer.flush().await.unwrap();
        }
        let text = writer.into_inner().unwrap();
        let syntax = LineSyntax::new(self.scope.clone(), version, 0);
        let mut reader = RecordReader::new(&text[..], ROOM);
        let mut triples = Vec::new();
        while let Some(triple) = syntax.next_ntriple(&mut reader).await.unwrap() {
            triples.push(triple);
        }
        triples
    }

    pub async fn turtle(&self) -> Vec<Triple> {
        let quad = |triple: &Triple| Quad::new(triple.clone(), GraphName::Default);
        let quads = self.triples.iter().map(quad).collect();
        let read = self.turtle_items(Syntax::Turtle, quads).await;
        read.into_iter().map(|quad| quad.triple().clone()).collect()
    }

    /// The statements that TriG gives back, checked to be in the graph of
    /// their own subject. The reader may give other labels.
    pub async fn trig(&self) -> Vec<Triple> {
        let read = self.turtle_items(Syntax::TriG, self.quads()).await;
        let triples: Vec<Triple> = read.iter().map(|quad| quad.triple().clone()).collect();
        assert_eq!(read, Self::in_own_graphs(&triples));
        triples
    }

    async fn turtle_items(&self, syntax: Syntax, quads: Vec<Quad>) -> Vec<Quad> {
        let limits = WriterLimits {
            item_bytes: ROOM,
            prefixes: 0,
        };
        let mut text = Vec::new();
        let mut writer =
            TurtleWriter::with_limits(&mut text, self.scope.clone(), RdfVersion::V12, limits)
                .preserving_blank_node_labels();
        for quad in quads {
            let item = DatasetItem::Quad(quad);
            writer.write_dataset_item(&item).await.expect("Turtle");
        }
        writer.finish().await.unwrap();
        let limits = ReadLimits {
            token_bytes: ROOM,
            prefixes: 0,
        };
        let scope = self.scope.clone();
        let mut reader = TurtleReader::new(&text[..], syntax, RdfVersion::V12, scope, limits);
        let mut read = Vec::new();
        while let Some(item) = reader.next_item().await.unwrap() {
            // The other items only name the graph of the next statements.
            if let DatasetItem::Quad(quad) = item {
                read.push(quad);
            }
        }
        read
    }

    pub async fn rdf_xml(&self) -> Vec<Triple> {
        let mut writer =
            Writer::new(Vec::new(), ROOM).preserving_blank_node_labels(self.scope.clone());
        for triple in &self.triples {
            writer.write(triple).await.expect("RDF/XML");
        }
        let text = writer.finish().await.unwrap();
        let config = rdf_xml_codec::Config::without_base(self.scope.clone(), ROOM);
        let mut reader = RdfXmlReader::new(&text[..], config);
        let mut triples = Vec::new();
        while let Some(triple) = reader.next_triple().await.unwrap() {
            triples.push(triple);
        }
        triples
    }

    pub async fn json_ld(&self) -> Vec<Triple> {
        let options = WriteOptions {
            scope: self.scope.clone(),
            max_item_bytes: ROOM.get(),
            use_rdf_type: false,
            use_native_types: false,
            rdf_direction: None,
        };
        let mut writer = JsonLdWriter::new(Vec::new(), options).preserving_blank_node_labels();
        for quad in self.quads() {
            writer.write_quad(&quad).await.expect("JSON-LD");
        }
        let text = writer.finish().await.unwrap();
        let options = ReadOptions::new(self.scope.clone());
        let mut reader = JsonLdReader::new(&text[..], options).unwrap();
        let mut triples = Vec::new();
        while let Some(quad) = reader.next_quad().await.unwrap() {
            triples.push(quad.triple().clone());
        }
        triples
    }
}
