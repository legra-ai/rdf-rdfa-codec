//! HTML+RDFa read from an incremental tokenizer and a lightweight element stack.

mod attribute_count;
mod attributes;
mod elements;
mod event;
mod event_queue;
mod events;
mod input;
mod label;
mod markup;
mod names;
mod prescan;
mod reader;
mod sink;
mod source;
mod start;
mod tokens;

pub use reader::HtmlReader;
