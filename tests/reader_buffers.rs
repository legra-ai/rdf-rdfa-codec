//! A reader in reused buffers reads exactly as a fresh one does.

mod readers;

use rdf_rdfa_codec::{Config, MemoryBudget, ReaderBuffers};
use readers::{AnyReader, Host, Reading, config};
use serde_json::Value;

/// Reads `first` and then `second` in the same buffers, for every pair of
/// hosts; `second` must read as in a fresh reader. Returns its readings.
async fn second_reads_as_fresh(first: &str, second: &str) -> Vec<Reading> {
    let (earlier, later) = (config("first"), config("second"));
    let mut readings = Vec::new();
    for one in Host::ALL {
        for two in Host::ALL {
            let new = ReaderBuffers::new();
            let (_, buffers) = AnyReader::read_in(one, first.as_bytes(), &earlier, new).await;
            let (reused, _) = AnyReader::read_in(two, second.as_bytes(), &later, buffers).await;
            let fresh = AnyReader::read(two, second.as_bytes(), &later).await;
            assert_eq!(reused, fresh, "{one:?} then {two:?}: {first} then {second}");
            readings.push(reused);
        }
    }
    readings
}

fn document(root: &str, head: &str, body: &str) -> String {
    format!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml" {root}><head>{head}</head><body>{body}</body></html>"#
    )
}

#[tokio::test]
async fn prefixes_vocabulary_language_and_base_do_not_leak() {
    // `dc` is in the initial context; `ex` and the term `name` are not.
    let body = r#"<p about="a" typeof="ex:T"><b property="dc:title ex:p name">v</b></p>"#;
    let base = r#"<base href="https://based.example/x/"/>"#;
    let roots = [
        r#"prefix="ex: urn:one: dc: urn:dc:" xml:lang="nl" lang="nl""#,
        r#"prefix="ex: rel/""#,
        r#"vocab="http://schema.org/""#,
        r#"xmlns:ex="urn:xmlns:" vocab="""#,
        r#"xml:base="https://inner.example/""#,
        "",
    ];
    for first in roots {
        for second in roots {
            for (one, two) in [("", ""), (base, ""), ("", base)] {
                let first = document(first, one, body);
                let readings = second_reads_as_fresh(&first, &document(second, two, body)).await;
                for reading in readings {
                    assert_eq!(reading.end, "Ok(None)");
                    assert!(!format!("{:?}", reading.triples).contains("first"));
                }
            }
        }
    }
}

#[tokio::test]
async fn blank_nodes_lists_and_patterns_start_anew() {
    let blank = r#"<p about="_:x" rel="dc:relation" resource="_:y"></p><p rel="dc:relation"><b typeof="foaf:T"></b></p>"#;
    let list = r#"<p about="urn:s"><b property="dc:title" inlist="">1</b><b property="dc:title" inlist="">2</b></p>"#;
    let pattern = r##"<p resource="#q" typeof="rdfa:Pattern"><b property="dc:title">t</b></p><p about="urn:c"><link property="rdfa:copy" href="#q"/></p>"##;
    let copy = r##"<p about="urn:c"><link property="rdfa:copy" href="#q"/></p>"##;
    for first in [blank, list, pattern, copy] {
        for second in [blank, list, pattern, copy] {
            let first = document("", "", first);
            second_reads_as_fresh(&first, &document("", "", second)).await;
        }
    }
}

#[tokio::test]
async fn a_document_that_stopped_anywhere_leaves_nothing_behind() {
    let first = document(
        r#"prefix="ex: urn:one: dc: urn:dc:" vocab="urn:v:" xml:lang="nl" lang="nl""#,
        r#"<title property="ex:t">é</title><base href="https://based.example/"/>"#,
        concat!(
            r#"<!-- c --><p about="_:x" rel="ex:r"><b typeof="T" property="ex:p name">te&amp;xt</b></p>"#,
            r#"<p property="ex:x" datatype="rdf:XMLLiteral">a<i>b</i></p>"#,
            r#"<p about="s"><b property="ex:l" inlist="">1</b><b property="ex:l" inlist="">2</b></p>"#,
        ),
    );
    let second = document(
        r#"prefix="ex: urn:two:""#,
        "",
        concat!(
            r#"<p about="_:x" rel="ex:r"><b typeof="ex:T" property="ex:p dc:title">t</b></p>"#,
            r#"<p property="ex:x" datatype="rdf:XMLLiteral">a<i>b</i></p>"#,
            r#"<p about="s"><b property="ex:l" inlist="">1</b></p>"#,
        ),
    );
    let (earlier, later) = (config("first"), config("second"));
    for host in Host::ALL {
        let expected = AnyReader::read(host, second.as_bytes(), &later).await;
        assert_eq!(expected.end, "Ok(None)");
        for length in 0..=first.len() {
            // Cut off inside every construct, and abandoned after one pull.
            let cut = &first.as_bytes()[..length];
            let new = ReaderBuffers::new();
            let (_, failed) = AnyReader::read_in(host, cut, &earlier, new).await;
            let mut reader = AnyReader::with_buffers(host, cut, &earlier, ReaderBuffers::new());
            let _ = reader.next().await;
            for buffers in [failed, reader.into_buffers()] {
                let (reading, _) =
                    AnyReader::read_in(host, second.as_bytes(), &later, buffers).await;
                assert_eq!(reading, expected, "{host:?} after {length} bytes");
            }
        }
    }
}

#[tokio::test]
async fn buffers_move_between_budgets_and_hosts() {
    let long = "é".repeat(30_000);
    let body = format!(r#"<p about="urn:s" property="dc:title" content="{long}">{long}</p>"#);
    let deep = format!(
        "{}v{}",
        "<b property=\"dc:title\">".repeat(50),
        "</b>".repeat(50)
    );
    let mut buffers = ReaderBuffers::new();
    for bytes in [1 << 20, 512, 1 << 16, 8192] {
        let config: Config = config("one")
            .with_memory_budget(MemoryBudget::new(bytes))
            .unwrap();
        for host in Host::ALL {
            for body in [&body, &deep] {
                let document = document("", "", body);
                let fresh = AnyReader::read(host, document.as_bytes(), &config).await;
                let (reading, emptied) =
                    AnyReader::read_in(host, document.as_bytes(), &config, buffers).await;
                assert_eq!(reading, fresh, "{host:?} {bytes}");
                assert_eq!(reading.end, "Ok(None)");
                buffers = emptied;
            }
        }
    }
}

/// The markup of the pinned W3C fixtures. The suite renders each one into a
/// document per host language; here the markup is wrapped the same way for
/// all, since only the difference between two readers matters.
fn fixtures() -> Vec<String> {
    let mut documents = Vec::new();
    for lines in [
        include_str!("w3c/html-fixtures.jsonl"),
        include_str!("w3c/xml-fixtures.jsonl"),
        include_str!("w3c/inlist-fixtures.jsonl"),
    ] {
        for line in lines.lines() {
            let fixture: Value = serde_json::from_str(line).unwrap();
            let markup = fixture["markup"].as_str().unwrap();
            let (mut root, mut content) = (String::new(), markup);
            if let Some(head) = markup.find("<head")
                && let Ok(Value::Object(prefixes)) = serde_json::from_str(&markup[..head])
            {
                content = &markup[head..];
                for (prefix, iri) in prefixes {
                    root.push_str(&format!(r#" xmlns:{prefix}="{}""#, iri.as_str().unwrap()));
                }
            }
            documents.push(format!(
                r#"<html xmlns="http://www.w3.org/1999/xhtml"{root}>{content}</html>"#
            ));
        }
    }
    documents
}

#[tokio::test]
async fn one_set_of_buffers_reads_the_w3c_fixtures_as_fresh_readers_do() {
    let config = config("suite");
    let mut buffers = ReaderBuffers::new();
    let mut complete = 0;
    for document in fixtures() {
        for host in Host::ALL {
            let fresh = AnyReader::read(host, document.as_bytes(), &config).await;
            let (reading, emptied) =
                AnyReader::read_in(host, document.as_bytes(), &config, buffers).await;
            assert_eq!(reading, fresh, "{host:?} {document}");
            buffers = emptied;
            complete += usize::from(reading.end == "Ok(None)" && !reading.triples.is_empty());
        }
    }
    assert!(complete > 500, "only {complete} complete readings");
}
