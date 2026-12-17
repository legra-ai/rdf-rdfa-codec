use std::fmt::Write as _;

/// Records generated for `cargo bench`; overridable with `BENCH_RECORDS`.
const BENCH_RECORDS: usize = 10_000;
/// Records generated for the smoke run under `cargo test`.
const SMOKE_RECORDS: usize = 20;

/// The host language a catalogue document is written in.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Host {
    /// A plain XML+RDFa document.
    Xml,
    /// An HTML5+RDFa document.
    Html,
}

impl Host {
    /// The operation name used in reports.
    pub fn operation(self) -> &'static str {
        match self {
            Self::Xml => "xml",
            Self::Html => "html",
        }
    }

    fn element(self, role: &'static str) -> &'static str {
        match (self, role) {
            (Self::Xml, _) => role,
            (Self::Html, "product" | "offers" | "offer") => "div",
            (Self::Html, "text") => "p",
            (Self::Html, "maker") => "link",
            (Self::Html, _) => "span",
        }
    }
}

/// A product catalogue with typed resources, language-tagged and datatyped
/// literals, resource relations and a chained anonymous offer.
pub struct Corpus {
    host: Host,
    text: String,
}

impl Corpus {
    /// The base IRI every subject resolves relative IRIs against.
    pub const BASE: &str = "https://example.org/catalogue";

    /// Builds the corpus sized for a benchmark or a smoke run.
    pub fn new(host: Host) -> Self {
        let records = Self::records_from_env();
        let mut text = match host {
            Host::Xml => String::from(concat!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
                "<catalogue prefix=\"schema: http://schema.org/ ",
                "xsd: http://www.w3.org/2001/XMLSchema#\">\n",
            )),
            Host::Html => String::from(concat!(
                "<!DOCTYPE html>\n<html prefix=\"schema: http://schema.org/ ",
                "xsd: http://www.w3.org/2001/XMLSchema#\">\n",
                "<head><title>Catalogue</title></head>\n<body>\n",
            )),
        };
        for index in 0..records {
            Self::record(&mut text, host, index);
        }
        text.push_str(match host {
            Host::Xml => "</catalogue>\n",
            Host::Html => "</body>\n</html>\n",
        });
        Self { host, text }
    }

    fn records_from_env() -> usize {
        if !std::env::args().any(|argument| argument == "--bench") {
            return SMOKE_RECORDS;
        }
        std::env::var("BENCH_RECORDS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(BENCH_RECORDS)
    }

    /// The host language of the document.
    pub fn host(&self) -> Host {
        self.host
    }

    /// The document text.
    pub fn text(&self) -> &str {
        &self.text
    }

    fn record(text: &mut String, host: Host, index: usize) {
        let [
            product,
            name,
            sku,
            description,
            maker,
            offers,
            offer,
            price,
            currency,
        ] = [
            "product", "name", "sku", "text", "maker", "offers", "offer", "price", "currency",
        ]
        .map(|role| host.element(role));
        write!(
            text,
            concat!(
                "  <{product} about=\"#product-{index}\" typeof=\"schema:Product\">\n",
                "    <{name} property=\"schema:name\" lang=\"en\" xml:lang=\"en\">",
                "Product number {index}</{name}>\n",
                "    <{name} property=\"schema:name\" lang=\"nl\" xml:lang=\"nl\">",
                "Product nummer {index}</{name}>\n",
                "    <{sku} property=\"schema:sku\">SKU-{index:08}</{sku}>\n",
                "    <{description} property=\"schema:description\">A durable item &amp; its ",
                "accessories, catalogued as entry {index}.</{description}>\n",
                "    <{maker} rel=\"schema:manufacturer\" resource=\"#maker-{maker_id}\"></{maker}>\n",
                "    <{offers} rel=\"schema:offers\">\n",
                "      <{offer} typeof=\"schema:Offer\">\n",
                "        <{price} property=\"schema:price\" datatype=\"xsd:decimal\" ",
                "content=\"{price_value}.99\">{price_value}.99 EUR</{price}>\n",
                "        <{currency} property=\"schema:priceCurrency\">EUR</{currency}>\n",
                "      </{offer}>\n",
                "    </{offers}>\n",
                "  </{product}>\n",
            ),
            product = product,
            name = name,
            sku = sku,
            description = description,
            maker = maker,
            offers = offers,
            offer = offer,
            price = price,
            currency = currency,
            index = index,
            maker_id = index % 97,
            price_value = index % 500,
        )
        .expect("writing to a String cannot fail");
    }
}
