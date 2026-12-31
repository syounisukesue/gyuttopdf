use crate::*;

pub(crate) fn validate(o: &mut Opts, seen: &[&str]) -> Result<(), String> {
  let has = |f: &str| seen.contains(&f);
  let colors = ["gray", "rgb", "cmyk", "mono"]
    .iter()
    .filter(|f| has(f))
    .count();
  if colors > 1 {
    return Err("--gray / --rgb / --cmyk / --mono は1つだけ指定する".into());
  }
  if has("mono-threshold") {
    if o.color != Some(ColorTarget::Mono) {
      return Err("--mono-threshold は --mono と併用する".into());
    }
    if !o.mono_threshold.is_finite() || !(0.0..=1.0).contains(&o.mono_threshold) {
      return Err("--mono-threshold は 0.0〜1.0 の数値".into());
    }
  }
  if has("password") && has("password-env") {
    return Err("--password と --password-env は同時指定できない".into());
  }
  if has("mono-dither") && o.color != Some(ColorTarget::Mono) {
    return Err("--mono-dither は --mono と併用する".into());
  }
  for (a, b) in [
    ("strip-structure", "keep-structure"),
    ("strip-hinting", "keep-hinting"),
    ("linearize", "no-linearize"),
    ("brotli", "no-brotli"),
    ("inline-forms", "no-inline-forms"),
  ] {
    if has(a) && has(b) {
      return Err(format!("--{a} と --{b} は同時指定できない"));
    }
  }
  if o.gs_path.is_some() && !o.best && o.chain.is_none() && !o.analyze {
    o.via_gs = true;
  }
  if o.analyze {
    if o.best || o.chain.is_some() || has("via-gs") || o.gs_path.is_some() {
      return Err(
        "--analyze は圧縮しないため --best / --chain / --via-gs / --gs-path と併用できない".into(),
      );
    }
    if o.output.is_some() {
      return Err("--analyze はファイルを出力しないため -o と併用できない".into());
    }
  }
  if let Some(chain) = &o.chain {
    let stages: Vec<&str> = chain.split(',').collect();
    if !(2..=4).contains(&stages.len())
      || stages
        .iter()
        .any(|s| !matches!(*s, "standard" | "strong" | "redistill" | "gs"))
    {
      return Err(
        "--chain は gs,strong のように段を2〜4個、standard|strong|redistill|gs で指定する".into(),
      );
    }
    if o.best || has("via-gs") {
      return Err("--chain は --best / --via-gs と併用できない".into());
    }
    if o.color == Some(ColorTarget::Mono) && stages.contains(&"gs") {
      return Err(
        "--mono は Ghostscript の色変換へ翻訳できないため gs を含む --chain と併用できない".into(),
      );
    }
  }
  if o.best && has("via-gs") {
    return Err("--best は内部で gs も試行するため --via-gs と併用できない".into());
  }
  if o.best || o.chain.is_some() {
    if has("preset") || has("quality") || has("dpi") {
      return Err("--best / --chain は --preset / --quality / --dpi と併用できない".into());
    }
    if o.strict {
      return Err(
        "--best / --chain は構造ツリー等を落とす候補を含むため --strict と併用できない".into(),
      );
    }
    if o.pdfa || o.subset.is_some() || o.brotli {
      return Err("--best / --chain は --pdfa / --subset / --brotli と併用できない".into());
    }
  }
  if o.via_gs && !has("pdfa") && o.subset.is_none() {
    o.pdfa = false;
  }
  if o.via_gs && (o.pdfa || o.subset.is_some()) {
    return Err("--via-gs と --pdfa / --subset は併用できない".into());
  }
  if o.via_gs && o.color == Some(ColorTarget::Mono) {
    return Err("--mono は Ghostscript の色変換へ翻訳できないため --via-gs と併用できない".into());
  }
  if o.via_gs && (o.flatten || o.strip_annotations || o.strip_javascript || o.strip_attachments) {
    return Err("--via-gs では注釈やJavaScriptの扱いを指定できない (gsの再蒸留に任せる)".into());
  }
  if o.aggressive && !o.inline_forms {
    return Err("--aggressive は Form 展開の指定のため --no-inline-forms とは併用できない".into());
  }
  if o.flatten && o.strip_annotations {
    return Err("--flatten と --strip-annotations は同時指定できない (焼き込むか落とすか)".into());
  }
  if !o.dpi.is_finite() || o.dpi < 0.0 {
    return Err("--dpi は0以上の数値".into());
  }
  match o.subset {
    Some(Subset::PdfA2b) => {
      o.pdfa = true;
      o.keep_metadata = true;
      if matches!(o.compat.as_deref(), Some(v) if v != "1.7") {
        return Err("pdfa-2b は PDF 1.7 が土台のため --compat は 1.7 か未指定にする".into());
      }
    }
    Some(Subset::PdfX4) => {
      if matches!(
        o.color,
        Some(ColorTarget::Gray | ColorTarget::Rgb | ColorTarget::Mono)
      ) {
        return Err("pdfx-4 は CMYK が前提のため --gray / --rgb / --mono とは併用できない".into());
      }
      o.color = Some(ColorTarget::Cmyk);
      o.keep_metadata = true;
      if matches!(o.compat.as_deref(), Some(v) if v != "1.6") {
        return Err("pdfx-4 は PDF 1.6 が土台のため --compat は 1.6 か未指定にする".into());
      }
    }
    Some(Subset::PdfUa1) => {
      if o.strip_structure {
        return Err(
          "pdfua-1 は構造ツリーが必須のため --strip-structure / strong とは併用できない".into(),
        );
      }
      o.keep_metadata = true;
      if matches!(o.compat.as_deref(), Some(v) if v != "1.7") {
        return Err("pdfua-1 は PDF 1.7 が土台のため --compat は 1.7 か未指定にする".into());
      }
    }
    None => {}
  }
  if o.pdfa && o.brotli {
    return Err(
      "--pdfa / pdfa-2b と --brotli は併用できない (BrotliDecodeはPDF/Aで認められない)".into(),
    );
  }
  if o.subset.is_some() && o.brotli {
    return Err("--subset と --brotli は併用できない (サブセット規格にBrotliDecodeはない)".into());
  }
  if o.brotli {
    if matches!(o.compat.as_deref(), Some(v) if v != "2.0") {
      return Err("--brotli は PDF 2.0 拡張のため --compat は 2.0 か未指定にする".into());
    }
    match o.target {
      Target::Acrobat => {
        return Err(
          "--target acrobat は BrotliDecode を読めないため --brotli と併用できない".into(),
        );
      }
      Target::PdfJs => {
        return Err(
          "--target pdfjs は BrotliDecode をまだ読めないため --brotli と併用できない".into(),
        );
      }
      Target::Pdfium => {
        return Err(
          "--target pdfium は BrotliDecode が既定で無効のため --brotli と併用できない".into(),
        );
      }
      Target::Any | Target::Sumatra => {}
    }
  }
  if o.json && !o.analyze {
    return Err("--json は --analyze と併用する".into());
  }
  if o.subset_form_fonts && !o.fonts {
    return Err("--subset-form-fonts と --no-fonts は同時指定できない".into());
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use crate::cli::parse_from;
  use crate::*;

  #[test]
  fn flags_and_password_validation() {
    let o = parse_from(vec!["in.pdf".into()]).unwrap();
    assert!(!o.subset_form_fonts && !o.json && o.password.is_none());
    let o2 = parse_from(vec![
      "--subset-form-fonts".into(),
      "--password".into(),
      "secret".into(),
      "in.pdf".into(),
    ])
    .unwrap();
    assert!(o2.subset_form_fonts && o2.password.as_deref() == Some("secret"));
    assert!(
      parse_from(vec![
        "--subset-form-fonts".into(),
        "--no-fonts".into(),
        "in.pdf".into()
      ])
      .is_err()
    );
    assert!(parse_from(vec!["--json".into(), "in.pdf".into()]).is_err());
    let o3 = parse_from(vec!["--analyze".into(), "--json".into(), "in.pdf".into()]).unwrap();
    assert!(o3.analyze && o3.json);
    let o4 = parse_from(vec![
      "--mono".into(),
      "--mono-threshold".into(),
      "0.6".into(),
      "--mono-dither".into(),
      "in.pdf".into(),
    ])
    .unwrap();
    assert_eq!(o4.color, Some(ColorTarget::Mono));
    assert!((o4.mono_threshold - 0.6).abs() < 1e-9 && o4.mono_dither);
    assert!(parse_from(vec!["--mono-dither".into(), "in.pdf".into()]).is_err());
    assert!(parse_from(vec!["--mono".into(), "--via-gs".into(), "in.pdf".into()]).is_err());
  }
}
