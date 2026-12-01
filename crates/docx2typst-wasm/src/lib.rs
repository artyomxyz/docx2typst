//! WebAssembly (`wasm-bindgen`) entry points for running `docx2typst` directly in the browser.

use docx2typst_core::{CommentMode, ConversionOutput, Options, VERSION, convert};
use js_sys::{Object, Reflect, Uint8Array};
use serde::Deserialize;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(typescript_custom_section)]
const TS_TYPES: &str = r#"
export type CommentMode = "inline" | "summary" | "none";

export type DiagnosticSeverity = "info" | "warning";

export interface ConvertOptions {
  /** Directory prefix used in `#image("<assetDir>/...")` references. Default: `"assets"`. */
  assetDir?: string;
  /** Controls diagnostic/option comments emitted into the generated `.typ` source. Default: `"inline"`. */
  comments?: CommentMode;
  /** Optional source file name shown in the top-of-file header comment. */
  sourceName?: string | null;
  /** Emit `#set page(...)` geometry (margins, paper size, headers/footers). Default: `true`. */
  emitPageSetup?: boolean;
  /** Emit document-level `#set text(...)` and `#set par(...)` typography defaults. Default: `true`. */
  emitTypography?: boolean;
  /** Snake-case alias for `assetDir`. */
  asset_dir?: string;
  /** Snake-case alias for `sourceName`. */
  source_name?: string | null;
  /** Snake-case alias for `emitPageSetup`. */
  emit_page_setup?: boolean;
  /** Snake-case alias for `emitTypography`. */
  emit_typography?: boolean;
}

export interface Diagnostic {
  code: string;
  severity: DiagnosticSeverity;
  message: string;
  typst_option: string;
  detail?: string;
  count: number;
}

export interface DocumentMetadata {
  converter_version: string;
  sections: number;
  assets: number;
  compatibility_mode: number;
  default_font?: string | null;
  default_lang?: string | null;
  diagnostic_count: number;
}

export interface ConvertResult {
  typst: string;
  assets: Record<string, Uint8Array>;
  diagnostics: Diagnostic[];
  metadata: DocumentMetadata;
}
"#;

/// JavaScript/TypeScript options DTO supporting both `camelCase` and `snake_case` keys
/// while rejecting unknown fields instead of silently falling back to defaults.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct WasmOptions {
    #[serde(rename = "assetDir", alias = "asset_dir")]
    asset_dir: Option<String>,
    comments: Option<CommentMode>,
    #[serde(rename = "sourceName", alias = "source_name")]
    source_name: Option<String>,
    #[serde(rename = "emitPageSetup", alias = "emit_page_setup")]
    emit_page_setup: Option<bool>,
    #[serde(rename = "emitTypography", alias = "emit_typography")]
    emit_typography: Option<bool>,
}

impl WasmOptions {
    fn into_options(self) -> Options {
        let mut opts = Options::default();
        if let Some(asset_dir) = self.asset_dir {
            opts.asset_dir = asset_dir;
        }
        if let Some(comments) = self.comments {
            opts.comments = comments;
        }
        if let Some(source_name) = self.source_name {
            opts.source_name = Some(source_name);
        }
        if let Some(emit_page_setup) = self.emit_page_setup {
            opts.emit_page_setup = emit_page_setup;
        }
        if let Some(emit_typography) = self.emit_typography {
            opts.emit_typography = emit_typography;
        }
        opts
    }
}

/// Return the `docx2typst` converter version string.
#[wasm_bindgen(js_name = converterVersion)]
pub fn converter_version() -> String {
    VERSION.to_string()
}

/// Convert raw `.docx` bytes (`Uint8Array`) directly in the browser into a [`ConvertResult`]:
/// ```ts
/// {
///   typst: string,
///   assets: Record<string, Uint8Array>,
///   diagnostics: Diagnostic[],
///   metadata: DocumentMetadata,
/// }
/// ```
#[wasm_bindgen(js_name = convertDocx, unchecked_return_type = "ConvertResult")]
pub fn convert_docx(
    docx_bytes: &[u8],
    #[wasm_bindgen(unchecked_optional_param_type = "ConvertOptions | null")] options: Option<
        JsValue,
    >,
) -> Result<JsValue, JsValue> {
    let opts = match options {
        None => Options::default(),
        Some(val) if val.is_undefined() || val.is_null() => Options::default(),
        Some(val) => {
            let wasm_opts: WasmOptions = serde_wasm_bindgen::from_value(val)
                .map_err(|e| JsValue::from_str(&format!("invalid options: {e}")))?;
            wasm_opts.into_options()
        }
    };

    let ConversionOutput {
        typst,
        assets,
        diagnostics,
        metadata,
    } = convert(docx_bytes, &opts).map_err(|e| JsValue::from_str(&e.to_string()))?;

    let result = Object::new();
    Reflect::set(&result, &"typst".into(), &JsValue::from_str(&typst))?;
    drop(typst);

    let assets_obj = Object::create(JsValue::NULL.unchecked_ref::<Object>());
    for (name, bytes) in assets {
        let arr = Uint8Array::from(bytes.as_slice());
        drop(bytes);
        Reflect::set(&assets_obj, &JsValue::from_str(&name), &arr.into())?;
    }
    Reflect::set(&result, &"assets".into(), &assets_obj.into())?;

    let diags_js = serde_wasm_bindgen::to_value(&diagnostics)
        .map_err(|e| JsValue::from_str(&e.to_string()))?;
    drop(diagnostics);
    Reflect::set(&result, &"diagnostics".into(), &diags_js)?;

    let meta_js =
        serde_wasm_bindgen::to_value(&metadata).map_err(|e| JsValue::from_str(&e.to_string()))?;
    drop(metadata);
    Reflect::set(&result, &"metadata".into(), &meta_js)?;

    Ok(result.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_object_uses_core_defaults() {
        let parsed: WasmOptions = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed.into_options(), Options::default());
    }

    #[test]
    fn camel_case_options_deserialize() {
        let parsed: WasmOptions = serde_json::from_str(
            r#"{
                "assetDir": "media",
                "comments": "summary",
                "sourceName": "report.docx",
                "emitPageSetup": false,
                "emitTypography": false
            }"#,
        )
        .unwrap();
        assert_eq!(
            parsed.into_options(),
            Options {
                asset_dir: "media".to_string(),
                comments: CommentMode::Summary,
                source_name: Some("report.docx".to_string()),
                emit_page_setup: false,
                emit_typography: false,
            }
        );
    }

    #[test]
    fn snake_case_options_deserialize() {
        let parsed: WasmOptions = serde_json::from_str(
            r#"{
                "asset_dir": "images",
                "comments": "none",
                "source_name": "legacy.docx",
                "emit_page_setup": false,
                "emit_typography": true
            }"#,
        )
        .unwrap();
        assert_eq!(
            parsed.into_options(),
            Options {
                asset_dir: "images".to_string(),
                comments: CommentMode::None,
                source_name: Some("legacy.docx".to_string()),
                emit_page_setup: false,
                emit_typography: true,
            }
        );
    }

    #[test]
    fn null_fields_fall_back_to_defaults() {
        let parsed: WasmOptions = serde_json::from_str(
            r#"{
                "assetDir": null,
                "comments": null,
                "sourceName": null,
                "emitPageSetup": null,
                "emitTypography": null
            }"#,
        )
        .unwrap();
        assert_eq!(parsed.into_options(), Options::default());
    }

    #[test]
    fn unknown_field_is_rejected() {
        let err = serde_json::from_str::<WasmOptions>(r#"{"assetDirectory": "img"}"#).unwrap_err();
        assert!(err.to_string().contains("unknown field"));
    }

    #[test]
    fn duplicate_alias_is_rejected() {
        let err =
            serde_json::from_str::<WasmOptions>(r#"{"assetDir": "a", "asset_dir": "b"}"#)
                .unwrap_err();
        assert!(err.to_string().contains("duplicate field"));
    }

    #[test]
    fn invalid_comment_mode_is_rejected() {
        let err = serde_json::from_str::<WasmOptions>(r#"{"comments": "verbose"}"#).unwrap_err();
        assert!(err.to_string().contains("unknown variant"));
    }

    #[test]
    fn version_matches_core() {
        assert_eq!(converter_version(), VERSION);
    }
}
