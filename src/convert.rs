use crate::*;

// ---------- 入力の版とサブセット主張の検出、変換時の警告 ----------

/// 入力ヘッダの版と、XMP にあるサブセット適合の主張を返す。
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

/// 出力側で主張しないサブセットの適合宣言を XMP から外す。外した件数を返す。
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
    // 属性形式と要素形式の両方を落とす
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
    // 属性形式: pdfaid:part="2" または要素形式: <pdfaid:part>2</pdfaid:part>
    let before = &rest[..pos];
    let after = &rest[pos..];
    if let Some(stripped) = before.strip_suffix('<') {
      // 要素形式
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
    // 形が分からないものはそのまま残して先へ進む
    out.push_str(&rest[..pos + prefix.len()]);
    rest = &rest[pos + prefix.len()..];
  }
  out.push_str(rest);
  out
}

/// BrotliDecode の入力ストリームを Flate へ戻す。戻した件数を返す。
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

/// 指定した PDF 版で使えない機能が残っていないか調べ、警告文を返す。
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
    warnings.push(format!(
      "JPEG 2000 (JPXDecode) は PDF 1.5 以降の機能だが --compat {compat} のまま残した"
    ));
  }
  if below("1.4") && has(b"JBIG2Decode") {
    warnings.push(format!(
      "JBIG2 は PDF 1.4 以降の機能だが --compat {compat} のまま残した"
    ));
  }
  warnings
}

/// 出力先と同じフォルダにプロセス固有の一時ファイルパスを作る。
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

/// Ghostscript が見つかるかどうかを、起動せずに確認する。
/// --analyze の判断材料用で、見つかったパスと出所コードを返す。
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

/// 一時ファイルへ書き込んで sync_all 後に原子的リネームする。失敗時は一時ファイルを消す。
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
    return Err(format!("{} を書けない: {e}", output.display()));
  }
  Ok(())
}

/// インストール済み Ghostscript へ渡して再蒸留する。
/// gs 本体は同梱せず、外部プログラムとして呼ぶだけである。
pub(crate) fn run_via_gs(opts: &Opts, output: &std::path::Path) -> Result<(), String> {
  // Scoop は gswin64c への別名として gs のシムを作る。公式インストーラーでは
  // gswin64c が PATH に入ることが多いため、Windows では候補を順に試す。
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
      return Err(
        "--mono は Ghostscript の色変換へ翻訳できないため --via-gs と併用できない".into(),
      );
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
        return Err(format!(
          "gs が失敗した (終了コード {:?}){suffix}",
          out.status.code()
        ));
      }
      Ok(_) => return Ok(()),
      Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
        last_not_found = Some(e);
      }
      Err(e) => {
        return Err(format!(
          "gs を起動できない ({}。--gs-path か環境変数GYUTTOPDF_GSで指定する): {e}",
          gs.display()
        ));
      }
    }
  }
  let tried = candidates
    .iter()
    .map(|p| p.display().to_string())
    .collect::<Vec<_>>()
    .join(" / ");
  match last_not_found {
    Some(e) => Err(format!(
      "gs が見つからない ({tried}。--gs-path か環境変数GYUTTOPDF_GSで指定する): {e}"
    )),
    None => Err("gs の候補がない".into()),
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
