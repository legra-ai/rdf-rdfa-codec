# rdf-rdfa-codec

Extract RDF embedded in HTML and XML. Target [RDFa Core 1.1, Third Edition](https://www.w3.org/TR/rdfa-core/) and [HTML+RDFa 1.1, Second Edition](https://www.w3.org/TR/html-rdfa/). Track RDF 1.2 integration against the host-language specifications as they evolve.

## XML+RDFa reader

`XmlReader` extracts `property` literal statements from XML 1.0 input in
any common [encoding](#encodings-and-document-type-declarations).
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

Every label that the reader gives a blank node can be written in every RDF
syntax, the same page gives the same labels in every read, and no two nodes share
one. A label of the page stays as it is if RDF/XML and Turtle allow it. One that they
don't allow, such as `_:1` or `_:a/b`, becomes `_-x` with its bytes in hexadecimal. A
node that the page doesn't name gets a label such as `_-42`. The rule is
`BlankNodeLabel` of `rdf-structural-model`, which also gives the label of the page
back.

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
`next`, at most one input buffer (8 KiB by default) ahead, so a caller that stops pulling stops
the reads. Each parser event's statements are handed out before the next
event is read. An error ends the document: `error_position` tells the byte
offset and line at which reading failed, and later calls return
`Error::Failed`.

```rust,ignore
let mut reader = XmlReader::new(source, &config);
while let Some(triple) = reader.next().await? {
    // use the statement
}
```

A file does not say where it was published. `Config::without_base` reads such a
document: absolute IRIs need no base, and the document can set one with
`xml:base`, or with `<base>` in HTML. A statement that still needs the IRI of a
relative reference, or of the document itself, fails with `Error::RelativeIri`,
which holds the reference. A `vocab` always needs a base, because it gives a
statement about the document. A relative link that no statement uses does not
matter.

Many pages also carry JSON-LD in `<script type="application/ld+json">`. The
readers here read RDFa alone; `json_ld_scripts` counts those scripts and tells
where the first one is, so a program can say what it did not read.

`declared_prefixes` lists the prefixes that the document declares with `prefix`
and `xmlns:`, for a program that writes the statements in a syntax with
prefixes. Ask for it with `Config::with_declared_prefixes`, which also sets how
many bytes they may take.

`datatype_origin` tells whether the document wrote the datatype of the last
statement's literal with a `datatype` attribute, or its syntax implied it. RDF
counts `"a"` and `"a"^^xsd:string` as one term, so the statement cannot tell. The
type of a `<time>` value is implied.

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
  `xsd:dateTime`, `xsd:gYearMonth`, `xsd:gYear` or `xsd:duration` if it is
  valid for that datatype, and is otherwise a plain literal: `2012-02-30` is
  not a date. `content` wins.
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
- `HtmlReader` accepts any DOCTYPE, as HTML does. What the XML and XHTML
  readers make of one is told [below](#encodings-and-document-type-declarations).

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
one input buffer at a time only while the caller awaits `next`, and the tokenizer is
suspended after every tag. The `ByteLimit` caps the input that is read.
The XHTML readers read the document head ahead, up to the first `<base>`,
the end of `head` or the first other child of the root, so that `<base>`
applies to the whole document; a `<base>` outside the head is not honoured.
The rest of the document is read on demand. Held-back pattern statements and
`rdfa:copy` links are charged against the byte limit. A reader
holds one document and releases it before it returns, so memory does not
accumulate across documents.

## As a format for any program

A loader or a validator that takes any `OntologyFormat` of `owl-structural-model`
needs no codec of its own. With the feature `format`, `RdfaFormat` gives the triples of
RDFa in web pages, and `RdfFormat` of `owl-rdf-mapping` makes an ontology of them:

```toml
rdf-rdfa-codec = { version = "0.0", features = ["format"] }
```

This crate depends on no mapping to OWL. An error has its line, and the error of
this crate as its cause. One of the kind `Limit` is about a valid document that needs
more room, and one of the kind `Source` about the bytes that could not be read.

A page can also hold JSON-LD, which isn't RDFa. The document that is opened says how
many scripts with it were not read. A page is XHTML if its name ends in `.xhtml`, and
HTML otherwise.

## Encodings and document type declarations

> **Text that is already decoded.** `new` takes the bytes of the document as they
> were stored or sent. For a `String` or `&str`, use `from_text(text, &config)`,
> which every reader has; for a stream of decoded text, use
> `config.with_encoding(CharacterEncoding::UTF_8)`. The XML declaration of such
> text still names the old encoding. `XmlReader::new(text.as_bytes(), &config)`
> would decode it a second time and give wrong characters without an error: with
> `encoding="ISO-8859-1"`, `é` becomes `Ã©`.

`XmlReader`, `XhtmlReader` and `Xhtml1Reader` read a document in the encoding
that its byte order mark tells, or the caller with `Config::with_encoding`, or
its XML declaration, and else in UTF-8: UTF-8, UTF-16, US-ASCII, ISO-8859,
Windows, KOI8 and the common East Asian encodings. Give the `charset` of an HTTP
`Content-Type` to `with_encoding`. Decoding streams within the same input buffer.
An unknown encoding, a name that contradicts the document, and bytes that are
wrong in the encoding are `Error::Encoding`.

`HtmlReader` finds the encoding as the
[HTML standard](https://html.spec.whatwg.org/multipage/parsing.html#determining-the-character-encoding)
says, in this order:

1. a byte order mark,
2. the caller, with `Config::with_encoding`,
3. a `<meta charset>` or `<meta http-equiv="content-type">` in the first 1,024 bytes
   of the page, or else an XML declaration,
4. otherwise the page is in UTF-8. The reader never guesses.

A page is read further as soon as this is known. Only one that names no encoding waits for
its first 1,024 bytes or its end.

- Names mean what they mean in HTML, also those of the caller: `ISO-8859-1` and
  `US-ASCII` are windows-1252, with `€` and curly quotation marks. UTF-16 in a `<meta>` is
  UTF-8. A name that the standard does not know is passed over.
- Pages often are not in the encoding that they name. A browser then shows U+FFFD, but in
  a graph that is lost text. So a byte that is wrong in the encoding ends the page with
  `EncodingError::Malformed`, which has the encoding, the byte offset and the line. A
  U+FFFD that is really in the page is read. If only the name of the encoding is wrong, give the right
  one with `Config::with_encoding`.
- `ISO-2022-JP`, which the standard knows, cannot be read: `EncodingError::Unsupported`.

The byte limit counts the bytes of the document. Its text is held in UTF-8, which takes up to
three bytes for one byte of a single-byte encoding.

Every reader tells the encoding in which it reads the document with `encoding()`, and the
name that the document has with `declared_encoding()`, also after an error. So a program
can say "read as UTF-8, but the page names windows-1252".

The XML and XHTML readers also use what a DOCTYPE declares in the document itself:
entities whose text has no markup, and the defaults and types of attributes, so
`property` or `xmlns` can come from an `ATTLIST`. An external DTD is accepted but
never fetched: a reference to an entity that it may declare, such as `&nbsp;`, is
`Error::ExternalSubset`. In an XML literal an entity gives its text. The
[`xml-input`](https://crates.io/crates/xml-input) crate does both, for the other
XML codecs as well.

## Untrusted input

A document can come from anyone. Whatever it holds, reading it ends in
statements or in a typed error, within these limits. Each is checked before
the reader keeps more.

| What the document can grow | Limit | Error |
| --- | --- | --- |
| The document, and with it one token, the open text values and the document head read ahead | the `ByteLimit` of `Config::new` | `InputLimit` |
| Open elements | the nesting limit of `Config::new` | `DepthLimit` |
| Prefix declarations in scope | `with_prefix_limit`, 256 by default | `PrefixLimit` |
| XML namespace declarations in scope | 128 | `Xml` |
| A base, a vocabulary or a prefix namespace | 4,096 bytes | `DeclaredIriLimit` |
| List predicates in open scopes | `with_list_limit`, 1,024 by default | `ListLimit` |
| The statements one tag gives, except a single one | `with_element_limit`, 16 MiB by default | `ElementLimit` |
| Open XML literals | 1 MiB, 64 levels and 65,536 nodes | `XmlLiteral` |
| Statements of patterns and `rdfa:copy` links held back | the `ByteLimit` | `PatternLimit` |
| Attributes of one HTML tag | 1,024 | `AttributeLimit` |
| HTML tags, texts and comments held before the body | 65,536 | `HeadLimit` |
| All text made, copied or read again | 256 times the bytes read so far, and never less than 16 MiB | `ExpansionLimit` |

The last limit stops documents in which a few bytes stand for many: a long
subject repeated by every property inside it, relations completed by every
child, or a pattern copied many times. No reader loads anything a document
names.

Entities and attribute defaults that a document declares may add 8 MiB, plus 32
bytes for each byte read so far, and nest 16 levels deep.

`error_position` gives the byte offset and line of the tag, comment or text at
which reading failed, however the source divides its bytes. It is `None` for
a failure of the source.

Dropping a pending `next` future of `HtmlReader` loses nothing; the next call
continues. The XML and XHTML readers cannot resume a partly read XML event:
the next call returns `Error::Interrupted`, never a statement after a gap,
and later calls return `Error::Failed`.

## Memory

`Config::with_memory_budget` sets the size of the input buffer of every
reader. It changes speed and memory, never which statements are read or when
one is returned: a statement is returned as soon as its bytes have arrived.

```rust,ignore
use rdf_rdfa_codec::MemoryBudget;

let config = config.with_memory_budget(MemoryBudget::new(16 * 1024))?;
```

`MemoryBudget` and `MemoryBudgetError` come from
[`memory-budget`](https://docs.rs/memory-budget/latest/memory_budget/reader/),
which the other codecs share. The default is 8 KiB and the minimum,
`Config::MINIMUM_MEMORY_BUDGET`, 512 bytes; less is refused. The XML and
XHTML readers allocate the buffer at once. The HTML reader starts at 8 KiB at
most and doubles only while reads fill it.

Every read of a `tokio::fs::File` is a round trip to another thread, so there
a larger buffer pays. In memory it gains nothing. Time relative to release
0.0.9, and peak heap, for one document of 10,000 products read through
`tokio::fs::File`:

| Budget | XML | HTML | XHTML | Peak heap, XML | HTML | XHTML |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 512 B | 2.29 | 1.81 | 2.22 | 20 KiB | 22 KiB | 21 KiB |
| 4 KiB | 1.11 | 1.07 | 1.11 | 27 KiB | 36 KiB | 32 KiB |
| 8 KiB (default) | 1.01 | 1.01 | 1.03 | 35 KiB | 52 KiB | 44 KiB |
| 16 KiB | 0.97 | 0.98 | 0.98 | 51 KiB | 84 KiB | 68 KiB |
| 64 KiB | 0.93 | 0.96 | 0.94 | 147 KiB | 276 KiB | 257 KiB |

### Many documents

`into_buffers` takes the buffers out of a reader that has finished, failed or
stopped anywhere, and `with_buffers` reads the next document in them, in any
host language:

```rust,ignore
let mut buffers = ReaderBuffers::new();
for (source, config) in documents {
    let mut reader = HtmlReader::with_buffers(source, &config, buffers);
    while let Some(triple) = reader.next().await? {
        // use the statement
    }
    buffers = reader.into_buffers();
}
```

No state of a document passes to the next: its base, prefixes, vocabulary,
language, lists, blank nodes and patterns are dropped. Only allocations and
the prefixes of the RDFa initial context, which no document changes, are
reused. The buffers retain at most the memory budget and about 130 KiB,
usually far less. Time relative to a new reader of release 0.0.9 per document:

| Documents, default budget | XML | HTML | XHTML |
| --- | ---: | ---: | ---: |
| No RDFa, about 100 bytes, in memory | 0.12 | 0.26 | 0.27 |
| 1 to 11 products, in memory | 0.81 | 0.88 | 0.83 |
| 1 to 11 products, through `tokio::fs::File` | 0.87 | 0.91 | 0.88 |
| The same files, each read with `tokio::fs::read` | 0.62 | 0.75 | 0.68 |

So read a small file whole and parse it from memory. A larger budget does not
help small files. These are medians over eight hosted runners with four
different CPUs, nine rounds each.

### What the budget does not cover

The budget is not a cap on the reader's heap. These parts depend on the
document and come on top:

| Memory | Limit |
| --- | --- |
| The XML event or HTML token being read, and its statements | the document's `ByteLimit` |
| Open elements with their prefixes, language and subjects | the nesting limit |
| Text of open literals and XML literals | the `ByteLimit` and the XML literal limit |
| Live lists | `with_list_limit`, 1,024 by default |
| The declared prefixes, when asked for | `with_declared_prefixes` |
| Statements held back for `rdfa:copy` patterns | the `ByteLimit` |
| The head of an XHTML document, read ahead for `<base>` | the `ByteLimit` |
| The prefixes of the initial context | fixed, about 10 KiB |

The source has its own memory: `tokio::fs::File` buffers as much as the
reader asks for.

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
