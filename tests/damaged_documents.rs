//! A document cut or damaged anywhere is read or refused, and never
//! differently because the source divides its bytes differently.

mod readers;

use readers::pieces::Pieces;
use readers::{AnyReader, Host, Outcome, config};

const SAMPLE: &str = "<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"en\" \
    prefix=\"a: http://a/\"><head><base href=\"http://b/\"/><title property=\"dc:title\">é &amp; x\
    </title><style>p &gt; b {}</style></head>\r\n<body vocab=\"http://v/\"><p about=\"[a:s]\" \
    typeof=\"T a:U\"><b property=\"x\" datatype=\"rdf:XMLLiteral\">a<i class='c'>b</i><!-- c --></b>\
    <i rel=\"a:r\" inlist=\"\"><b about=\"_:x\"></b><b resource=\"y\" property=\"p\" inlist=\"\"></b></i>\
    </p><div resource=\"#p\" typeof=\"rdfa:Pattern\"><i property=\"n\" content=\"&lt;\"></i></div>\
    <div typeof=\"D\"><link property=\"rdfa:copy\" href=\"#p\"/></div><time property=\"d\">2026-01-01</time>\
    <svg><g property=\"x\"/></svg></body></html>\n";

async fn check_every_division(host: Host, document: &[u8]) -> Outcome {
    let config = config("untrusted");
    let whole = AnyReader::outcome(host, Pieces::new(document, document.len()), &config).await;
    if let Some((error, position)) = &whole.1 {
        assert!(position.is_some(), "{error}");
    }
    for piece in [1, 5] {
        let divided = AnyReader::outcome(host, Pieces::new(document, piece), &config).await;
        let text = String::from_utf8_lossy(document);
        assert_eq!(divided.0, whole.0, "{host:?} {piece}: {text}");
        assert_eq!(
            format!("{:?}", divided.1),
            format!("{:?}", whole.1),
            "{host:?} {piece}: {text}"
        );
    }
    whole
}

#[tokio::test]
async fn a_document_cut_anywhere_is_read_or_refused() {
    let document = SAMPLE.as_bytes();
    let end = SAMPLE.trim_end().len();
    for host in Host::ALL {
        if host == Host::Xml {
            // XML+RDFa has no DOCTYPE.
            continue;
        }
        let (triples, failure) = check_every_division(host, document).await;
        assert!(failure.is_none(), "{host:?}: {failure:?}");
        assert!(triples.len() > 10);
        for cut in 0..end {
            let (_, failure) = check_every_division(host, &document[..cut]).await;
            assert!(
                host == Host::Html || failure.is_some(),
                "{host:?} cut at {cut}"
            );
        }
    }
}

#[tokio::test]
async fn damaged_documents_are_read_or_refused() {
    const INTERESTING: &[u8] = b"<>/&;\"'=:[]!?-#_\0\r\n \xff\xc3\xefpb";
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state % below as u64).unwrap()
    };
    for round in 0..4_000 {
        let host = Host::ALL[round % Host::ALL.len()];
        let start = if host == Host::Xml { 16 } else { 0 };
        let mut document = SAMPLE.as_bytes()[start..].to_vec();
        for _ in 0..=random(4) {
            let at = random(document.len());
            match random(4) {
                0 => document[at] = INTERESTING[random(INTERESTING.len())],
                1 => document.insert(at, INTERESTING[random(INTERESTING.len())]),
                2 => {
                    document.remove(at);
                }
                _ => {
                    let end = (at + random(80)).min(document.len());
                    let copy = document[at..end].to_vec();
                    let to = random(document.len());
                    document.splice(to..to, copy);
                }
            }
        }
        check_every_division(host, &document).await;
    }
}
