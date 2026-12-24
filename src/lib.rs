//! Bounded asynchronous pull extraction of RDFa statements from XML and HTML.

mod attributes;
mod budget;
mod buffers;
mod config;
mod copy;
mod curie;
mod datetime;
mod document;
mod emit;
mod error;
mod expansion;
mod extraction;
mod frame;
mod head;
mod host;
mod html;
mod initial_context;
mod lists;
mod outbox;
mod processor;
mod start;
mod statement;
mod terms;
mod weight;
mod xhtml_reader;
mod xml_input;
mod xml_reader;

pub use buffers::ReaderBuffers;
pub use config::{ByteLimit, Config};
pub use error::Error;
pub use html::HtmlReader;
pub use memory_budget::reader::{MemoryBudget, MemoryBudgetError};
pub use rdf_structural_model::{DatatypeOrigin, DocumentPosition};
pub use xhtml_reader::{Xhtml1Reader, XhtmlReader};
pub use xml_reader::XmlReader;
