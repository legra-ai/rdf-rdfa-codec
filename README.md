# rdf-rdfa-codec

Extract RDF embedded in HTML and XML. Target [RDFa Core 1.1, Third Edition](https://www.w3.org/TR/rdfa-core/) and [HTML+RDFa 1.1, Second Edition](https://www.w3.org/TR/html-rdfa/). Track RDF 1.2 integration against the host-language specifications as they evolve.

## XML+RDFa reader

`read_xml` extracts `property` literal statements from UTF-8 XML 1.0 input.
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

The reader takes a Tokio `AsyncRead`, a document byte limit, a nesting
limit, and an async triple consumer. It awaits each consumer call before
processing another triple, with up to 8 KiB of input read-ahead. XML token
size and the shared buffer for open text-valued properties are bounded by
the document byte limit. A terminal error leaves
previously accepted triples in the caller's sink.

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

This subset rejects vocabulary entailment. XML literals without child elements use shared exclusive XML canonicalization and ignore the content attribute, as prescribed by RDFa Core. CDATA and XML references preserve their character content. Comments and processing instructions are retained in XML literals. Child elements still produce a typed unsupported error. Element support needs namespace-preserving canonicalization that merges in-scope declarations onto each top-level child.
HTML and XHTML host-language processing and RDFa 1.0 remain open.
The [pinned XML+RDFa 1.1 qualification](tests/w3c/SOURCE.md) runs all 126
applicable suite cases. The baseline records 125 matches and one unsupported
input, with no parser failures or wrong ASK results. The tests exercise the RDFa Core literal and context rules
through the public asynchronous reader. Ten separately adapted list cases
pass through the XML wrapper. Two also require exact expected graph equality.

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
