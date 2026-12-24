//! Whether a document wrote a literal's datatype.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_rdfa_codec::{ByteLimit, Config, DatatypeOrigin, HtmlReader, XhtmlReader, XmlReader};
use rdf_structural_model::Term;

const WRITTEN: DatatypeOrigin = DatatypeOrigin::Written;
const IMPLIED: DatatypeOrigin = DatatypeOrigin::Implied;

fn config() -> Config {
    let iri = |text: &str| Iri::parse_owned(text.to_owned()).unwrap();
    Config::new(
        iri("https://example.org/doc"),
        ByteLimit::new(NonZeroUsize::new(1 << 16).unwrap()),
        NonZeroUsize::new(32).unwrap(),
    )
    .with_blank_node_scope(iri("urn:scope"))
}

/// The literals of a document with the answer for each, and that a statement
/// without a literal has none.
macro_rules! literals {
    ($reader:ident, $text:expr) => {{
        let mut reader = $reader::new($text.as_bytes(), &config());
        let mut found = Vec::new();
        while let Some(triple) = reader.next().await.unwrap() {
            match triple.object() {
                Term::Literal(literal) => found.push((
                    literal.lexical().to_owned(),
                    reader.datatype_origin().expect("a literal has an answer"),
                )),
                _ => assert_eq!(reader.datatype_origin(), None),
            }
        }
        assert_eq!(reader.datatype_origin(), None);
        found
    }};
}

fn expected(literals: &[(&str, DatatypeOrigin)]) -> Vec<(String, DatatypeOrigin)> {
    literals
        .iter()
        .map(|(text, origin)| ((*text).to_owned(), *origin))
        .collect()
}

#[tokio::test]
async fn an_attribute_writes_the_datatype() {
    let xml = r#"<doc xmlns:x="urn:x" prefix="ex: urn:ex:" about="urn:s" typeof="ex:C">
        <e property="ex:p" content="a"/>
        <e property="ex:p" content="b" datatype="xsd:string"/>
        <e property="ex:p" datatype="xsd:string">c</e>
        <e property="ex:p" datatype="">d</e>
        <e property="ex:p" xml:lang="en">e</e>
        <e property="ex:p" content="1" datatype="xsd:integer"/>
        <e property="ex:p" datatype="rdf:XMLLiteral"><x:i/></e>
        <e property="ex:p" resource="urn:o"/>
    </doc>"#;
    let xml_literal = r#"<x:i xmlns:x="urn:x"></x:i>"#;
    assert_eq!(
        literals!(XmlReader, xml),
        expected(&[
            ("a", IMPLIED),
            ("b", WRITTEN),
            ("c", WRITTEN),
            ("d", IMPLIED),
            ("e", IMPLIED),
            ("1", WRITTEN),
            (xml_literal, WRITTEN),
        ])
    );
}

#[tokio::test]
async fn a_list_keeps_the_answer_of_each_member() {
    let xml = r#"<doc prefix="ex: urn:ex:" about="urn:s">
        <e property="ex:p" inlist="" content="a"/>
        <e property="ex:p" inlist="" content="b" datatype="xsd:string"/>
        <e property="ex:p" inlist="" datatype="xsd:string">c</e>
        <e property="ex:p" inlist="">d</e>
    </doc>"#;
    assert_eq!(
        literals!(XmlReader, xml),
        expected(&[
            ("a", IMPLIED),
            ("b", WRITTEN),
            ("c", WRITTEN),
            ("d", IMPLIED)
        ])
    );
}

const PAGE: &str = r##"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title></head>
<body prefix="ex: urn:ex:">
<div about="urn:s">
<time property="ex:p" datetime="2012-03-18">x</time>
<time property="ex:p">2012-03-19</time>
<time property="ex:p" datetime="2012-03-20" datatype="xsd:date">x</time>
</div>
<div about="urn:t"><link property="rdfa:copy" href="#pattern"/></div>
<div resource="#pattern" typeof="rdfa:Pattern"><i property="ex:q">m</i><i property="ex:q" datatype="xsd:string">n</i></div>
</body></html>"##;

#[tokio::test]
async fn html_implies_the_type_of_a_time_and_copies_keep_the_answer() {
    let expected = expected(&[
        ("2012-03-18", IMPLIED),
        ("2012-03-19", IMPLIED),
        ("2012-03-20", WRITTEN),
        ("m", IMPLIED),
        ("n", WRITTEN),
    ]);
    assert_eq!(literals!(HtmlReader, PAGE), expected);
    assert_eq!(literals!(XhtmlReader, PAGE), expected);
}
