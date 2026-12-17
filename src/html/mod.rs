//! HTML+RDFa read from an incremental tokenizer and a lightweight element stack.

mod attributes;
mod elements;
mod event;
mod events;
mod markup;
mod names;
mod reader;
mod sink;
mod tokens;

pub use reader::HtmlReader;
