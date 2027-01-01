use crate::*;

pub(crate) fn validate(o: &mut Opts, seen: &[&str]) -> Result<(), String> {
  let has = |f: &str| seen.contains(&f);
  let colors = ["gray", "rgb", "cmyk", "mono"]
    .iter()
    .filter(|f| has(f))
    .count();
  if colors > 1 {
    return Err(crate::msg!("cli.colors_one"));
  }
  if has("mono-threshold") {
    if o.color != Some(ColorTarget::Mono) {
      return Err(crate::msg!("cli.mono_threshold_requires_mono"));
    }
    if !o.mono_threshold.is_finite() || !(0.0..=1.0).contains(&o.mono_threshold) {
      return Err(crate::msg!("cli.mono_threshold_invalid"));
    }
  }
  if has("password") && has("password-env") {
    return Err(crate::msg!("cli.password_conflict"));
  }
  if has("mono-dither") && o.color != Some(ColorTarget::Mono) {
    return Err(crate::msg!("cli.mono_dither_requires_mono"));
  }
  for (a, b) in [
    ("strip-structure", "keep-structure"),
    ("strip-hinting", "keep-hinting"),
    ("linearize", "no-linearize"),
    ("brotli", "no-brotli"),
    ("zopfli", "no-zopfli"),
    ("inline-forms", "no-inline-forms"),
  ] {
    if has(a) && has(b) {
      return Err(crate::msg!("cli.mutually_exclusive", a, b));
    }
  }
  if o.gs_path.is_some() && !o.best && o.chain.is_none() && !o.analyze {
    o.via_gs = true;
  }
  if o.analyze {
    if o.best || o.chain.is_some() || has("via-gs") || o.gs_path.is_some() {
      return Err(
        crate::msg!("cli.analyze_conflict_trials"),
      );
    }
    if o.output.is_some() {
      return Err(crate::msg!("cli.analyze_output_conflict"));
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
        crate::msg!("cli.chain_invalid"),
      );
    }
    if o.best || has("via-gs") {
      return Err(crate::msg!("cli.chain_conflict"));
    }
    if o.color == Some(ColorTarget::Mono) && stages.contains(&"gs") {
      return Err(
        crate::msg!("cli.mono_chain_gs_conflict"),
      );
    }
  }
  if o.best && has("via-gs") {
    return Err(crate::msg!("cli.best_via_gs_conflict"));
  }
  if o.best || o.chain.is_some() {
    if has("preset") || has("quality") || has("dpi") {
      return Err(crate::msg!("cli.best_chain_preset_conflict"));
    }
    if o.strict {
      return Err(
        crate::msg!("cli.best_chain_strict_conflict"),
      );
    }
    if o.pdfa || o.subset.is_some() || o.brotli {
      return Err(crate::msg!("cli.best_chain_subset_conflict"));
    }
  }
  if o.via_gs && !has("pdfa") && o.subset.is_none() {
    o.pdfa = false;
  }
  if o.via_gs && (o.pdfa || o.subset.is_some()) {
    return Err(crate::msg!("cli.via_gs_subset_conflict"));
  }
  if o.via_gs && o.color == Some(ColorTarget::Mono) {
    return Err(crate::msg!("cli.mono_via_gs_conflict"));
  }
  if o.via_gs && (o.flatten || o.strip_annotations || o.strip_javascript || o.strip_attachments) {
    return Err(crate::msg!("cli.via_gs_annotation_conflict"));
  }
  if o.aggressive && !o.inline_forms {
    return Err(crate::msg!("cli.aggressive_inline_conflict"));
  }
  if o.flatten && o.strip_annotations {
    return Err(crate::msg!("cli.flatten_strip_conflict"));
  }
  if !o.dpi.is_finite() || o.dpi < 0.0 {
    return Err(crate::msg!("cli.dpi_nonnegative"));
  }
  match o.subset {
    Some(Subset::PdfA2b) => {
      o.pdfa = true;
      o.keep_metadata = true;
      if matches!(o.compat.as_deref(), Some(v) if v != "1.7") {
        return Err(crate::msg!("cli.pdfa2b_compat"));
      }
    }
    Some(Subset::PdfX4) => {
      if matches!(
        o.color,
        Some(ColorTarget::Gray | ColorTarget::Rgb | ColorTarget::Mono)
      ) {
        return Err(crate::msg!("cli.pdfx4_color_conflict"));
      }
      o.color = Some(ColorTarget::Cmyk);
      o.keep_metadata = true;
      if matches!(o.compat.as_deref(), Some(v) if v != "1.6") {
        return Err(crate::msg!("cli.pdfx4_compat"));
      }
    }
    Some(Subset::PdfUa1) => {
      if o.strip_structure {
        return Err(
          crate::msg!("cli.pdfua1_structure_conflict"),
        );
      }
      o.keep_metadata = true;
      if matches!(o.compat.as_deref(), Some(v) if v != "1.7") {
        return Err(crate::msg!("cli.pdfua1_compat"));
      }
    }
    None => {}
  }
  if o.pdfa && o.brotli {
    return Err(
      crate::msg!("cli.pdfa_brotli_conflict"),
    );
  }
  if o.subset.is_some() && o.brotli {
    return Err(crate::msg!("cli.subset_brotli_conflict"));
  }
  if o.brotli {
    if matches!(o.compat.as_deref(), Some(v) if v != "2.0") {
      return Err(crate::msg!("cli.brotli_compat"));
    }
    match o.target {
      Target::Acrobat => {
        return Err(
          crate::msg!("cli.brotli_target_acrobat"),
        );
      }
      Target::PdfJs => {
        return Err(
          crate::msg!("cli.brotli_target_pdfjs"),
        );
      }
      Target::Pdfium => {
        return Err(
          crate::msg!("cli.brotli_target_pdfium"),
        );
      }
      Target::Any | Target::Sumatra => {}
    }
  }
  if o.json && !o.analyze {
    return Err(crate::msg!("cli.json_requires_analyze"));
  }
  if o.subset_form_fonts && !o.fonts {
    return Err(crate::msg!("cli.subset_form_fonts_conflict"));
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
