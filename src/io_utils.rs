// src/io_utils.rs
use crate::cli::ExportFormat;
use anyhow::Result;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use tokio::fs;

fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Sanitizes a target string (e.g. "192.168.1.0/24" or "a.com,b.com") for safe use in a filename.
pub fn sanitize_filename_part(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_underscore = false;
    for ch in input.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' {
            out.push(ch);
            prev_underscore = false;
        } else if !prev_underscore {
            out.push('_');
            prev_underscore = true;
        }
    }
    let trimmed = out.trim_matches(|c| c == '_' || c == '.');
    if trimmed.is_empty() {
        "results".to_string()
    } else {
        trimmed.chars().take(64).collect()
    }
}

/// Resolves the output path from an optional explicit `--output` path, an optional configured
/// `output_dir`, the target label, and the chosen export format.
pub fn resolve_output_path(
    explicit_output: Option<&Path>,
    output_dir: Option<&Path>,
    target_label: &str,
    format: ExportFormat,
) -> PathBuf {
    let default_filename = format!(
        "scan_{}.{}",
        sanitize_filename_part(target_label),
        format.extension()
    );

    if let Some(path) = explicit_output {
        if path.is_dir() {
            return path.join(default_filename);
        }
        return path.to_path_buf();
    }

    match output_dir {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(default_filename),
        _ => PathBuf::from(default_filename),
    }
}

/// Formats scan results into plain text (targets sorted alphabetically).
pub fn make_txt(results: &HashMap<String, Vec<(u16, bool)>>) -> String {
    let mut targets: Vec<&String> = results.keys().collect();
    targets.sort();

    let mut out = String::new();
    for target in targets {
        let vec = &results[target];
        out.push_str(&format!("Scan for: {}\n\n", target));
        for (port, open) in vec {
            out.push_str(&format!(
                "Port {}: {}\n",
                port,
                if *open { "open" } else { "closed" }
            ));
        }
        out.push('\n');
    }
    out
}

/// Formats scan results into HTML (targets sorted alphabetically, HTML-escaped).
pub fn make_html(results: &HashMap<String, Vec<(u16, bool)>>) -> String {
    use chrono::Local;
    let mut targets: Vec<&String> = results.keys().collect();
    targets.sort();

    let mut html = String::new();
    html.push_str(r#"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Portscan</title><style>body{font-family:Segoe UI,Arial,sans-serif;margin:20px}table{border-collapse:collapse;width:100%}th,td{padding:8px;border-bottom:1px solid #ddd}th{background:#0078d4;color:#fff}</style></head><body>"#);
    for target in targets {
        let vec = &results[target];
        html.push_str(&format!(
            "<h2>Scan results for {}</h2>",
            escape_html(target)
        ));
        html.push_str("<table><thead><tr><th>Port</th><th>Status</th></tr></thead><tbody>");
        for (port, open) in vec {
            let status = if *open {
                "<span style=\"color:#008000;font-weight:bold\">Open</span>"
            } else {
                "<span style=\"color:#c00;font-weight:bold\">Closed</span>"
            };
            html.push_str(&format!("<tr><td>{}</td><td>{}</td></tr>", port, status));
        }
        html.push_str("</tbody></table>");
    }
    html.push_str(&format!(
        "<footer>Generated at {}</footer></body></html>",
        Local::now().format("%Y-%m-%d %H:%M:%S")
    ));
    html
}

/// Export results according to chosen format and output path.
/// Uses async fs for txt/html and spawn_blocking for zip creation.
/// Returns the path of the written file.
pub async fn export_results(
    results: &HashMap<String, Vec<(u16, bool)>>,
    format: ExportFormat,
    explicit_output: Option<&Path>,
    output_dir: Option<&Path>,
    target_label: &str,
) -> Result<PathBuf> {
    let out_path = resolve_output_path(explicit_output, output_dir, target_label, format);

    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).await?;
    }

    match format {
        ExportFormat::Txt => {
            let txt = make_txt(results);
            fs::write(&out_path, txt).await?;
        }
        ExportFormat::Html => {
            let html = make_html(results);
            fs::write(&out_path, html).await?;
        }
        ExportFormat::Zip => {
            let txt = make_txt(results);
            let html = make_html(results);
            let zip_path = out_path.clone();
            let stem = out_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("scan")
                .to_string();

            tokio::task::spawn_blocking(move || -> Result<()> {
                let file = std::fs::File::create(&zip_path)?;
                let mut zip = zip::ZipWriter::new(file);
                let options = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated);
                zip.start_file(format!("{}.txt", stem), options)?;
                zip.write_all(txt.as_bytes())?;
                zip.start_file(format!("{}.html", stem), options)?;
                zip.write_all(html.as_bytes())?;
                zip.finish()?;
                Ok(())
            })
            .await??;
        }
    }

    Ok(out_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_filename_handles_cidr_and_special_chars() {
        assert_eq!(sanitize_filename_part("192.168.1.0/24"), "192.168.1.0_24");
        assert_eq!(sanitize_filename_part("127.0.0.1"), "127.0.0.1");
        assert_eq!(sanitize_filename_part("///"), "results");
    }

    #[test]
    fn resolve_output_path_derives_name_from_target_and_format() {
        let p = resolve_output_path(None, None, "192.168.1.0/24", ExportFormat::Html);
        assert_eq!(p, PathBuf::from("scan_192.168.1.0_24.html"));

        let explicit = Path::new("/tmp/custom_report.zip");
        let p2 = resolve_output_path(Some(explicit), None, "127.0.0.1", ExportFormat::Zip);
        assert_eq!(p2, PathBuf::from("/tmp/custom_report.zip"));

        let p3 = resolve_output_path(
            None,
            Some(Path::new("/tmp/scans")),
            "127.0.0.1",
            ExportFormat::Txt,
        );
        assert_eq!(p3, PathBuf::from("/tmp/scans/scan_127.0.0.1.txt"));
    }

    #[test]
    fn make_html_escapes_target_name() {
        let mut map = HashMap::new();
        map.insert("<script>".to_string(), vec![(80, true)]);
        let html = make_html(&map);
        assert!(html.contains("&lt;script&gt;"));
        assert!(!html.contains("<h2>Scan results for <script>"));
    }
}
