//! JSON-LD in a document is counted, not read.

mod readers;

use rdf_rdfa_codec::{JsonLdScripts, ReaderBuffers};
use readers::{AnyReader, Host, config};

fn page(head: &str, body: &str) -> String {
    format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\">\n<head><title>t</title>{head}</head>\n\
         <body>{body}</body></html>"
    )
}

/// The scripts of the whole document, and its number of statements.
async fn scripts(host: Host, document: &str) -> (JsonLdScripts, usize) {
    let config = config("scripts");
    let mut reader =
        AnyReader::with_buffers(host, document.as_bytes(), &config, ReaderBuffers::new());
    let mut statements = 0;
    while reader.next().await.unwrap().is_some() {
        statements += 1;
    }
    (reader.json_ld_scripts(), statements)
}

#[tokio::test]
async fn every_script_is_counted_and_the_first_one_located() {
    let script = "<script type=\"application/ld+json\">{\"@id\": \"urn:a\"}</script>";
    let document = page(
        script,
        "<p property=\"schema:name\">n</p>\
         <div><script type=\" Application/LD+JSON; profile=x \">[]</script></div>",
    );
    for host in Host::ALL {
        let (found, statements) = scripts(host, &document).await;
        assert_eq!((found.count(), statements), (2, 1), "{host:?}");
        let first = found.first().unwrap();
        assert_eq!(
            usize::try_from(first.byte_offset()).unwrap(),
            document.find("<script").unwrap(),
            "{host:?}"
        );
        assert_eq!(first.line().get(), 2, "{host:?}");
    }
}

#[tokio::test]
async fn other_elements_and_media_types_do_not_count() {
    let document = page(
        "<script>x</script><script type=\"text/javascript\">x</script>\
         <script type=\"application/json\">1</script>\
         <link type=\"application/ld+json\" href=\"d\"/>",
        "<script type=\"application/ld+json-seq\">x</script>\
         <svg xmlns=\"http://www.w3.org/2000/svg\">\
         <script type=\"application/ld+json\">x</script></svg>",
    );
    for host in Host::ALL {
        let (found, _) = scripts(host, &document).await;
        assert_eq!(found, JsonLdScripts::default(), "{host:?}");
        assert_eq!(found.first(), None);
    }
}
