//! A byte order mark at the start of a document is not a part of it.

mod readers;

use readers::pieces::Pieces;
use readers::{AnyReader, Host, config};

const DOCUMENT: &str = "<html xmlns=\"http://www.w3.org/1999/xhtml\">\n<head><title>t</title></head>\n\
                        <body><p about=\"urn:s\" property=\"urn:p\">é</p></body></html>";

#[tokio::test]
async fn a_mark_at_the_start_is_skipped() {
    let config = config("mark");
    let marked = format!("\u{FEFF}{DOCUMENT}");
    for host in Host::ALL {
        let source = Pieces::new(DOCUMENT.as_bytes(), usize::MAX);
        let expected = AnyReader::read(host, source, &config).await;
        assert_eq!(expected.triples.len(), 1, "{host:?}: {}", expected.end);
        assert_eq!(expected.end, "Ok(None)", "{host:?}");
        for size in [1, 2, 3, 4, usize::MAX] {
            let source = Pieces::new(marked.as_bytes(), size).waiting();
            let seen = AnyReader::read(host, source, &config).await;
            assert_eq!(seen, expected, "{host:?}, reads of {size}");
        }
    }
}
