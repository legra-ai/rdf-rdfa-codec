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
Separate HTML, XHTML, SVG, and RDFa 1.0 qualification remains open.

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
