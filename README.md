# rdf-rdfa-codec

Extract RDF embedded in HTML and XML. Target [RDFa Core 1.1, Third Edition](https://www.w3.org/TR/rdfa-core/) and [HTML+RDFa 1.1, Second Edition](https://www.w3.org/TR/html-rdfa/). Track RDF 1.2 integration against the host-language specifications as they evolve.

## XML+RDFa reader

`XmlReader` extracts `property` literal statements from UTF-8 XML 1.0 input.
It uses `content` when present and otherwise concatenates descendant text
in document order. It resolves IRI subjects and inherits `xml:base`,
`xml:lang`, and prefix mappings. It supports plain, language-tagged, and
explicitly typed literals and emits a statement for each predicate token.
It emits `rdf:type` statements from `typeof` on elements with an explicit
named `about` subject. It emits forward and reverse relationships from
`rel` and `rev` when the object resource has an IRI and the subject is
explicit or inherited. Descendant
elements inherit the relationship object until they establish a subject.
A `property` can use `resource` as its IRI value with an explicit named
`about` or an inherited named subject. Explicit relationships and IRI-valued properties select
endpoints in the order `resource`, `href`, then `src`. The latter two
resolve as IRI references against the XML base. `content` and `datatype` retain literal precedence.
Descendant properties of this form keep the subject. Named safe CURIEs such as
`[ex:item]` expand in `about` and `resource`. Labelled blank CURIEs such as `[_:item]` and
`_:item` use the caller-assigned document scope from
`Config::with_blank_node_scope`. Use a distinct scope for each independent
document. The empty reference `_:` names one blank node in that document.
Prefix declarations accept Unicode XML NCNames. Relative prefix bindings
retain their spelling until expansion against the active base. XML namespace bindings are
normalized before RDFa expansion and qualified-attribute dispatch. Blank-node references require a document scope. An unresolved safe CURIE
in `about` or `resource` contributes no resource.
The [RDFa Core initial context](https://www.w3.org/2011/rdfa-context/rdfa-1.1)
is embedded. A scoped `vocab` expands unprefixed terms and emits a
`rdfa:usesVocabulary` statement about the active XML base. An empty
`vocab` resets the default mapping for its subtree. An unbound term contributes
no IRI, so it does not suppress other tokens in the same attribute. Parsing does not fetch
external resources.

Every reader is a pull reader. It takes a Tokio `AsyncRead` and a `Config`
with a `ByteLimit` for the document and a nesting limit, and hands out one
statement per `next().await`. Input is read only while the caller awaits
`next`, at most one 8 KiB buffer ahead, so a caller that stops pulling stops
the reads. Each parser event's statements are handed out before the next
event is read. XML token size and the shared buffer for open text-valued
properties are bounded by the document byte limit. An error ends the
document; later calls return `None`.

```rust,ignore
let mut reader = XmlReader::new(source, &config);
while let Some(triple) = reader.next().await? {
    // use the statement
}
```

The document root can carry `typeof` without `about`. For explicit
`rel` and `rev` relationships, `typeof` describes the target when
`about` is absent. An explicit `about` still identifies the typed node. Outside relationships,
`typeof` can describe a resource selected by `resource`, `href`, or `src`.
For a nested resource-valued property without `about`, its target is typed
and becomes the subject for descendants. Standalone endpoint attributes
can also establish a subject, and can complete an inherited relationship. The reader also creates a fresh
blank node for anonymous typed resources when a document scope is supplied.

Incomplete `rel` and `rev` relationships can complete against each
child branch, including through elements without RDFa statements. Their
placeholder blank nodes require a document scope.

`inlist` collects forward relationships and literal or resource properties.
Incomplete list relationships retain the mapping where they started, including
when a descendant opens a new subject scope. A new list cell is emitted as
its item becomes available. The reader retains only the head and tail of
each live list, plus the cells awaiting descendant-text values. It closes
the list with `rdf:nil` when the owning element ends. Nonempty lists use the
configured blank-node scope. The default limit is 1,024 active list
predicates across open scopes and can be changed with `with_list_limit`.

This subset rejects vocabulary entailment. XML literals use the shared
namespace-aware canonicalization operation and ignore the content attribute.
Child elements retain their effective namespace bindings, and their RDFa
statements are still extracted. CDATA, references, comments and processing
instructions preserve their XML content. Overlapping XML literals share one
bounded capture buffer.
RDFa 1.0 remains open.
The [pinned HTML+RDFa and XHTML+RDFa qualification](tests/w3c/SOURCE.md#pinned-htmlrdfa-11-and-xhtmlrdfa-11-qualification)
matches 170 of 170 `html5`, 176 of 177 `xhtml5` and 180 of 181 `xhtml1`
cases. The remaining case, `0198`, is a recorded suite erratum: its expected
XML literal contradicts RDFa Core 1.1 §7.5 step 11. The [pinned XML+RDFa 1.1 qualification](tests/w3c/SOURCE.md) runs all 126
applicable suite cases. The baseline records 126 matches, with no unsupported inputs, parser failures or wrong ASK results. The tests exercise the RDFa Core literal and context rules
through the public asynchronous reader. Ten separately adapted list cases
pass through the XML wrapper. Two also require exact expected graph equality.

## HTML+RDFa and XHTML+RDFa readers

`HtmlReader` reads HTML+RDFa 1.1 in the HTML syntax. `XhtmlReader` reads the
XML syntax of HTML+RDFa 1.1, and `Xhtml1Reader` reads XHTML+RDFa 1.1. They
take the same arguments as `XmlReader` and run the same RDFa Core
processing with these host-language rules:

- `<base href>` sets the document base. Its fragment is dropped, and
  `xml:base` is ignored. Relative IRIs from prefix expansion resolve
  against the document location.
- `lang` supplies the language when `xml:lang` is absent on an element.
- `head` and `body` with `typeof` and no `about` describe the document.
- In HTML+RDFa, `<time>` uses `datetime` or its text as the value. Without
  `datatype`, the value is typed as `xsd:date`, `xsd:time`,
  `xsd:dateTime`, `xsd:gYearMonth`, `xsd:gYear` or `xsd:duration` by its
  lexical form, and is otherwise a plain literal. `content` wins.
- In HTML+RDFa, `rel` and `rev` beside `property` keep only CURIE and
  IRI values.
- In HTML+RDFa, a resource that has an `rdfa:copy` link to an
  `rdfa:Pattern` receives the pattern's statements. Referenced patterns and
  their `rdfa:copy` links are removed. Unreferenced patterns stay. Copying
  runs in the single extraction pass: a resource is a pattern from its
  `rdfa:Pattern` type statement onwards, so its later statements and every
  `rdfa:copy` link are held back and released when the document ends.
  Statements about a pattern made before its type statement pass through.
- XHTML+RDFa 1.1 adds the XHTML vocabulary terms, such as `next` and
  `stylesheet`, to the initial context. HTML+RDFa uses the RDFa Core
  initial context.
- The XHTML readers accept a DOCTYPE without an internal subset.

`HtmlReader` scans static HTML for embedded RDFa; it does not rebuild the
DOM a browser would build. The [html5ever](https://crates.io/crates/html5ever)
tokenizer, without its tree builder, reads the source incrementally and
decodes character references. A lightweight element stack applies these
HTML rules:

- Void elements such as `br`, `img`, `link` and `meta` close at once.
- Start tags imply the end of an open `p`, `li`, `dd`, `dt`, `option`,
  `optgroup`, heading, `a`, `button`, `td`, `th`, `tr`, `tbody`, `thead`
  and `tfoot` as in the HTML parsing algorithm.
- `script`, `style`, `xmp`, `iframe`, `noembed` and `noframes` hold raw
  text, `title` and `textarea` hold escapable raw text, and `plaintext`
  holds the rest of the document.
- `svg` and `math` start foreign content, where self-closing tags close
  and HTML elements such as `p` or `div` leave it again.
- A missing `html` element is implied. Text or a non-head element begins
  the body.
- An end tag closes the nearest open element of its name that its scope
  reaches, together with every element opened inside it; otherwise it is
  ignored. `</html>`, `</body>` and `</br>` are ignored.

Elements are never moved. Misnested formatting elements close locally,
without the adoption agency algorithm, and content misplaced in a table
stays where it appears, without foster parenting. An `<html>` start tag
after the document element, a `<head>` after the head or body, and a
`<body>` after the body has begun are ignored together with their
attributes. `<base>` is honoured only before the body begins: the events
before the body are held until a `<base>` with `href` or the body settles
the base IRI. Statements are emitted as soon as an element's context is
known, as in the XML readers. Attribute and element names without an XML
form are left out of XML literals, and so are XLink attributes; characters
without an XML form inside an XML literal make the document unsupported.

Memory is bounded per document by the element depth limit and the literal
and pattern budgets, not by the document size; beyond those, only the
events before the body are held until the base IRI is settled. The source is read in
8 KiB slices only while the caller awaits `next`, and the tokenizer is
suspended after every tag. The `ByteLimit` caps the input that is read.
The XHTML readers read the document head ahead, up to the first `<base>`,
the end of `head` or the first other child of the root, so that `<base>`
applies to the whole document; a `<base>` outside the head is not honoured.
The rest of the document is read on demand. Held-back pattern statements and
`rdfa:copy` links are charged against the byte limit. A reader
holds one document and releases it before it returns, so memory does not
accumulate across documents.

## Standards and conformance targets

The shared RDF stack targets full [RDF 1.1](https://www.w3.org/TR/rdf11-concepts/) and
[RDF 1.2](https://www.w3.org/TR/rdf12-concepts/) support. Each RDF codec will
track applicable syntax, processing and round-trip evidence separately by
revision. Use pinned specification snapshots and official test suites, and
record draft revisions and unsupported cases explicitly. OWL codecs and
validators follow their OWL 2 specifications. The mapper owns conversion
between OWL structural values and RDF graphs.

These are implementation targets. Conformance will be reported with test evidence.

## Related projects

- [rdf-line-codec](https://github.com/legra-ai/rdf-line-codec)
- [rdf-turtle-codec](https://github.com/legra-ai/rdf-turtle-codec)
- [rdf-xml-codec](https://github.com/legra-ai/rdf-xml-codec)
- [rdf-jsonld-codec](https://github.com/legra-ai/rdf-jsonld-codec)
- [owl-functional-codec](https://github.com/legra-ai/owl-functional-codec)
- [owl-xml-codec](https://github.com/legra-ai/owl-xml-codec)
- [owl-manchester-codec](https://github.com/legra-ai/owl-manchester-codec)
- [owl-rdf-mapping](https://github.com/legra-ai/owl-rdf-mapping)
- [owl-profile-validator](https://github.com/legra-ai/owl-profile-validator)

See the [OWL ecosystem map](https://github.com/legra-ai/owl-structural-model/blob/main/ECOSYSTEM.md).
