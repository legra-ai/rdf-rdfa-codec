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
| Matching ASK | 122 |
| Unsupported input | 2 |
| Parser failure | 2 |
| Wrong ASK | 0 |

Resource-only subjects now qualify in eight more cases. Two cases that
previously stopped at that construct now reach a parser failure. Case
`0180` reports an invalid prefix name, and `0319` reports an invalid
namespace IRI. Unresolved safe CURIEs in resource positions now follow the ignore rule.
Cases `0196` and `0261` now qualify through the shared XML canonicalizer. Element markup in XML literals and safe CURIEs used as predicates or datatypes remain unsupported.
No selected case requires an unsupported suite option at this revision.
Separate HTML, XHTML, SVG, and RDFa 1.0 qualification remains open.

Run `cargo test --locked --test w3c_xml -- --nocapture` to see the report.
