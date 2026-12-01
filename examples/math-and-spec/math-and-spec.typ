// Converted from math-and-spec.docx with docx2typst v0.1.0

#set text(font: "Calibri", size: 11pt, lang: "en")

#set par(spacing: 7pt, leading: 0.40em)

#show heading: set block(above: 1.4em, below: 0.7em)

#show heading.where(level: 1): set text(size: 16pt, fill: rgb("#1E3A8A"))

#set page(
  paper: "a4",
  margin: 2cm,
)

#title[#text(size: 22pt, fill: rgb("#0F172A"), weight: "bold")[Scoring & Evaluation Spec]]

#text(size: 12pt, fill: rgb("#475569"))[Native OMML Math, Nested Lists & Cross-References]

= 1\. Mathematical Formulation <bm-sec_formulation>

Given observed values $x_i$ and weights $w_i$, the weighted root-mean-square error is computed as:

$ E = sqrt(frac(sum_(i = 1)^N w_i times (x_i - y_i)^2, sum_(i = 1)^N w_i)) $

= 2\. Verification Checklist

+ Parse OOXML parts strictly in memory from #text(font: "Courier New")[&\[u8\]] without filesystem calls.
  - Deduplicate identical embedded media blobs by content hash.
  - Sniff actual image magic bytes when extensions lie.
+ Compile generated Typst fixtures with #text(font: "Courier New")[typst.compile()] in CI.

See #link(<bm-sec_formulation>)[#text(fill: rgb("#2563EB"))[Section 1]] for the weighting equation.
