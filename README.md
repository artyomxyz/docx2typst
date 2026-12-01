# `docx2typst`

A standalone, pure-Rust **DOCX → clean, idiomatic Typst** converter built **WASM-first** so the exact same engine runs directly in the browser (no server, no OS fonts, no LibreOffice) and as a fast native CLI.

**[Try the Live Browser WASM Demo →](https://artyomxyz.github.io/docx2typst/)**

## Design Philosophy

- **Clean, editable Typst over Word-emulation hacks:** Emits standard native Typst (`= Heading`, `- item`, `+ item`, `#table(...)`, `#footnote[...]`, native math, minimal `#set` rules) without runtime shims or font-metric hacks.
- **Live tables of contents:** Word TOC fields based on heading levels or named paragraph styles become real Typst `#outline()` blocks with linked entries and live page numbers. Unsupported scopes (like bookmark-scoped TOCs) preserve cached entries and emit a clear diagnostic.
- **Zero silent drops:** Whenever a Word feature is unsupported or approximated (WMF/EMF metafiles, cached dynamic fields, floating wrap contours, unequal column widths, etc.), `docx2typst` emits both a structured `Diagnostic` and an inline `// [docx]` comment with concrete Typst options right above the affected element.
- **WASM-first core:** `docx2typst-core` operates strictly on `&[u8]` in memory and returns `{ typst, assets, diagnostics, metadata }` with zero filesystem or subprocess dependencies.

## Examples & Demos

All three sample `.docx` files under [`examples/`](examples/) are bundled into the [live WASM demo](https://artyomxyz.github.io/docx2typst/) and compiled directly with Typst (`typst==0.15.2`).

### 1. Quarterly Report (Live TOC, Styled Table, Chart & Footnote)

Source: [`examples/quarterly-report/quarterly-report.docx`](examples/quarterly-report/quarterly-report.docx) → Generated Typst: [`quarterly-report.typ`](examples/quarterly-report/quarterly-report.typ)

<p align="center">
  <img src="examples/quarterly-report/preview-p1.png" alt="Rendered Typst output of quarterly-report.docx" width="540" />
</p>

### 2. Math & Engineering Spec (Native OMML Equations, Nested Lists & Bookmarks)

Source: [`examples/math-and-spec/math-and-spec.docx`](examples/math-and-spec/math-and-spec.docx) → Generated Typst: [`math-and-spec.typ`](examples/math-and-spec/math-and-spec.typ)

```typst
Given observed values $x_i$ and weights $w_i$, the weighted root-mean-square error is computed as:

$ E = sqrt(frac(sum_(i = 1)^N w_i times (x_i - y_i)^2, sum_(i = 1)^N w_i)) $
```

<p align="center">
  <img src="examples/math-and-spec/preview-p1.png" alt="Rendered Typst output of math-and-spec.docx" width="540" />
</p>

### 3. Diagnostics Showcase (Zero Silent Drops)

Source: [`examples/diagnostics-showcase/diagnostics-showcase.docx`](examples/diagnostics-showcase/diagnostics-showcase.docx) → Generated Typst: [`diagnostics-showcase.typ`](examples/diagnostics-showcase/diagnostics-showcase.typ) · JSON report: [`diagnostics-showcase.report.json`](examples/diagnostics-showcase/diagnostics-showcase.report.json)

```typst
// [docx] Word Table of Contents (TOC) field rendered as static cached text. (TOC \b "appendix_scope" \o "1-2")
// Option: Replace the static list with `#outline()` for an automatic, live Typst table of contents.

Appendix A — Legacy Schemas .... 4

= 2\. Legacy Windows Metafile (WMF)

// [docx] Legacy Windows metafile (WMF/EMF) image is unsupported in pure Typst/WASM and was omitted. (legacy-diagram.wmf)
// Option: Convert the WMF/EMF file externally to SVG or PNG, then insert `#image("assets/<name>.svg")`.
```

## Workspace Crates

| Crate | Purpose |
| --- | --- |
| `crates/docx2typst-core` | Pure-Rust, `wasm32-unknown-unknown`-compatible converter library |
| `crates/docx2typst-cli` | Fast native CLI (`convert` and parallel `batch` commands) |
| `crates/docx2typst-wasm` | `wasm-bindgen` browser bindings + drag-and-drop `demo/index.html` |

## Quick Start

### CLI
```bash
cargo run --release -p docx2typst-cli -- convert examples/quarterly-report/quarterly-report.docx -o output.typ --comments inline
```

Comment modes:
- `--comments inline` *(default)* — compact top-of-file summary + deduplicated inline `// [docx]` warnings and Typst options right above affected elements.
- `--comments summary` — top-of-file summary comment only.
- `--comments none` — clean `.typ` with no comments (structured diagnostics still available via `--json-report`).

### Rust Library
```rust
use docx2typst_core::{Options, convert};

let bytes = std::fs::read("report.docx")?;
let output = convert(&bytes, &Options::default())?;
println!("{}", output.typst);
for diag in &output.diagnostics {
    eprintln!("[{}] {}: {}", diag.code.as_str(), diag.message, diag.typst_option);
}
```

### Browser (WebAssembly)
```bash
wasm-pack build crates/docx2typst-wasm --target web --out-dir demo/pkg --release
```

```js
import init, { convertDocx } from "./pkg/docx2typst_wasm.js";
await init();
const { typst, assets, diagnostics, metadata } = convertDocx(uint8Array, {
  comments: "inline",
  sourceName: "report.docx",
});
```

## Testing

Run the full Rust test suite and compile the generated Typst fixtures:

```bash
cargo test --locked --workspace
uv run crates/docx2typst-core/tests/compile_fixtures.py
```

## License

Dual-licensed under MIT (`LICENSE-MIT`) or Apache-2.0.
