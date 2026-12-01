# `docx2typst`

A standalone, pure-Rust **DOCX → clean, idiomatic Typst** converter built **WASM-first** so the exact same engine runs directly in the browser (no server, no OS fonts, no LibreOffice) and as a fast native CLI.

**[Try the Live Browser WASM Demo →](https://artyomxyz.github.io/docx2typst/)**

## Design Philosophy

- **Clean, editable Typst over Word-emulation hacks:** Emits standard native Typst (`= Heading`, `- item`, `+ item`, `#table(...)`, `#footnote[...]`, native math, minimal `#set` rules) without runtime shims or font-metric hacks.
- **Live tables of contents:** Word TOC fields based on heading levels or named paragraph styles become real Typst `#outline()` blocks with linked entries and live page numbers. Unsupported scopes preserve cached entries and emit a clear diagnostic.
- **Zero silent drops:** Whenever a Word feature is unsupported or approximated (WMF/EMF metafiles, cached dynamic fields, floating wrap contours, unequal column widths, etc.), `docx2typst` emits both a structured `Diagnostic` and an inline `// [docx]` comment with concrete Typst options right above the affected element.
- **WASM-first core:** `docx2typst-core` operates strictly on `&[u8]` in memory and returns `{ typst, assets, diagnostics, metadata }` with zero filesystem or subprocess dependencies.

## Creative Commons Demo Documents

The [`examples/`](examples/) directory ships three unmodified, real-world Microsoft Word `.docx` documents under open Creative Commons licenses. No pre-converted `.typ` outputs are stored in this repository — the [live WASM demo](https://artyomxyz.github.io/docx2typst/) fetches these raw `.docx` files, converts them live in WebAssembly via `docx2typst-wasm`, and renders a live document preview in-browser via Typst WASM (`@myriaddreamin/typst.ts`).

| Sample | Original Document & Author | Features Exercised | License |
| --- | --- | --- | --- |
| [`refuge4-climate-model.docx`](examples/refuge4-climate-model.docx) | *REFUGE4 – A simplified climate model*, Tomi J. Lindroos (VTT Finland) · [Zenodo](https://zenodo.org/records/18094765) | Live `#outline()` TOC, 58 OMML equations, 9 tables, footnotes, WMF & field diagnostics | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| [`county-health-rankings-data.docx`](examples/county-health-rankings-data.docx) | *County Health Rankings & Roadmaps Relational Data*, UW–Madison Population Health Institute · [Zenodo](https://zenodo.org/records/18332002) | 13 structured tables, extracted PNG header/footer assets, nested lists, styled headings | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| [`psu-academic-two-column.docx`](examples/psu-academic-two-column.docx) | *Open Publishing Journal Article Template: Academic Two Column*, Julian Luck (Penn State University Libraries) · [Zenodo](https://zenodo.org/records/15800622) | Two-column `#columns(2)` layout, footnotes, odd/even headers & footers, layout diagnostics | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) |

See [`examples/ATTRIBUTION.md`](examples/ATTRIBUTION.md) for full provenance, DOIs, and checksums.

## Workspace Crates

| Crate | Purpose |
| --- | --- |
| `crates/docx2typst-core` | Pure-Rust, `wasm32-unknown-unknown`-compatible converter library |
| `crates/docx2typst-cli` | Fast native CLI (`convert` and parallel `batch` commands) |
| `crates/docx2typst-wasm` | `wasm-bindgen` browser bindings + minimal drag-and-drop `demo/index.html` |

## Quick Start

### CLI
```bash
cargo run --release -p docx2typst-cli -- convert examples/refuge4-climate-model.docx -o output.typ --comments inline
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

Dual-licensed under MIT (`LICENSE-MIT`) or Apache-2.0. Sample documents in [`examples/`](examples/) retain their respective Creative Commons licenses (see [`examples/ATTRIBUTION.md`](examples/ATTRIBUTION.md)).
