//! Bounded asynchronous pull extraction of RDFa statements from XML and HTML.

mod attributes;
mod config;
mod copy;
mod curie;
mod datetime;
mod document;
mod emit;
mod error;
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
mod terms;
mod xhtml_reader;
mod xml_reader;

pub use config::{ByteLimit, Config, NodeLimit};
pub use error::Error;
pub use html::HtmlReader;
pub use xhtml_reader::{Xhtml1Reader, XhtmlReader};
pub use xml_reader::XmlReader;
