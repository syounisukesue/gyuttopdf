use crate::*;

// ---------- Input version and subset claim detection, conversion warnings ----------

/// Return the input header version and the subset conformance claims in XMP.
pub(crate) fn detect_input(doc: &Document, bytes: &[u8]) -> (String, Vec<String>) {
  let version = bytes
    .get(5..8)
    .map(|v| String::from_utf8_lossy(v).to_string())
    .unwrap_or_default();
  let mut claims = Vec::new();
  if let Some(xmp) = metadata_text(doc) {
    for (key, label) in [
      ("pdfaid:part", "PDF/A"),
      ("pdfxid:GTS_PDFXVersion", "PDF/X"),
      ("pdfuaid:part", "PDF/UA"),
    ] {
      if xmp.contains(key) {
        claims.push(label.to_string());
      }
    }
  }
  (version, claims)
}

fn metadata_text(doc: &Document) -> Option<String> {
  let catalog_id = doc.trailer.get(b"Root").ok()?.as_reference().ok()?;
  let catalog = doc.objects.get(&catalog_id)?.as_dict().ok()?;
  let meta_id = catalog.get(b"Metadata").ok()?.as_reference().ok()?;
  let stream = doc.objects.get(&meta_id)?.as_stream().ok()?;
  let plain = decompress_stream_limited(stream, MAX_STREAM_DECOMPRESSED_BYTES).ok()?;
  Some(String::from_utf8_lossy(&plain).to_string())
}

/// Remove subset conformance declarations from XMP that the output does not
/// claim. Returns how many were removed.
pub(crate) fn strip_subset_claims(doc: &mut Document, keep: Option<Subset>) -> usize {
  let Some(catalog_id) = doc
    .trailer
    .get(b"Root")
    .ok()
    .and_then(|o| o.as_reference().ok())
  else {
    return 0;
  };
  let Some(meta_id) = doc
    .objects
    .get(&catalog_id)
    .and_then(|o| o.as_dict().ok())
    .and_then(|c| c.get(b"Metadata").ok())
    .and_then(|o| o.as_reference().ok())
  else {
    return 0;
  };
  let Some(stream) = doc
    .objects
    .get(&meta_id)
    .and_then(|o| o.as_stream().ok())
    .cloned()
  else {
    return 0;
  };
  let Ok(plain) = decompress_stream_limited(&stream, MAX_STREAM_DECOMPRESSED_BYTES) else {
    return 0;
  };
  let mut text = String::from_utf8_lossy(&plain).to_string();
  let mut removed = 0;
  for (prefix, subset) in [
    ("pdfaid:", Subset::PdfA2b),
    ("pdfxid:", Subset::PdfX4),
    ("pdfuaid:", Subset::PdfUa1),
  ] {
    if keep == Some(subset) || !text.contains(prefix) {
      continue;
    }
    // Drop both the attribute form and the element form.
    text = remove_xmp_entries(&text, prefix);
    removed += 1;
  }
  if removed > 0
    && let Some(s) = doc
      .objects
      .get_mut(&meta_id)
      .and_then(|o| o.as_stream_mut().ok())
  {
    s.set_plain_content(text.into_bytes());
  }
  removed
}

fn remove_xmp_entries(text: &str, prefix: &str) -> String {
  let mut out = String::with_capacity(text.len());
  let mut rest = text;
  while let Some(pos) = rest.find(prefix) {
    // Attribute form: pdfaid:part="2", or element form: <pdfaid:part>2</pdfaid:part>
    let before = &rest[..pos];
    let after = &rest[pos..];
    if let Some(stripped) = before.strip_suffix('<') {
      // Element form
      let close = format!("</{}", &after[..after.find('>').unwrap_or(0)]);
      if let Some(end) = after.find(&close) {
        let end = end + close.len() + 1;
        out.push_str(stripped);
        rest = &after[end.min(after.len())..];
        continue;
      }
    }
    if let Some(eq) = after.find('=') {
      let tail = &after[eq + 1..];
      if let Some(q) = tail.chars().next()
        && (q == '"' || q == '\'')
        && let Some(endq) = tail[1..].find(q)
      {
        out.push_str(before);
        rest = &tail[1 + endq + 1..];
        continue;
      }
    }
    // Leave unrecognized shapes as they are and move on.
    out.push_str(&rest[..pos + prefix.len()]);
    rest = &rest[pos + prefix.len()..];
  }
  out.push_str(rest);
  out
}

/// Convert BrotliDecode input streams back to Flate. Returns how many.
pub(crate) fn decode_brotli_input(doc: &mut Document) -> usize {
  let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
  let mut done = 0;
  for id in ids {
    let Some(stream) = doc
      .objects
      .get(&id)
      .and_then(|o| o.as_stream().ok())
      .cloned()
    else {
      continue;
    };
    let filters = filter_names(&stream);
    if filters.len() != 1 || filters[0] != b"BrotliDecode" {
      continue;
    }
    let Ok(plain) = decompress_brotli_limited(&stream.content, MAX_STREAM_DECOMPRESSED_BYTES)
    else {
      continue;
    };
    if let Some(s) = doc
      .objects
      .get_mut(&id)
      .and_then(|o| o.as_stream_mut().ok())
    {
      s.dict.remove(b"DecodeParms");
      s.dict.set("Filter", Object::Name(b"FlateDecode".to_vec()));
      s.set_content(flate(&plain));
      done += 1;
    }
  }
  done
}

/// Check for features unusable at the given PDF version; return warnings.
pub(crate) fn audit_version(doc: &Document, compat: &str) -> Vec<String> {
  let mut warnings = Vec::new();
  let has = |name: &[u8]| {
    doc.objects.values().any(|o| match o {
      Object::Stream(s) => filter_names(s).iter().any(|f| f == name),
      _ => false,
    })
  };
  let below = |v: &str| compat < v;
  if below("1.5") && has(b"JPXDecode") {
    warnings.push(crate::msg!("convert.jpx_compat", compat));
  }
  if below("1.4") && has(b"JBIG2Decode") {
    warnings.push(crate::msg!("convert.jbig2_compat", compat));
  }
  warnings
}

/// Build a process-specific temporary file path in the output folder.
pub(crate) fn default_output(input: &std::path::Path) -> std::path::PathBuf {
  let stem = input.file_stem().unwrap_or_default().to_string_lossy();
  input.with_file_name(format!("{stem}.gyutto.pdf"))
}

pub(crate) fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
  match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
    (Ok(x), Ok(y)) => x == y,
    _ => a == b,
  }
}

pub(crate) fn temp_output_path(output: &std::path::Path) -> std::path::PathBuf {
  let name = output.file_name().unwrap_or_default().to_string_lossy();
  output.with_file_name(format!("{name}.{}.tmp", std::process::id()))
}

/// Check whether Ghostscript can be found, without starting it.
/// For --analyze; returns the found path and a source code.
pub(crate) fn ghostscript_status() -> (bool, Option<String>, &'static str) {
  if let Some(p) = std::env::var_os("GYUTTOPDF_GS") {
    let path = std::path::PathBuf::from(&p);
    return (
      path.is_file(),
      Some(path.display().to_string()),
      "environment",
    );
  }
  let names: &[&str] = if cfg!(windows) {
    &["gs.exe", "gswin64c.exe", "gswin32c.exe", "gs", "gswin64c", "gswin32c"]
  } else {
    &["gs"]
  };
  if let Some(paths) = std::env::var_os("PATH") {
    for dir in std::env::split_paths(&paths) {
      for name in names {
        let candidate = dir.join(name);
        if candidate.is_file() {
          return (true, Some(candidate.display().to_string()), "path");
        }
      }
    }
  }
  (false, None, "not_found")
}

/// Write to a temporary file, sync_all, then rename atomically. On failure,
/// remove the temporary file.
pub(crate) fn write_atomic(output: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
  let tmp = temp_output_path(output);
  let result = (|| -> std::io::Result<()> {
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, output)
  })();
  if let Err(e) = result {
    let _ = std::fs::remove_file(&tmp);
    return Err(crate::msg!("main.cannot_write", output.display(), e));
  }
  Ok(())
}

/// Hand the file to the installed Ghostscript for redistillation.
/// gs itself is not bundled; it is only called as an external program.
pub(crate) fn run_via_gs(opts: &Opts, output: &std::path::Path) -> Result<(), String> {
  // Scoop creates a gs shim as an alias for gswin64c. With the official
  // installer, gswin64c is often on PATH, so try the candidates in order on
  // Windows.
  let candidates: Vec<std::path::PathBuf> = match opts
    .gs_path
    .clone()
    .or_else(|| std::env::var_os("GYUTTOPDF_GS").map(std::path::PathBuf::from))
  {
    Some(p) => vec![p],
    None if cfg!(windows) => vec!["gs".into(), "gswin64c".into(), "gswin32c".into()],
    None => vec!["gs".into()],
  };
  let mut gs_args: Vec<std::ffi::OsString> = vec![
    "-q".into(),
    "-dBATCH".into(),
    "-dNOPAUSE".into(),
    "-sDEVICE=pdfwrite".into(),
  ];
  let settings = match opts.preset.as_str() {
    "print" => "/printer",
    "archive" => "/prepress",
    "strong" | "redistill" | "web" => "/ebook",
    _ => "/ebook",
  };
  gs_args.push(format!("-dPDFSETTINGS={settings}").into());
  let compat = opts.compat.as_deref().unwrap_or("1.7");
  gs_args.push(format!("-dCompatibilityLevel={compat}").into());
  let dpi = if opts.dpi > 0.0 { opts.dpi } else { 300.0 };
  for kind in ["Color", "Gray", "Mono"] {
    gs_args.push(format!("-d{kind}ImageResolution={dpi}").into());
    gs_args.push(format!("-dDownsample{kind}Images=true").into());
  }
  gs_args.push(format!("-dJPEGQ={}", opts.quality).into());
  match opts.color {
    Some(ColorTarget::Gray) => gs_args.push("-sColorConversionStrategy=Gray".into()),
    Some(ColorTarget::Cmyk) => gs_args.push("-sColorConversionStrategy=CMYK".into()),
    Some(ColorTarget::Rgb) => gs_args.push("-sColorConversionStrategy=RGB".into()),
    Some(ColorTarget::Mono) => {
      return Err(crate::msg!("cli.mono_via_gs_conflict"));
    }
    None => {}
  }
  if opts.brotli {
    gs_args.push("-dUseBrotli=true".into());
  }
  if opts.linearize {
    gs_args.push("-dFastWebView=true".into());
  }
  if let Some(pw) = &opts.password {
    gs_args.push(format!("-sPDFPassword={pw}").into());
  }
  for flag in [
    "-dCompressFonts=true",
    "-dSubsetFonts=true",
    "-dEmbedAllFonts=true",
    "-dDetectDuplicateImages=true",
  ] {
    gs_args.push(flag.into());
  }
  let mut out_arg = std::ffi::OsString::from("-sOutputFile=");
  out_arg.push(output.as_os_str());
  gs_args.push(out_arg);
  gs_args.push(opts.input.as_os_str().into());

  let mut last_not_found: Option<std::io::Error> = None;
  for gs in &candidates {
    match std::process::Command::new(gs).args(&gs_args).output() {
      Ok(out) if !out.status.success() => {
        let detail = String::from_utf8_lossy(&out.stderr);
        let detail = detail.trim();
        let suffix = if detail.is_empty() {
          String::new()
        } else {
          format!(": {detail}")
        };
        return Err(crate::msg!(
          "convert.gs_failed",
          format!("{:?}", out.status.code()),
          suffix
        ));
      }
      Ok(_) => return Ok(()),
      Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
        last_not_found = Some(e);
      }
      Err(e) => {
        return Err(crate::msg!("convert.gs_cannot_start", gs.display(), e));
      }
    }
  }
  let tried = candidates
    .iter()
    .map(|p| p.display().to_string())
    .collect::<Vec<_>>()
    .join(" / ");
  match last_not_found {
    Some(e) => Err(crate::msg!("convert.gs_not_found", tried, e)),
    None => Err(crate::msg!("convert.gs_no_candidate")),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn xmp_claims_removed() {
    let xmp = r#"<rdf:Description pdfaid:part="2" pdfaid:conformance="B"><pdfuaid:part>1</pdfuaid:part></rdf:Description>"#;
    let out = remove_xmp_entries(xmp, "pdfaid:");
    assert!(!out.contains("pdfaid:"), "{out}");
    assert!(out.contains("pdfuaid:part"));
    let out = remove_xmp_entries(&out, "pdfuaid:");
    assert!(!out.contains("pdfuaid:"), "{out}");
  }
}
