//! Fixed RDFa Core initial context, W3C 2020-05-09.
//! <https://www.w3.org/2011/rdfa-context/rdfa-1.1>

use crate::host::Host;

pub(super) fn prefix(value: &str) -> Option<&'static str> {
    match value.to_ascii_lowercase().as_str() {
        "as" => Some("https://www.w3.org/ns/activitystreams#"),
        "cc" => Some("http://creativecommons.org/ns#"),
        "csvw" => Some("http://www.w3.org/ns/csvw#"),
        "ctag" => Some("http://commontag.org/ns#"),
        "dc" => Some("http://purl.org/dc/terms/"),
        "dc11" => Some("http://purl.org/dc/elements/1.1/"),
        "dcat" => Some("http://www.w3.org/ns/dcat#"),
        "dcterms" => Some("http://purl.org/dc/terms/"),
        "dqv" => Some("http://www.w3.org/ns/dqv#"),
        "duv" => Some("https://www.w3.org/ns/duv#"),
        "foaf" => Some("http://xmlns.com/foaf/0.1/"),
        "gr" => Some("http://purl.org/goodrelations/v1#"),
        "grddl" => Some("http://www.w3.org/2003/g/data-view#"),
        "ical" => Some("http://www.w3.org/2002/12/cal/icaltzd#"),
        "jsonld" => Some("http://www.w3.org/ns/json-ld#"),
        "ldp" => Some("http://www.w3.org/ns/ldp#"),
        "ma" => Some("http://www.w3.org/ns/ma-ont#"),
        "oa" => Some("http://www.w3.org/ns/oa#"),
        "odrl" => Some("http://www.w3.org/ns/odrl/2/"),
        "og" => Some("http://ogp.me/ns#"),
        "org" => Some("http://www.w3.org/ns/org#"),
        "owl" => Some("http://www.w3.org/2002/07/owl#"),
        "prov" => Some("http://www.w3.org/ns/prov#"),
        "qb" => Some("http://purl.org/linked-data/cube#"),
        "rdf" => Some("http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
        "rdfa" => Some("http://www.w3.org/ns/rdfa#"),
        "rdfs" => Some("http://www.w3.org/2000/01/rdf-schema#"),
        "rev" => Some("http://purl.org/stuff/rev#"),
        "rif" => Some("http://www.w3.org/2007/rif#"),
        "rr" => Some("http://www.w3.org/ns/r2rml#"),
        "schema" => Some("http://schema.org/"),
        "sd" => Some("http://www.w3.org/ns/sparql-service-description#"),
        "sioc" => Some("http://rdfs.org/sioc/ns#"),
        "skos" => Some("http://www.w3.org/2004/02/skos/core#"),
        "skosxl" => Some("http://www.w3.org/2008/05/skos-xl#"),
        "sosa" => Some("http://www.w3.org/ns/sosa/"),
        "ssn" => Some("http://www.w3.org/ns/ssn/"),
        "time" => Some("http://www.w3.org/2006/time#"),
        "v" => Some("http://rdf.data-vocabulary.org/#"),
        "vcard" => Some("http://www.w3.org/2006/vcard/ns#"),
        "void" => Some("http://rdfs.org/ns/void#"),
        "wdr" => Some("http://www.w3.org/2007/05/powder#"),
        "wdrs" => Some("http://www.w3.org/2007/05/powder-s#"),
        "xhv" => Some("http://www.w3.org/1999/xhtml/vocab#"),
        "xml" => Some("http://www.w3.org/XML/1998/namespace"),
        "xsd" => Some("http://www.w3.org/2001/XMLSchema#"),
        _ => None,
    }
}

/// Terms of the RDFa Core initial context, plus the XHTML vocabulary
/// terms of <https://www.w3.org/2011/rdfa-context/xhtml-rdfa-1.1> when the
/// host language includes them.
pub(super) fn term(value: &str, host: Host) -> Option<&'static str> {
    let value = value.to_ascii_lowercase();
    match value.as_str() {
        "describedby" => Some("http://www.w3.org/2007/05/powder-s#describedby"),
        "license" => Some("http://www.w3.org/1999/xhtml/vocab#license"),
        "role" => Some("http://www.w3.org/1999/xhtml/vocab#role"),
        _ if host.has_xhtml_terms() => XHTML_TERMS
            .iter()
            .find(|(term, _)| *term == value)
            .map(|(_, iri)| *iri),
        _ => None,
    }
}

const XHTML_TERMS: [(&str, &str); 24] = [
    ("alternate", "http://www.w3.org/1999/xhtml/vocab#alternate"),
    ("appendix", "http://www.w3.org/1999/xhtml/vocab#appendix"),
    ("bookmark", "http://www.w3.org/1999/xhtml/vocab#bookmark"),
    ("chapter", "http://www.w3.org/1999/xhtml/vocab#chapter"),
    ("cite", "http://www.w3.org/1999/xhtml/vocab#cite"),
    ("contents", "http://www.w3.org/1999/xhtml/vocab#contents"),
    ("copyright", "http://www.w3.org/1999/xhtml/vocab#copyright"),
    ("first", "http://www.w3.org/1999/xhtml/vocab#first"),
    ("glossary", "http://www.w3.org/1999/xhtml/vocab#glossary"),
    ("help", "http://www.w3.org/1999/xhtml/vocab#help"),
    ("icon", "http://www.w3.org/1999/xhtml/vocab#icon"),
    ("index", "http://www.w3.org/1999/xhtml/vocab#index"),
    ("last", "http://www.w3.org/1999/xhtml/vocab#last"),
    ("meta", "http://www.w3.org/1999/xhtml/vocab#meta"),
    ("next", "http://www.w3.org/1999/xhtml/vocab#next"),
    ("p3pv1", "http://www.w3.org/1999/xhtml/vocab#p3pv1"),
    ("prev", "http://www.w3.org/1999/xhtml/vocab#prev"),
    ("previous", "http://www.w3.org/1999/xhtml/vocab#previous"),
    ("section", "http://www.w3.org/1999/xhtml/vocab#section"),
    ("start", "http://www.w3.org/1999/xhtml/vocab#start"),
    (
        "stylesheet",
        "http://www.w3.org/1999/xhtml/vocab#stylesheet",
    ),
    (
        "subsection",
        "http://www.w3.org/1999/xhtml/vocab#subsection",
    ),
    ("top", "http://www.w3.org/1999/xhtml/vocab#top"),
    ("up", "http://www.w3.org/1999/xhtml/vocab#up"),
];
