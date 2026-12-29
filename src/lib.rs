//! Bounded asynchronous pull extraction of RDFa statements from XML and HTML.

mod attributes;
mod base;
mod budget;
mod buffers;
mod config;
mod copy;
mod curie;
mod datetime;
mod declared;
mod document;
mod document_type;
mod emit;
mod error;
mod expansion;
mod extraction;
#[cfg(feature = "format")]
mod format;
mod frame;
mod head;
mod host;
mod html;
mod initial_context;
mod input;
mod json_ld_scripts;
mod lists;
mod open;
mod outbox;
mod page_node;
mod processor;
mod resource;
mod start;
mod statement;
mod terms;
mod weight;
mod xhtml_reader;
mod xml_reader;

pub use buffers::ReaderBuffers;
pub use config::{ByteLimit, Config};
pub use error::Error;
#[cfg(feature = "format")]
pub use format::{RdfaFormat, RdfaTriples};
pub use html::HtmlReader;
pub use json_ld_scripts::JsonLdScripts;
pub use memory_budget::reader::{MemoryBudget, MemoryBudgetError};
pub use rdf_structural_model::{DatatypeOrigin, DocumentPosition};
pub use xhtml_reader::{Xhtml1Reader, XhtmlReader};
pub use xml_input::{CharacterEncoding, EncodingError};
pub use xml_reader::XmlReader;
