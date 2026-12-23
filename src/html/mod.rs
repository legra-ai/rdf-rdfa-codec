//! HTML+RDFa read from an incremental tokenizer and a lightweight element stack.

mod attribute_count;
mod attributes;
mod elements;
mod event;
mod event_queue;
mod events;
mod input;
mod markup;
mod names;
mod reader;
mod sink;
mod tokens;

pub use reader::HtmlReader;
