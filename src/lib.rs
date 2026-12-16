//! Bounded asynchronous extraction of RDFa statements from XML and HTML.

mod attributes;
mod config;
mod copy;
mod datetime;
mod document;
mod emit;
mod error;
mod frame;
mod host;
mod html;
mod initial_context;
mod lists;
mod processor;
mod start;
mod terms;
mod xhtml_reader;
mod xml_reader;

pub use config::{ByteLimit, Config, NodeLimit};
pub use error::Error;
pub use html::read_html;
pub use xhtml_reader::{read_xhtml, read_xhtml1};
pub use xml_reader::read_xml;
