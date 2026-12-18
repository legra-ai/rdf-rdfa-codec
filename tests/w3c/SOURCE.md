# Pinned XML+RDFa 1.1 qualification

The source is the RDFa Test Suite at [revision 135c1a4](https://github.com/rdfa/rdfa-website/tree/135c1a467f646d698b20ccefd970bea2a6ea4e94).
The upstream public-domain dedication for testing files is reproduced in
[LICENSE.md](LICENSE.md).

- `manifest.ttl` is the upstream manifest, unchanged. SHA-256 is
  `69c258f599dff7bd60b65f8c54f80b8597909edd176df748adc59e28bdcdf4df`.
- `xml-fixtures.jsonl` contains the unchanged UTF-8 strings from each
  selected `tests/<id>.txt` and `tests/<id>.sparql`, as `markup` and
  `query` respectively. SHA-256 is
  `e750fd2a75a3d8a08135040e049ac245b6a791438f05e549e288431653f3ba73`.
- The harness selects every manifest test with host language `xml` and
  version `rdfa1.1`. It reproduces the upstream XML wrapper and host path
  substitutions from [the suite renderer](https://github.com/rdfa/rdfa-website/blob/135c1a467f646d698b20ccefd970bea2a6ea4e94/lib/crazyivan/core.rb#L264).
  The case URL is the input and query base and the blank-node scope.
- The public Tokio reader must finish before the ASK runs. The evaluator
  uses only RDF emitted by the reader. It does not access the network.
  A false expected ASK still requires successful parsing and evaluation.
  ASK checks query behavior and can permit additional graph statements.

The checked [baseline](xml-baseline.tsv) covers all 126 selected cases.
Each row records the test ID, expected ASK value, and observed outcome.

| Outcome | Cases |
|---|---:|
| Matching ASK | 126 |
| Unsupported input | 0 |
| Parser failure | 0 |
| Wrong ASK | 0 |

Case `0295` contains descendant markup in an XML literal and its ASK only
checks for a nonempty graph. Focused tests separately require exact XML lexical
forms and descendant statement extraction. Cases `0196` and `0261` exercise the shared canonicalizer
on text-only XML literals. Cases `0140`, `0180`, and `0319` cover
non-IRI predicate tokens, the reserved default prefix, and relative
prefix bindings respectively.
No selected case requires an unsupported suite option at this revision.
HTML+RDFa and XHTML+RDFa qualification is described below. SVG and RDFa 1.0
qualification remain open.

Run `cargo test --locked --test w3c_xml -- --nocapture` to see the report.


## Adapted collection cases

`inlist-fixtures.jsonl` preserves the original markup and SPARQL strings
for cases 0218–0227 from the same revision. SHA-256 is
`8cbd174d11b334df6cd3107653c65b729c4327ab3b54db65d2c76ca5c5a67ef1`.
These cases are designated for other host languages in the upstream
manifest. Here they run through the XML wrapper and pass all ten ASK
queries. They are tracked separately from the 126 manifest-selected XML
cases and provide no HTML or SVG host-language coverage.

Cases 0226 and 0227 also compare the complete seven-triple graph up to
blank-node names. They require a singleton list on the document subject,
a separate singleton list on the relationship target, and the edge
between those subjects. In 0226 the child inherits the target through
the parent's current object resource. The inherited list mapping still
belongs to the document subject, so the target opens its own mapping.
In 0227 the target uses an explicit subject following an incomplete
relationship. Skipped wrappers pass the mapping through, and completing
an incomplete list relationship always appends to the mapping captured
where that relationship was declared.

## Pinned HTML+RDFa 1.1 and XHTML+RDFa 1.1 qualification

`html-fixtures.jsonl` contains the unchanged UTF-8 `tests/<id>.txt` and
`tests/<id>.sparql` strings of every case at the same revision whose
manifest entry has version `rdfa1.1` and host language `html5`, `xhtml5`
or `xhtml1`. SHA-256 is
`6d07e028a03f1a4a86c7727671351bc91d814ee24181422cb15ad8a379f642dd`.
Cases tagged `html5-invalid` or `xhtml5-invalid` are not selected.
The `w3c_html` harness reproduces the HTML and XHTML wrappers of the same
suite renderer, with the case URL as input and query base and as the
blank-node scope. `html5` cases run through `read_html`, `xhtml5` cases
through `read_xhtml` and `xhtml1` cases through `read_xhtml1`.

| Suite | Cases | Matching ASK | Suite erratum | Unsupported | Parser failure | Wrong ASK |
|---|---:|---:|---:|---:|---:|---:|
| [html5](html5-baseline.tsv) | 170 | 170 | 0 | 0 | 0 | 0 |
| [xhtml5](xhtml5-baseline.tsv) | 177 | 176 | 1 | 0 | 0 | 0 |
| [xhtml1](xhtml1-baseline.tsv) | 181 | 180 | 1 | 0 | 0 | 0 |

### Suite erratum: case `0198`

A case is recorded as `erratum` only when its upstream query fails and a
corrected query, differing only by the textual replacements listed in
`Erratum::ALL` in `tests/w3c_html.rs`, gives the expected ASK. Both queries
run against the same graph from the reader.

Case [`0198`](https://github.com/rdfa/rdfa-website/blob/135c1a467f646d698b20ccefd970bea2a6ea4e94/tests/0198.sparql)
expects this `foaf:name` XML literal on the `xhtml1` and `xhtml5` hosts:

```text
<span property="foaf:firstName" xmlns="http://www.w3.org/1999/xhtml" xmlns:foaf="http://xmlns.com/foaf/0.1/" xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">Mark</span> ...
```

The reader emits, and the corrected query expects:

```text
<span xmlns="http://www.w3.org/1999/xhtml" property="foaf:firstName">Mark</span> ...
```

[RDFa Core 1.1 §7.5 step 11](https://www.w3.org/TR/rdfa-core/#s_sequence)
defines the serialized content of an XML literal "as defined in Exclusive XML
Canonicalization Version 1.0", and requires child elements to carry "the
current XML namespace declarations". The expected literal contradicts that
in two ways:

1. Exclusive XML Canonicalization (§3) inherits Canonical XML 1.0 §2.2, which
   writes namespace nodes before attribute nodes. The expected literal puts
   `property` first.
2. For `rdfa1.1` the suite renderer
   ([`core.rb` `get_test_content`](https://github.com/rdfa/rdfa-website/blob/135c1a467f646d698b20ccefd970bea2a6ea4e94/lib/crazyivan/core.rb#L264))
   turns the test's `{"foaf": ..., "rdf": ...}` header into an RDFa
   `prefix="foaf: ... rdf: ..."` attribute. It emits `xmlns:foaf` and
   `xmlns:rdf` only for `rdfa1.0`. In the RDFa 1.1 document these are RDFa
   prefix mappings, not XML namespaces in scope, so they must not appear in
   the literal. The expected value is the RDFa 1.0 serialization.

Upstream reporting: the suite repository
[rdfa/rdfa-website](https://github.com/rdfa/rdfa-website) is archived with
GitHub issues disabled, and its pinned revision `135c1a4` is still the tip of
its default branch, so no upstream issue can be filed or linked. The RDFa
Working Group is closed. This section is the erratum of record.

Run `cargo test --locked --test w3c_html -- --nocapture` to see the reports.
