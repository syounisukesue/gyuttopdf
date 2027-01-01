// gyuttopdf: PDF圧縮CLI。
//
// Zenn記事「【PDF圧縮】約40年続く業界標準Ghostscriptを、Rust 自前実装で抜いた話」
// (https://zenn.dev/ikora/articles/b50ca6275eddc9) で紹介された手法のうち、
// 手法を、許諾ライセンスの部品だけで実装したもの。
// Karui本体はOSSではないため、コードは一切写していない。手法の再実装である。

pub(crate) use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
pub(crate) use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

pub(crate) use flate2::Compression;
pub(crate) use flate2::write::ZlibEncoder;
pub(crate) use lopdf::content::{Content, Operation};
pub(crate) use lopdf::{Dictionary, Document, Object, ObjectId, SaveOptions, Stream};

mod analyze;
mod analyze_fonts;
mod analyze_images;
mod analyze_metrics;
mod analyze_print;
mod best;
mod cff;
mod cff_noncid;
mod cffbuild;
mod cffread;
mod cffsubset;
mod cleanup;
mod cli;
mod cli_validate;
mod color_extra;
mod content_opt;
mod content_verify;
mod convert;
mod fallback;
mod flatten;
mod fontmerge;
mod fonts;
mod form;
mod glyph_names;
mod gray;
mod guard;
mod hinting;
mod image_opt;
mod image_pixels;
mod image_size;
mod images;
mod inline;
mod inline_expand;
mod pdfa;
mod prune_resources;
mod simple_font;
mod streams;
mod strip;
mod structure;
mod ttf;
mod type1;

pub(crate) use cffsubset::subset_cff_fonts;
pub(crate) use cleanup::*;
pub(crate) use cli::parse_args;
pub(crate) use content_opt::*;
pub(crate) use content_verify::*;
pub(crate) use convert::*;
pub(crate) use fallback::*;
pub(crate) use flatten::*;
pub(crate) use fontmerge::merge_font_subsets;
pub(crate) use fonts::*;
pub(crate) use form::*;
pub(crate) use gray::*;
pub(crate) use guard::*;
pub(crate) use hinting::*;
pub(crate) use image_pixels::*;
pub(crate) use image_size::*;
pub(crate) use images::*;
pub(crate) use inline::inline_forms;
pub(crate) use pdfa::make_pdfa;
pub(crate) use simple_font::*;
pub(crate) use streams::*;
pub(crate) use strip::*;
pub(crate) use structure::*;
pub(crate) use ttf::*;
pub(crate) use type1::convert_type1_fonts;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Sampling {
  S444,
  S422,
  S420,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Target {
  Any,
  Acrobat,
  Sumatra,
  PdfJs,
  Pdfium,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Subset {
  PdfA2b,
  PdfX4,
  PdfUa1,
}

pub(crate) struct Opts {
  pub(crate) input: PathBuf,
  pub(crate) output: Option<PathBuf>,
  pub(crate) quality: u8,
  pub(crate) dpi: f64,
  pub(crate) fonts: bool,
  pub(crate) subset_form_fonts: bool,
  pub(crate) images: bool,
  pub(crate) content: bool,
  pub(crate) keep_metadata: bool,
  pub(crate) strip_structure: bool,
  pub(crate) strip_hinting: bool,
  pub(crate) color: Option<ColorTarget>,
  pub(crate) mono_threshold: f64,
  pub(crate) mono_dither: bool,
  pub(crate) strip_annotations: bool,
  pub(crate) strip_javascript: bool,
  pub(crate) strip_attachments: bool,
  pub(crate) flatten: bool,
  pub(crate) linearize: bool,
  pub(crate) pdfa: bool,
  pub(crate) compat: Option<String>,
  pub(crate) sampling: Sampling,
  pub(crate) brotli: bool,
  pub(crate) inline_forms: bool,
  pub(crate) aggressive: bool,
  pub(crate) via_gs: bool,
  pub(crate) analyze: bool,
  pub(crate) json: bool,
  pub(crate) best: bool,
  pub(crate) best_all: bool,
  pub(crate) chain: Option<String>,
  pub(crate) preset: String,
  pub(crate) gs_path: Option<PathBuf>,
  pub(crate) target: Target,
  pub(crate) subset: Option<Subset>,
  pub(crate) strict: bool,
  pub(crate) allow_larger: bool,
  pub(crate) password: Option<String>,
  pub(crate) password_env: Option<String>,
  pub(crate) force: bool,
}

#[derive(Default, Debug)]
pub(crate) struct Stats {
  pub(crate) metadata_removed: usize,
  pub(crate) fonts_subset: usize,
  pub(crate) fonts_converted: usize,
  pub(crate) font_bytes_saved: i64,
  pub(crate) images_reencoded: usize,
  pub(crate) images_downscaled: usize,
  pub(crate) image_bytes_saved: i64,
  pub(crate) content_streams: usize,
  pub(crate) content_bytes_saved: i64,
  pub(crate) streams_recompressed: usize,
  pub(crate) objects_pruned: usize,
  pub(crate) structure_removed: usize,
  pub(crate) objects_deduped: usize,
  pub(crate) type1_converted: usize,
  pub(crate) forms_inlined: usize,
  pub(crate) notes: Vec<String>,
  pub(crate) warnings: Vec<String>,
}

pub(crate) fn main() -> ExitCode {
  match run() {
    Ok(()) => ExitCode::SUCCESS,
    Err(e) => {
      eprintln!("gyuttopdf: {e}");
      ExitCode::FAILURE
    }
  }
}

pub(crate) fn run() -> Result<(), String> {
  let mut opts = parse_args()?;
  if let Some(name) = &opts.password_env {
    match std::env::var(name) {
      Ok(v) if !v.is_empty() => opts.password = Some(v),
      Ok(_) => return Err(format!("--password-env {name}: 環境変数が空である")),
      Err(_) => return Err(format!("--password-env {name}: 環境変数が設定されていない")),
    }
  }
  let input_bytes =
    std::fs::read(&opts.input).map_err(|e| format!("{} を読めない: {e}", opts.input.display()))?;
  if opts.analyze {
    let (doc, enc_warn) = load_pdf_checking_encryption(&input_bytes, opts.password.as_deref())?;
    if let Some(ref w) = enc_warn
      && !opts.json
    {
      println!("警告: {w}");
    }
    let (version, claims) = detect_input(&doc, &input_bytes);
    analyze::analyze(
      &doc,
      &opts.input,
      input_bytes.len(),
      &version,
      &claims,
      enc_warn.is_some(),
      opts.json,
    );
    return Ok(());
  }
  let output = opts
    .output
    .clone()
    .unwrap_or_else(|| default_output(&opts.input));
  if same_file(&opts.input, &output) {
    return Err("出力先が入力と同じ".into());
  }
  if opts.chain.is_some() || opts.best {
    let (doc, enc_warn) = load_pdf_checking_encryption(&input_bytes, opts.password.as_deref())?;
    if let Some(w) = enc_warn {
      println!("  警告: {w}");
    }
    if !opts.force && has_signature(&doc) {
      return Err("署名付きPDFは処理すると署名が無効になる。続けるなら --force".into());
    }
    if opts.chain.is_some() {
      return best::run_chain(&opts, &output, input_bytes.len());
    }
    let predicted = analyze::predict(&doc, input_bytes.len());
    return best::run_best(&opts, &output, input_bytes.len(), predicted);
  }
  if opts.via_gs {
    let (gs_snapshot, enc_warn) =
      match load_pdf_checking_encryption(&input_bytes, opts.password.as_deref()) {
        Ok((d, w)) => (Some(capture_snapshot(&d)), w),
        Err(e) if input_is_encrypted(&input_bytes) => return Err(e),
        Err(_) => (None, None),
      };
    if !opts.force {
      let signed = gs_snapshot.as_ref().map_or_else(
        || input_has_signature_bytes(&input_bytes),
        |s| s.has_signature,
      );
      if signed {
        return Err("署名付きPDFは処理すると署名が無効になる。続けるなら --force".into());
      }
    }
    if opts.strict {
      return Err("--strict: gs の再蒸留では構造や注釈が失われるため中止する".into());
    }
    let tmp_out = temp_output_path(&output);
    if let Err(e) = run_via_gs(&opts, &tmp_out) {
      let _ = std::fs::remove_file(&tmp_out);
      return Err(e);
    }
    let gs_bytes = std::fs::read(&tmp_out).unwrap_or_default();
    let gs_verify_err = gs_snapshot
      .as_ref()
      .and_then(|snap| verify_gs_output(snap, &gs_bytes).err());
    let gs_len = gs_bytes.len();
    let (after, kept_input) = if gs_verify_err.is_some()
      || ((gs_len == 0 || gs_len >= input_bytes.len()) && !opts.allow_larger)
    {
      let _ = std::fs::remove_file(&tmp_out);
      write_atomic(&output, &input_bytes)?;
      (input_bytes.len(), true)
    } else {
      if let Err(e) = std::fs::rename(&tmp_out, &output) {
        let _ = std::fs::remove_file(&tmp_out);
        return Err(format!("{} を書けない: {e}", output.display()));
      }
      (gs_len, false)
    };
    let before = (input_bytes.len() as f64).max(1.0);
    println!(
      "{} -> {}: {} -> {} bytes ({:.1}%削減)",
      opts.input.display(),
      output.display(),
      input_bytes.len(),
      after,
      (1.0 - after as f64 / before) * 100.0
    );
    if !kept_input {
      println!("  警告: gs の再蒸留のため構造ツリー・レイヤー・注釈の一部は失われる");
    }
    if let Some(w) = enc_warn {
      if kept_input {
        println!("  注記: 入力をそのまま書いたため暗号化と権限制限は残る");
      } else {
        println!("  警告: {w}");
      }
    }
    if let Some(reason) = gs_verify_err {
      println!("  警告: 出力の自己検証に失敗したため入力をそのまま書いた: {reason}");
    } else if kept_input {
      println!("  注記: 縮まなかったため入力をそのまま書いた (--allow-larger で強制可)");
    }
    return Ok(());
  }
  let (mut doc, enc_warn) = load_pdf_checking_encryption(&input_bytes, opts.password.as_deref())?;
  if !opts.force && has_signature(&doc) {
    return Err("署名付きPDFは処理すると署名が無効になる。続けるなら --force".into());
  }
  let input_snapshot = capture_snapshot(&doc);

  let mut stats = Stats::default();
  if let Some(w) = enc_warn {
    stats.warnings.push(w);
  }
  let (in_version, in_claims) = detect_input(&doc, &input_bytes);
  if !in_claims.is_empty() {
    stats.notes.push(format!(
      "入力は PDF {in_version}、{} の適合を主張している",
      in_claims.join(" / ")
    ));
  }
  let mut force_write = false;
  if !opts.brotli {
    let n = decode_brotli_input(&mut doc);
    if n > 0 {
      // 互換性のための変換は、膨らんでも書く
      force_write = true;
    }
    if n > 0 {
      stats
        .warnings
        .push(format!("BrotliDecode のストリーム {n}件を Flate へ戻した"));
    }
  }
  if opts.inline_forms {
    stats.forms_inlined = inline_forms(&mut doc, &mut stats, opts.aggressive);
    if opts.aggressive {
      stats
        .warnings
        .push("aggressive: 透明度グループも畳んだ (半透明の重なり合成が変わる場合がある)".into());
    }
  }
  let contexts = collect_contexts(&doc);

  if !opts.keep_metadata {
    stats.metadata_removed = strip_metadata(&mut doc);
  }
  stats.metadata_removed += strip_auxiliary(&mut doc);
  if opts.strip_structure {
    stats.structure_removed = strip_structure(&mut doc, &contexts);
    if stats.structure_removed > 0 {
      stats
        .warnings
        .push("構造ツリーを落とした (読み上げ情報が消える)".into());
    }
  }
  if opts.fonts {
    subset_fonts(&mut doc, &contexts, &opts, &mut stats);
    subset_cff_fonts(&mut doc, &contexts, opts.subset_form_fonts, &mut stats);
    cff_noncid::subset_noncid_cff_fonts(&mut doc, &contexts, opts.subset_form_fonts, &mut stats);
    color_extra::prune_unused_type3_charprocs(
      &mut doc,
      &contexts,
      opts.subset_form_fonts,
      &mut stats,
    );
    merge_font_subsets(&mut doc, &mut stats);
    if opts.strip_hinting {
      strip_hinting_all(&mut doc, &mut stats);
    }
  }
  if opts.images {
    let display = image_display_sizes(&doc);
    reencode_images(&mut doc, &display, &opts, &mut stats);
  }
  if let Some(target) = opts.color {
    convert_colors(&mut doc, &contexts, target, opts.mono_threshold, &mut stats);
    if target == ColorTarget::Mono {
      stats.warnings.push(
        "白黒2値変換 (--mono) を行った (階調と色が失われ、写真では内容が判別しにくくなる場合がある)"
          .into(),
      );
    } else {
      stats
        .warnings
        .push(format!("色変換 {target:?} を行った (ICCなしの単純変換)"));
    }
  }
  if opts.flatten {
    let n = flatten_forms(&mut doc, &mut stats);
    if n > 0 {
      stats.warnings.push(format!(
        "フォームと注釈の外観を焼き込んだ (入力できなくなる): {n}件"
      ));
    }
  }
  if opts.strip_annotations {
    let n = strip_annotations(&mut doc, &mut stats);
    if n > 0 {
      stats
        .warnings
        .push(format!("注釈とフォームを落とした: {n}件"));
    }
  }
  if opts.strip_javascript {
    let n = strip_javascript(&mut doc, &mut stats);
    if n > 0 {
      stats
        .warnings
        .push(format!("JavaScriptと危険なアクションを落とした: {n}件"));
    }
  }
  if opts.strip_attachments {
    let n = strip_attachments(&mut doc, &mut stats);
    if n > 0 {
      stats
        .warnings
        .push(format!("添付ファイルを落とした: {n}件"));
    }
  }
  let removed_claims = strip_subset_claims(&mut doc, opts.subset);
  if removed_claims > 0 {
    stats.warnings.push(format!(
      "出力側で主張しないサブセット適合宣言 {removed_claims}件を XMP から外した"
    ));
  }
  if opts.pdfa {
    make_pdfa(&mut doc, &mut stats);
  }
  if opts.content {
    optimize_content_streams(&mut doc, &contexts, &mut stats);
  }
  let _ = prune_resources::prune_unused_resources_and_defaults(
    &mut doc,
    opts.pdfa || opts.subset.is_some(),
  );
  compact_widths(&mut doc);
  compact_tounicode(&mut doc);
  stats.objects_deduped = dedup_objects(&mut doc);
  if let Some(v) = &opts.compat {
    stats.warnings.extend(audit_version(&doc, v));
  }
  recompress_streams(&mut doc, &mut stats, opts.brotli, opts.pdfa);
  if opts.brotli {
    add_brotli_extension(&mut doc);
    stats
      .notes
      .push("BrotliDecodeを使用 (PDF 2.0拡張。Acrobat・PDF.js・PDFium既定では開けない)".into());
  }
  match opts.subset {
    Some(Subset::PdfX4) => stats
      .notes
      .push("pdfx-4寄りに整形 (CMYK化。出力インテント等は未検証で適合の保証はない)".into()),
    Some(Subset::PdfUa1) => stats
      .notes
      .push("pdfua-1寄りに整形 (構造ツリー保持。タグ付けの正しさは未検証)".into()),
    _ => {}
  }
  stats.objects_pruned = doc.prune_objects().len();
  doc.renumber_objects();
  doc.compress();

  if opts.brotli && opts.compat.is_none() {
    doc.version = "2.0".to_string();
  }
  if let Some(v) = &opts.compat {
    doc.version = v.clone();
  }
  let modern = opts.compat.as_deref() != Some("1.4");
  let mut out_bytes: Vec<u8> = Vec::new();
  let save_opts = SaveOptions::builder()
    .use_object_streams(modern)
    .use_xref_streams(modern)
    .linearize(opts.linearize)
    .max_objects_per_stream(1000)
    .compression_level(9)
    .build();
  doc
    .save_with_options(&mut out_bytes, save_opts)
    .map_err(|e| format!("保存に失敗: {e}"))?;
  // lopdf は xref ストリームを無圧縮で書くので、後段で畳む。
  // 線形化した場合は配置が崩れるため触らない。
  if !opts.linearize
    && let Some(compressed) = compress_xref_stream(&out_bytes)
  {
    out_bytes = compressed;
  }

  let mut verify_failed = false;
  if let Err(reason) = verify_output(
    &input_snapshot,
    &out_bytes,
    VerifyOptions {
      flattened: opts.flatten,
      strip_annotations: opts.strip_annotations,
      strip_structure: opts.strip_structure,
    },
  ) {
    verify_failed = true;
    stats.warnings.push(format!(
      "出力の自己検証に失敗したため入力をそのまま書く: {reason}"
    ));
  }
  let keep_input_for_size =
    !verify_failed && out_bytes.len() >= input_bytes.len() && !opts.allow_larger && !force_write;
  if keep_input_for_size {
    stats
      .warnings
      .push("縮まなかったため入力をそのまま書く".into());
  }
  if opts.strict && !stats.warnings.is_empty() {
    return Err(format!(
      "--strict: 警告があるため中止する\n  {}",
      stats.warnings.join("\n  ")
    ));
  }
  let (final_bytes, note) = if verify_failed {
    (input_bytes.clone(), None)
  } else if keep_input_for_size {
    (
      input_bytes.clone(),
      Some("縮まなかったため入力をそのまま書いた (--allow-larger で強制可)"),
    )
  } else {
    (out_bytes, None)
  };
  if verify_failed || keep_input_for_size {
    // 入力をそのまま書く場合、暗号化は外れていない。復号の警告は実態と合わない。
    let before = stats.warnings.len();
    stats
      .warnings
      .retain(|w| !w.contains("暗号化と権限制限が外れる"));
    if stats.warnings.len() != before {
      stats
        .notes
        .push("入力をそのまま書いたため暗号化と権限制限は残る".into());
    }
  }
  write_atomic(&output, &final_bytes)?;

  let before = (input_bytes.len() as f64).max(1.0);
  let after = final_bytes.len() as f64;
  println!(
    "{} -> {}: {} -> {} bytes ({:.1}%削減)",
    opts.input.display(),
    output.display(),
    input_bytes.len(),
    final_bytes.len(),
    (1.0 - after / before) * 100.0
  );
  println!(
    "  フォント {}件 ({} bytes、単純フォント変換{}件、Type1変換{}件) / 画像 {}件 (うち縮小{}件, {} bytes) / \
         描画コマンド {}件 ({} bytes) / メタデータ除去 {}件 / \
         ストリーム再圧縮 {}件 / 不要オブジェクト {}件 / 重複統合 {}件 / Form展開 {}件",
    stats.fonts_subset,
    stats.font_bytes_saved,
    stats.fonts_converted,
    stats.type1_converted,
    stats.images_reencoded,
    stats.images_downscaled,
    stats.image_bytes_saved,
    stats.content_streams,
    stats.content_bytes_saved,
    stats.metadata_removed,
    stats.streams_recompressed,
    stats.objects_pruned,
    stats.objects_deduped,
    stats.forms_inlined,
  );
  for n in &stats.warnings {
    println!("  警告: {n}");
  }
  for n in &stats.notes {
    println!("  注記: {n}");
  }
  if let Some(n) = note {
    println!("  注記: {n}");
  }
  Ok(())
}
