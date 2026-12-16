//! Fixed RDFa Core initial context, W3C 2020-05-09.
//! <https://www.w3.org/2011/rdfa-context/rdfa-1.1>

use iri_namespace::{PrefixLabel, PrefixMap, RedeclarationPolicy};
use iri_rfc3987::Iri;

use crate::host::Host;

/// The prefix mappings of the RDFa Core initial context, the outermost
/// scope of every document.
#[derive(Debug)]
pub(crate) struct InitialContext(PrefixMap);

impl InitialContext {
    pub(crate) fn new() -> Self {
        let mut map = PrefixMap::new(RedeclarationPolicy::Reject);
        for (label, namespace) in PREFIXES {
            let label =
                PrefixLabel::try_new(label.to_owned()).expect("initial context labels are NCNames");
            let namespace = Iri::parse_owned(namespace.to_owned())
                .expect("initial context namespaces are IRIs");
            map.declare(label, namespace)
                .expect("initial context labels are distinct");
        }
        Self(map)
    }

    /// The namespace bound to a lower-cased `prefix`.
    pub(crate) fn namespace(&self, prefix: &str) -> Option<&str> {
        self.0
            .get(prefix)
            .map(|binding| binding.namespace().as_str())
    }
}

const PREFIXES: [(&str, &str); 47] = [
    // The empty prefix of a CURIE such as `:next` names the XHTML vocabulary.
    ("", "http://www.w3.org/1999/xhtml/vocab#"),
    ("as", "https://www.w3.org/ns/activitystreams#"),
    ("cc", "http://creativecommons.org/ns#"),
    ("csvw", "http://www.w3.org/ns/csvw#"),
    ("ctag", "http://commontag.org/ns#"),
    ("dc", "http://purl.org/dc/terms/"),
    ("dc11", "http://purl.org/dc/elements/1.1/"),
    ("dcat", "http://www.w3.org/ns/dcat#"),
    ("dcterms", "http://purl.org/dc/terms/"),
    ("dqv", "http://www.w3.org/ns/dqv#"),
    ("duv", "https://www.w3.org/ns/duv#"),
    ("foaf", "http://xmlns.com/foaf/0.1/"),
    ("gr", "http://purl.org/goodrelations/v1#"),
    ("grddl", "http://www.w3.org/2003/g/data-view#"),
    ("ical", "http://www.w3.org/2002/12/cal/icaltzd#"),
    ("jsonld", "http://www.w3.org/ns/json-ld#"),
    ("ldp", "http://www.w3.org/ns/ldp#"),
    ("ma", "http://www.w3.org/ns/ma-ont#"),
    ("oa", "http://www.w3.org/ns/oa#"),
    ("odrl", "http://www.w3.org/ns/odrl/2/"),
    ("og", "http://ogp.me/ns#"),
    ("org", "http://www.w3.org/ns/org#"),
    ("owl", "http://www.w3.org/2002/07/owl#"),
    ("prov", "http://www.w3.org/ns/prov#"),
    ("qb", "http://purl.org/linked-data/cube#"),
    ("rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
    ("rdfa", "http://www.w3.org/ns/rdfa#"),
    ("rdfs", "http://www.w3.org/2000/01/rdf-schema#"),
    ("rev", "http://purl.org/stuff/rev#"),
    ("rif", "http://www.w3.org/2007/rif#"),
    ("rr", "http://www.w3.org/ns/r2rml#"),
    ("schema", "http://schema.org/"),
    ("sd", "http://www.w3.org/ns/sparql-service-description#"),
    ("sioc", "http://rdfs.org/sioc/ns#"),
    ("skos", "http://www.w3.org/2004/02/skos/core#"),
    ("skosxl", "http://www.w3.org/2008/05/skos-xl#"),
    ("sosa", "http://www.w3.org/ns/sosa/"),
    ("ssn", "http://www.w3.org/ns/ssn/"),
    ("time", "http://www.w3.org/2006/time#"),
    ("v", "http://rdf.data-vocabulary.org/#"),
    ("vcard", "http://www.w3.org/2006/vcard/ns#"),
    ("void", "http://rdfs.org/ns/void#"),
    ("wdr", "http://www.w3.org/2007/05/powder#"),
    ("wdrs", "http://www.w3.org/2007/05/powder-s#"),
    ("xhv", "http://www.w3.org/1999/xhtml/vocab#"),
    ("xml", "http://www.w3.org/XML/1998/namespace"),
    ("xsd", "http://www.w3.org/2001/XMLSchema#"),
];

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
