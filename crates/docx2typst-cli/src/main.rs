//! Command-line interface for `docx2typst`.

use clap::{Parser, Subcommand, ValueEnum};
use docx2typst_core::{CommentMode, Options, convert};
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

#[derive(Debug, Parser)]
#[command(name = "docx2typst", version, about = "Convert DOCX files to clean, idiomatic, editable Typst")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliCommentMode {
    Inline,
    Summary,
    None,
}

impl From<CliCommentMode> for CommentMode {
    fn from(v: CliCommentMode) -> Self {
        match v {
            CliCommentMode::Inline => CommentMode::Inline,
            CliCommentMode::Summary => CommentMode::Summary,
            CliCommentMode::None => CommentMode::None,
        }
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Convert a single `.docx` file to `.typ` (and extracted assets).
    Convert {
        /// Input `.docx` file path.
        input: PathBuf,
        /// Output `.typ` file path (defaults to `<input_stem>.typ`).
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Relative directory name for extracted image assets.
        #[arg(long, default_value = "assets")]
        assets_dir: String,
        /// Diagnostic comment verbosity in generated `.typ`.
        #[arg(long, value_enum, default_value_t = CliCommentMode::Inline)]
        comments: CliCommentMode,
        /// Also write `<output>.report.json` with structured diagnostics and metadata.
        #[arg(long)]
        json_report: bool,
    },
    /// Convert a directory of `.docx` files, a JSON manifest, or a newline-separated path list in parallel.
    Batch {
        /// Directory to scan recursively, JSON array with `"file"` keys, or newline-separated path list.
        input_list: PathBuf,
        /// Optional output directory to write converted `.typ` files (if omitted, dry-run in memory).
        #[arg(short, long)]
        output_dir: Option<PathBuf>,
        /// Diagnostic comment verbosity.
        #[arg(long, value_enum, default_value_t = CliCommentMode::Inline)]
        comments: CliCommentMode,
        /// Maximum number of files to process (0 = all).
        #[arg(long, default_value_t = 0)]
        limit: usize,
    },
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Command::Convert {
            input,
            output,
            assets_dir,
            comments,
            json_report,
        } => {
            if let Err(e) = run_convert(&input, output.as_deref(), &assets_dir, comments.into(), json_report) {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
        Command::Batch {
            input_list,
            output_dir,
            comments,
            limit,
        } => {
            if let Err(e) = run_batch(&input_list, output_dir.as_deref(), comments.into(), limit) {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
        }
    }
}

fn run_convert(
    input: &Path,
    output: Option<&Path>,
    assets_dir: &str,
    comments: CommentMode,
    json_report: bool,
) -> Result<(), String> {
    let bytes = fs::read(input).map_err(|e| format!("failed to read {}: {e}", input.display()))?;
    let out_path = output
        .map(Path::to_path_buf)
        .unwrap_or_else(|| input.with_extension("typ"));
    let options = Options {
        asset_dir: assets_dir.to_string(),
        comments,
        source_name: input.file_name().map(|n| n.to_string_lossy().into_owned()),
        ..Default::default()
    };

    let result = convert(&bytes, &options).map_err(|e| e.to_string())?;

    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("failed to create dir: {e}"))?;
        }
    }
    fs::write(&out_path, &result.typst)
        .map_err(|e| format!("failed to write {}: {e}", out_path.display()))?;

    if !result.assets.is_empty() {
        let asset_root = out_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(assets_dir);
        fs::create_dir_all(&asset_root).map_err(|e| format!("failed to create assets dir: {e}"))?;
        for (name, data) in &result.assets {
            fs::write(asset_root.join(name), data)
                .map_err(|e| format!("failed to write asset {name}: {e}"))?;
        }
    }

    if json_report {
        let report_path = out_path.with_extension("report.json");
        let report = serde_json::json!({
            "metadata": result.metadata,
            "diagnostics": result.diagnostics,
        });
        let pretty = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        fs::write(&report_path, format!("{pretty}\n"))
            .map_err(|e| format!("failed to write {}: {e}", report_path.display()))?;
    }

    println!(
        "Converted {} -> {} ({} lines, {} assets, {} diagnostic types)",
        input.display(),
        out_path.display(),
        result.typst.lines().count(),
        result.assets.len(),
        result.diagnostics.len(),
    );
    Ok(())
}

fn collect_docx_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_docx_recursive(&path, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("docx"))
        {
            out.push(path);
        }
    }
}

struct DocStat {
    lines: usize,
    typst_bytes: usize,
    asset_bytes: usize,
    elapsed_us: u64,
    diag_codes: Vec<String>,
    error: Option<(String, String)>, // (category, path)
    panicked: Option<(String, String)>,
    path_str: String,
}

fn run_batch(
    input_list: &Path,
    output_dir: Option<&Path>,
    comments: CommentMode,
    limit: usize,
) -> Result<(), String> {
    let mut files: Vec<PathBuf> = if input_list.is_dir() {
        let mut found = Vec::new();
        collect_docx_recursive(input_list, &mut found);
        found.sort();
        found
    } else {
        let raw = fs::read_to_string(input_list)
            .map_err(|e| format!("failed to read {}: {e}", input_list.display()))?;
        if raw.trim_start().starts_with('[') {
            let val: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            val.as_array()
                .ok_or("expected JSON array")?
                .iter()
                .filter_map(|item| item.get("file").and_then(|f| f.as_str()).map(PathBuf::from))
                .collect()
        } else {
            raw.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(PathBuf::from)
                .collect()
        }
    };

    if limit > 0 && files.len() > limit {
        files.truncate(limit);
    }

    if let Some(dir) = output_dir {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }

    let total_files = files.len();
    let t0 = Instant::now();
    let done_count = AtomicUsize::new(0);
    let ok_count = AtomicUsize::new(0);
    let err_count = AtomicUsize::new(0);
    let panic_count = AtomicUsize::new(0);

    let stats: Vec<DocStat> = files
        .par_iter()
        .enumerate()
        .map(|(idx, path)| {
            let path_str = path.display().to_string();
            let done = done_count.fetch_add(1, Ordering::Relaxed) + 1;
            if total_files >= 25_000 && done.is_multiple_of(25_000) {
                let secs = t0.elapsed().as_secs_f64();
                eprintln!(
                    "Progress: {done}/{total_files} ({:.1}%) in {secs:.1}s ({:.0} docs/sec)",
                    (done as f64) * 100.0 / (total_files as f64),
                    (done as f64) / secs.max(0.001)
                );
            }

            let Ok(bytes) = fs::read(path) else {
                err_count.fetch_add(1, Ordering::Relaxed);
                return DocStat {
                    lines: 0,
                    typst_bytes: 0,
                    asset_bytes: 0,
                    elapsed_us: 0,
                    diag_codes: Vec::new(),
                    error: Some(("io error".to_string(), path_str.clone())),
                    panicked: None,
                    path_str,
                };
            };
            let opts = Options {
                comments,
                source_name: path.file_name().map(|n| n.to_string_lossy().into_owned()),
                ..Default::default()
            };

            let start = Instant::now();
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| convert(&bytes, &opts)));
            let elapsed_us = start.elapsed().as_micros() as u64;

            match res {
                Err(payload) => {
                    panic_count.fetch_add(1, Ordering::Relaxed);
                    let msg = payload
                        .downcast_ref::<&str>()
                        .map(|s| (*s).to_string())
                        .or_else(|| payload.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "unknown panic".to_string());
                    DocStat {
                        lines: 0,
                        typst_bytes: 0,
                        asset_bytes: 0,
                        elapsed_us,
                        diag_codes: Vec::new(),
                        error: None,
                        panicked: Some((msg, path_str.clone())),
                        path_str,
                    }
                }
                Ok(Ok(out)) => {
                    ok_count.fetch_add(1, Ordering::Relaxed);
                    if let Some(dir) = output_dir {
                        let case_dir = dir.join(format!("doc_{idx:05}"));
                        let _ = fs::create_dir_all(&case_dir);
                        let _ = fs::write(case_dir.join("document.typ"), &out.typst);
                        if !out.assets.is_empty() {
                            let assets_dir = case_dir.join(&opts.asset_dir);
                            let _ = fs::create_dir_all(&assets_dir);
                            for (name, data) in &out.assets {
                                let _ = fs::write(assets_dir.join(name), data);
                            }
                        }
                    }
                    let asset_bytes: usize = out.assets.values().map(Vec::len).sum();
                    let diag_codes = out
                        .diagnostics
                        .into_iter()
                        .map(|d| d.code.as_str().to_string())
                        .collect();
                    DocStat {
                        lines: out.typst.lines().count(),
                        typst_bytes: out.typst.len(),
                        asset_bytes,
                        elapsed_us,
                        diag_codes,
                        error: None,
                        panicked: None,
                        path_str,
                    }
                }
                Ok(Err(e)) => {
                    err_count.fetch_add(1, Ordering::Relaxed);
                    let cat = e.to_string();
                    let short_cat = cat.split(':').take(2).collect::<Vec<_>>().join(":");
                    DocStat {
                        lines: 0,
                        typst_bytes: 0,
                        asset_bytes: 0,
                        elapsed_us,
                        diag_codes: Vec::new(),
                        error: Some((short_cat, path_str.clone())),
                        panicked: None,
                        path_str,
                    }
                }
            }
        })
        .collect();

    let elapsed = t0.elapsed().as_secs_f64();
    let ok = ok_count.load(Ordering::Relaxed);
    let errs = err_count.load(Ordering::Relaxed);
    let panics = panic_count.load(Ordering::Relaxed);

    let mut line_counts: Vec<usize> = stats.iter().filter(|s| s.lines > 0).map(|s| s.lines).collect();
    line_counts.sort_unstable();
    let median_lines = line_counts.get(line_counts.len() / 2).copied().unwrap_or(0);
    let p90_lines = line_counts.get((line_counts.len() * 9) / 10).copied().unwrap_or(0);
    let p99_lines = line_counts.get((line_counts.len() * 99) / 100).copied().unwrap_or(0);

    let mut times_us: Vec<u64> = stats.iter().filter(|s| s.lines > 0).map(|s| s.elapsed_us).collect();
    times_us.sort_unstable();
    let p50_ms = times_us.get(times_us.len() / 2).copied().unwrap_or(0) as f64 / 1000.0;
    let p99_ms = times_us.get((times_us.len() * 99) / 100).copied().unwrap_or(0) as f64 / 1000.0;
    let max_ms = times_us.last().copied().unwrap_or(0) as f64 / 1000.0;

    let mut diag_totals: BTreeMap<String, usize> = BTreeMap::new();
    let mut err_totals: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut panic_list: Vec<(String, String)> = Vec::new();
    for s in &stats {
        for code in &s.diag_codes {
            *diag_totals.entry(code.clone()).or_insert(0) += 1;
        }
        if let Some((cat, p)) = &s.error {
            err_totals
                .entry(cat.clone())
                .and_modify(|(c, _)| *c += 1)
                .or_insert((1, p.clone()));
        }
        if let Some(p) = &s.panicked {
            panic_list.push(p.clone());
        }
    }

    println!(
        "Batch complete: {ok}/{total_files} succeeded ({errs} errors, {panics} panics) in {elapsed:.2}s ({:.1} docs/sec)",
        (total_files as f64) / elapsed.max(0.001)
    );
    println!(
        "Generated .typ lines: median={median_lines}, p90={p90_lines}, p99={p99_lines}"
    );
    println!("Per-doc latency: p50={p50_ms:.2}ms, p99={p99_ms:.2}ms, max={max_ms:.2}ms");

    if !panic_list.is_empty() {
        println!("\nPANICS ({}):", panic_list.len());
        for (msg, p) in panic_list.iter().take(20) {
            println!("  PANIC {p}: {msg}");
        }
    }

    if !err_totals.is_empty() {
        let mut ranked_errs: Vec<_> = err_totals.into_iter().collect();
        ranked_errs.sort_by(|a, b| b.1.0.cmp(&a.1.0));
        println!("\nError breakdown:");
        for (cat, (count, sample)) in ranked_errs.into_iter().take(15) {
            println!("  {count:6}  {cat}  (e.g. {sample})");
        }
    }

    // Top 5 slowest & top 5 largest outputs/assets (WASM safety check)
    let mut by_time: Vec<&DocStat> = stats.iter().filter(|s| s.lines > 0).collect();
    by_time.sort_by(|a, b| b.elapsed_us.cmp(&a.elapsed_us));
    println!("\nSlowest 5 conversions:");
    for s in by_time.iter().take(5) {
        println!(
            "  {:8.1} ms  {:6} lines  {:7.1} KB typ  {:7.1} MB assets  {}",
            s.elapsed_us as f64 / 1000.0,
            s.lines,
            s.typst_bytes as f64 / 1024.0,
            s.asset_bytes as f64 / (1024.0 * 1024.0),
            s.path_str
        );
    }

    let mut by_assets: Vec<&DocStat> = stats.iter().filter(|s| s.asset_bytes > 0).collect();
    by_assets.sort_by(|a, b| b.asset_bytes.cmp(&a.asset_bytes));
    if !by_assets.is_empty() {
        println!("\nLargest 5 extracted asset payloads:");
        for s in by_assets.iter().take(5) {
            println!(
                "  {:7.1} MB assets  {:6} lines  {}",
                s.asset_bytes as f64 / (1024.0 * 1024.0),
                s.lines,
                s.path_str
            );
        }
    }

    let mut ranked: Vec<_> = diag_totals.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1));
    println!("\nTop diagnostics (doc count):");
    for (code, count) in ranked.into_iter().take(15) {
        println!("  {code:44} {count:>7}");
    }
    Ok(())
}
