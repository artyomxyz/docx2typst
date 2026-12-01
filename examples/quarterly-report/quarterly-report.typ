// Converted from quarterly-report.docx with docx2typst v0.1.0

#set document(title: "Q4 Platform Performance Report", author: "Artem Smirnov")

#set text(font: "Calibri", size: 11pt, lang: "en")

#set par(spacing: 7pt, leading: 0.40em)

#show heading: set block(above: 1.4em, below: 0.7em)

#show heading.where(level: 1): set text(size: 16pt, fill: rgb("#1E3A8A"))

#show heading.where(level: 2): set text(size: 13pt, fill: rgb("#1E40AF"))

#show link: it => if type(it.dest) == str { text(fill: rgb("#0563c1"), it) } else { it }

#set page(
  paper: "a4",
  margin: 2cm,
)

#title[#text(size: 22pt, fill: rgb("#0F172A"), weight: "bold")[Q4 Platform Performance Report]]

#text(size: 12pt, fill: rgb("#475569"))[Client-Side Document Pipeline Migration — Summary & Benchmarks]

#outline(title: none, depth: 2)

= Executive Summary

Over Q4 we replaced our headless office conversion cluster with a pure-Rust converter compiled to WebAssembly, targeting #link("https://typst.app")[#text(fill: rgb("#2563EB"))[Typst]] as an editable intermediate format. End-to-end conversion latency dropped by *84%* while eliminating server-side file uploads#footnote[Measured across 10,000 production documents on Apple M4 Pro (single-threaded WASM vs. server-side LibreOffice pool).];.

#quote(block: true)[
  #text(fill: rgb("#1E293B"), style: "italic")[Key design rule: emit idiomatic, human-editable markup and never silently drop an unsupported Word feature.]
]

= Benchmark Results

== Quarterly Latency Comparison

#[
  #show table.cell.where(y: 0): strong
  #table(
    columns: (26.7fr, 24.4fr, 24.4fr, 24.4fr),
    inset: (x: 5pt, y: 4pt),
    stroke: (x: none, y: 0.5pt + rgb("#E2E8F0")),
    align: (auto, right, right, right),
    fill: (_, y) => if y == 0 { rgb("#1E3A8A") },
    table.header(
      [#text(fill: rgb("#FFFFFF"))[Quarter]],
      [#text(fill: rgb("#FFFFFF"))[Legacy (ms)]],
      [#text(fill: rgb("#FFFFFF"))[WASM (ms)]],
      [#text(fill: rgb("#FFFFFF"))[Delta]]
    ),
    [Q1 2026], [1,420], [680], [-52%],
    table.cell(fill: rgb("#F8FAFC"))[Q2 2026],
    table.cell(fill: rgb("#F8FAFC"))[1,310],
    table.cell(fill: rgb("#F8FAFC"))[495],
    table.cell(fill: rgb("#F8FAFC"))[-62%],
    [Q3 2026], [1,260], [340], [-73%],
    table.cell(fill: rgb("#F8FAFC"))[*Q4 2026*],
    table.cell(fill: rgb("#F8FAFC"))[*1,190*],
    table.cell(fill: rgb("#F8FAFC"))[*190*],
    table.cell(fill: rgb("#F8FAFC"))[#text(fill: rgb("#15803D"), weight: "bold")[-84%]],
  )
]

== Visual Trend

#align(center)[#image("assets/chart.png", width: 393.7pt, alt: "Quarterly conversion latency chart comparing legacy pipeline against Rust WASM pipeline")]
