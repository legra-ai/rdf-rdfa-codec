//! Where the readers say that a document could not be read.

mod readers;

use rdf_rdfa_codec::{Config, DocumentPosition, Error, MemoryBudget};
use readers::pieces::Pieces;
use readers::{AnyReader, Host, config, limited};

const OPEN: &str = "<html xmlns=\"http://www.w3.org/1999/xhtml\"\r\n lang=\"en\">\n";
const XML_HOSTS: [Host; 3] = [Host::Xml, Host::Xhtml, Host::Xhtml1];

/// Checks that `marked` fails at its `§`, however it is delivered.
async fn fails_at_mark(host: Host, marked: &[u8], config: &Config) -> String {
    let mark = "§".as_bytes();
    let at = marked
        .windows(mark.len())
        .position(|bytes| bytes == mark)
        .unwrap();
    let document = [&marked[..at], &marked[at + mark.len()..]].concat();
    let expected = DocumentPosition::START.after(&marked[..at]);
    let mut outcomes = Vec::new();
    for budget in [512, 1 << 16] {
        for piece in [1, 2, 7, document.len().max(1)] {
            let config = config
                .clone()
                .with_memory_budget(MemoryBudget::new(budget))
                .unwrap();
            let source = Pieces::new(&document, piece);
            let (triples, end) = AnyReader::outcome(host, source, &config).await;
            let text = String::from_utf8_lossy(marked);
            let (error, position) = end.unwrap_or_else(|| panic!("{host:?} read {text}"));
            assert_eq!(
                position,
                Some(expected),
                "{host:?} {piece}: {error}: {text}"
            );
            outcomes.push((triples, error.to_string()));
        }
    }
    outcomes.dedup();
    assert_eq!(outcomes.len(), 1, "{outcomes:?}");
    outcomes.remove(0).1
}

#[tokio::test]
async fn an_xml_error_has_the_place_of_its_event() {
    for host in XML_HOSTS {
        for marked in [
            "§",
            "§text",
            "\u{feff}§<p a=''",
            &format!("{OPEN}<p>\n§</q></html>"),
            &format!("{OPEN}<p>\n§<b a='1' a='2'/></p></html>"),
            &format!("{OPEN}\n§<p about='[x'/></html>"),
            &format!("{OPEN}<p>text§&none;</p></html>"),
            &format!("{OPEN}</html>\n§<html/>"),
            &format!("{OPEN}\n§<p prefix='a: urn:a#'"),
            &format!(
                "{OPEN}<p>
§"
            ),
        ] {
            fails_at_mark(host, marked.as_bytes(), &config("place")).await;
        }
    }
}

#[tokio::test]
async fn an_html_error_has_the_place_of_its_token() {
    for before in [
        "",
        "\u{feff}",
        "<!DOCTYPE html>\r\n",
        "<!DOCTYPE html>\r\n<!-- a\n < b -->",
        "text\r\n",
        "text\r",
        "a < b & c &lt; &notin; &unknown\n&#65;\n",
        "a <",
        "a <<",
        "&am",
        "&#x",
        "&#x3c",
        "\0\n\0",
        "<title>a <b> </tit </title >",
        "<script>if (a<b) { '<!-- <script> </script> -->' }\n</script>",
        "<style>\n\na<b</style>\n",
        "<p title='>\n\"'>é\n<br/>\n",
        "<svg><![CDATA[ <p> \n]]></svg>",
        "<!-->",
        "<?pi\n?>",
        "</p\n x='>'>",
    ] {
        let marked = format!("{before}§<p about='[x'>");
        fails_at_mark(Host::Html, marked.as_bytes(), &config("place")).await;
    }
    // Bytes that are not UTF-8 count as they are in the document.
    let marked = b"\n\xff\n\xe2\x82 \xf0\x9f\x92\n\xc3\xa9\xc2\xa7<p about='[x'>";
    fails_at_mark(Host::Html, marked, &config("place")).await;
}

#[tokio::test]
async fn an_html_error_in_text_has_the_place_of_the_run() {
    let xml = "<p property='dc:x' datatype='rdf:XMLLiteral'>";
    let marked = format!("<body>\n{xml}§a &lt; b\n\nc\u{1} d</p>");
    fails_at_mark(Host::Html, marked.as_bytes(), &config("place")).await;
    let marked = format!("<body>\n{xml}<i>a</i>§\n\u{1}</p>");
    fails_at_mark(Host::Html, marked.as_bytes(), &config("place")).await;
}

#[tokio::test]
async fn an_error_in_the_head_has_its_own_place() {
    for host in [Host::Html, Host::Xhtml, Host::Xhtml1] {
        let marked = format!("{OPEN}<head>\n<title>t</title>\n§<base href='a b'/></head></html>");
        fails_at_mark(host, marked.as_bytes(), &config("place")).await;
        // Read ahead, but refused before the base is.
        let marked =
            format!("{OPEN}<head>\n§<meta about='[x'/>\n<base href='http://b/'/></head></html>");
        fails_at_mark(host, marked.as_bytes(), &config("place")).await;
    }
}

#[tokio::test]
async fn an_error_after_many_blocks_has_the_right_line() {
    let members = "<p about=\"é\">\n<b property='dc:x'>a\r\n&amp;</b>\r\n</p>\n".repeat(700);
    for host in Host::ALL {
        let marked = format!("{OPEN}<body>{members}\n§<p about='[x'/>");
        fails_at_mark(host, marked.as_bytes(), &config("place")).await;
    }
}

#[tokio::test]
async fn the_input_limit_has_the_place_of_the_unfinished_event() {
    let body = "<body><p property='dc:x' content='c'/>\n";
    for host in Host::ALL {
        let marked = format!("{OPEN}{body}§<p title='abc'/></body></html>");
        let limit = marked.find("abc").unwrap();
        let error = fails_at_mark(host, marked.as_bytes(), &limited("place", limit)).await;
        assert_eq!(error, Error::InputLimit { limit }.to_string());
        // The statement before the limit was given; exactly the limit is read.
        let document = marked.replace('§', "");
        let source = Pieces::new(document.as_bytes(), document.len());
        let (triples, _) = AnyReader::outcome(host, source, &limited("place", limit)).await;
        assert_eq!(triples.len(), 1, "{host:?}");
        let source = Pieces::new(document.as_bytes(), document.len());
        let (_, end) = AnyReader::outcome(host, source, &limited("place", document.len())).await;
        assert!(end.is_none(), "{host:?}");
    }
}

#[tokio::test]
async fn a_failure_of_the_source_has_no_place() {
    for host in Host::ALL {
        for document in ["", "<html", OPEN, &format!("{OPEN}<head><title>t</title>")] {
            let source = Pieces::new(document.as_bytes(), 9).failing();
            let (_, end) = AnyReader::outcome(host, source, &config("place")).await;
            let (error, position) = end.unwrap();
            assert!(matches!(error, Error::Io(_)), "{host:?}: {error}");
            assert_eq!(position, None);
        }
    }
}
