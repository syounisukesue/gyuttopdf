// --analyze: read the structure without rewriting it and report the size
// breakdown and recommended approach. With --json, print the same items as
// machine-readable JSON to standard output.
use crate::analyze_metrics::collect_detailed_metrics;
use crate::analyze_print::{
  AnalyzeReport, GhostscriptStatus, ResourcePruning, StreamBreakdown, VerificationBaseline,
};
use crate::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PredictedBest {
  Strong,
  GsThenStrong,
  StrongThenGs,
}

impl PredictedBest {
  pub(crate) fn label(self) -> &'static str {
    match self {
      Self::Strong => "--preset strong",
      Self::GsThenStrong => "--via-gs + --preset strong",
      Self::StrongThenGs => "--preset strong + --via-gs",
    }
  }
}

#[derive(Default)]
struct Profile {
  total: usize,
  font_bytes: usize,
  image_bytes: usize,
  content_bytes: usize,
  form_bytes: usize,
  metadata_bytes: usize,
  structure_objects: usize,
  other_bytes: usize,
  objects: usize,
  pages: usize,
  fonts: usize,
  font_files: usize,
  subset_fonts: usize,
  type1_fonts: usize,
  images: usize,
  unsupported_images: usize,
  image_dpis: Vec<f64>,
  annots: usize,
  has_structure: bool,
  has_acroform: bool,
  has_signature: bool,
  has_javascript: bool,
  has_attachments: bool,
  has_piece_info: bool,
  hinting_fonts: usize,
  duplicate_bytes: usize,
  uncompressed_bytes: usize,
  transparency_groups: usize,
  has_layers: bool,
  embedded_bytes: usize,
}

fn stream_len(obj: &Object) -> usize {
  obj.as_stream().map_or(0, |s| s.content.len())
}

fn referenced_ids(doc: &Document, key: &[u8]) -> HashSet<ObjectId> {
  fn walk(obj: &Object, key: &[u8], ids: &mut HashSet<ObjectId>, depth: usize) {
    if depth > 8 {
      return;
    }
    if let Some(d) = dict_of(obj) {
      if let Ok(Object::Reference(id)) = d.get(key) {
        ids.insert(*id);
      }
      for (_, v) in d.iter() {
        walk(v, key, ids, depth + 1);
      }
    } else if let Object::Array(arr) = obj {
      for v in arr {
        walk(v, key, ids, depth + 1);
      }
    }
  }
  let mut ids = HashSet::new();
  for obj in doc.objects.values() {
    walk(obj, key, &mut ids, 0);
  }
  ids
}

fn content_ids(doc: &Document) -> HashSet<ObjectId> {
  let mut ids = HashSet::new();
  for page_id in doc.get_pages().values() {
    ids.extend(doc.get_page_contents(*page_id));
  }
  ids
}

fn structure_count(doc: &Document) -> (bool, usize) {
  let Some(root) = doc
    .catalog()
    .ok()
    .and_then(|c| c.get(b"StructTreeRoot").ok().cloned())
  else {
    return (false, 0);
  };
  let (mut seen, mut stack, mut count) = (HashSet::new(), vec![root], 0usize);
  while let Some(obj) = stack.pop() {
    match obj {
      Object::Reference(id) if seen.insert(id) => {
        if let Some(t) = doc.objects.get(&id) {
          count += 1;
          stack.push(t.clone());
        }
      }
      Object::Dictionary(d) => {
        if let Ok(k) = d.get(b"K") {
          stack.push(k.clone());
        }
      }
      Object::Array(arr) => stack.extend(arr),
      _ => {}
    }
  }
  (true, count)
}

fn has_truetype_hinting(plain: &[u8]) -> bool {
  let base = match plain.get(0..4) {
    Some(b"\x00\x01\x00\x00" | b"true") => 0usize,
    Some(b"ttcf") => match be32(plain, 12) {
      Some(off) => off as usize,
      None => return false,
    },
    _ => return false,
  };
  let Some(num_tables) = be16(plain, base + 4).map(|v| v as usize) else {
    return false;
  };
  if num_tables > 128 {
    return false;
  }
  (0..num_tables).any(|i| {
    let off = base + 12 + i * 16;
    plain
      .get(off..off + 4)
      .is_some_and(|tag| matches!(tag, b"fpgm" | b"prep" | b"cvt "))
  })
}

fn collect(doc: &Document, total: usize) -> Profile {
  let mut p = Profile {
    total,
    objects: doc.objects.len(),
    pages: doc.get_pages().len(),
    has_signature: has_signature(doc),
    ..Default::default()
  };
  let font_file_ids: HashSet<ObjectId> = [b"FontFile".as_slice(), b"FontFile2", b"FontFile3"]
    .iter()
    .flat_map(|k| referenced_ids(doc, k))
    .collect();
  let contents = content_ids(doc);
  let (has_structure, structure_objects) = structure_count(doc);
  p.has_structure = has_structure;
  p.structure_objects = structure_objects;
  let display_sizes = image_display_sizes(doc);

  for (id, obj) in &doc.objects {
    let Some(d) = dict_of(obj) else { continue };
    if d.has(b"PieceInfo") {
      p.has_piece_info = true;
    }
    if d.has(b"JavaScript") || get_name(doc, d, b"S") == Some(b"JavaScript".as_slice()) {
      p.has_javascript = true;
    }
    if d.has(b"EmbeddedFiles") || d.has(b"EF") {
      p.has_attachments = true;
    }
    if get_name(doc, d, b"Type") == Some(b"Annot".as_slice()) {
      p.annots += 1;
    }
    let subtype = get_name(doc, d, b"Subtype");
    if matches!(
      subtype,
      Some(b"Type0" | b"Type1" | b"TrueType" | b"MMType1" | b"Type3")
    ) {
      p.fonts += 1;
      if subtype == Some(b"Type1".as_slice()) {
        p.type1_fonts += 1;
      }
      if let Some(name) = get_name(doc, d, b"BaseFont")
        && name.len() > 7
        && name[6] == b'+'
        && name[..6].iter().all(|c| c.is_ascii_uppercase())
      {
        p.subset_fonts += 1;
      }
    }
    let len = stream_len(obj);
    if len == 0 {
      continue;
    }
    if font_file_ids.contains(id) {
      p.font_bytes += len;
      p.font_files += 1;
    } else if subtype == Some(b"Image".as_slice()) {
      p.image_bytes += len;
      p.images += 1;
      if let Object::Stream(s) = obj
        && filter_names(s).iter().any(|f| {
          matches!(
            f.as_slice(),
            b"JPXDecode" | b"JBIG2Decode" | b"CCITTFaxDecode"
          )
        })
      {
        p.unsupported_images += 1;
      }
      if let (Some(&(w_pt, h_pt)), Some(w), Some(h)) = (
        display_sizes.get(id),
        get_i64(doc, d, b"Width"),
        get_i64(doc, d, b"Height"),
      ) && w_pt > 1.0
        && h_pt > 1.0
        && w > 0
        && h > 0
      {
        p.image_dpis
          .push((w as f64 * 72.0 / w_pt).max(h as f64 * 72.0 / h_pt));
      }
    } else if get_name(doc, d, b"Type") == Some(b"Metadata".as_slice()) {
      p.metadata_bytes += len;
    } else if contents.contains(id) {
      p.content_bytes += len;
    } else if subtype == Some(b"Form".as_slice()) {
      p.form_bytes += len;
    } else {
      p.other_bytes += len;
    }
  }
  if let Ok(catalog) = doc.catalog() {
    p.has_acroform = catalog.has(b"AcroForm");
    p.has_layers = catalog.has(b"OCProperties");
  }
  let mut seen_streams: HashMap<(Vec<Vec<u8>>, u64), usize> = HashMap::new();
  for obj in doc.objects.values() {
    let Object::Stream(stream) = obj else {
      continue;
    };
    if !stream.content.is_empty() {
      use std::hash::{Hash, Hasher};
      let mut hasher = std::collections::hash_map::DefaultHasher::new();
      stream.content.hash(&mut hasher);
      if seen_streams
        .insert(
          (filter_names(stream), hasher.finish()),
          stream.content.len(),
        )
        .is_some()
      {
        p.duplicate_bytes += stream.content.len();
      }
    }
    if !stream.dict.has(b"Filter") && stream.content.len() > 1024 {
      p.uncompressed_bytes += stream.content.len();
    }
    if get_name(doc, &stream.dict, b"S") == Some(b"Transparency".as_slice()) {
      p.transparency_groups += 1;
    }
    if stream.dict.has(b"EF")
      || get_name(doc, &stream.dict, b"Type") == Some(b"EmbeddedFile".as_slice())
    {
      p.embedded_bytes += stream.content.len();
    }
  }
  for id in &font_file_ids {
    if let Some(Object::Stream(stream)) = doc.objects.get(id)
      && let Ok(plain) = decompress_stream_limited(stream, MAX_STREAM_DECOMPRESSED_BYTES)
      && has_truetype_hinting(&plain)
    {
      p.hinting_fonts += 1;
    }
  }
  p.image_dpis.sort_by(|a, b| a.total_cmp(b));
  p
}

pub(crate) fn pct(part: usize, total: usize) -> f64 {
  if total == 0 {
    0.0
  } else {
    part as f64 * 100.0 / total as f64
  }
}

fn median(v: &[f64]) -> Option<f64> {
  if v.is_empty() {
    return None;
  }
  let m = v.len() / 2;
  Some(if v.len().is_multiple_of(2) {
    (v[m - 1] + v[m]) / 2.0
  } else {
    v[m]
  })
}

fn stream_total(p: &Profile) -> usize {
  p.font_bytes + p.image_bytes + p.content_bytes + p.form_bytes + p.metadata_bytes + p.other_bytes
}

// The second element is the Japanese basis stored in JSON; the third is the
// message id for the human-readable display in the current language.
fn predict_from_profile(p: &Profile) -> (PredictedBest, &'static str, &'static str) {
  let nonstream = pct(p.total.saturating_sub(stream_total(p)), p.total);
  if p.type1_fonts >= 5 || pct(p.form_bytes, p.total) >= 10.0 {
    (
      PredictedBest::GsThenStrong,
      "Type1フォントやFormが多い形ではgs再蒸留の作り直しが効きやすい",
      "analyze.basis_type1_form",
    )
  } else if pct(p.font_bytes, p.total) >= 60.0 && p.hinting_fonts > 0 {
    (
      PredictedBest::GsThenStrong,
      "フォント支配でヒンティングがある形ではgs→strongが最小になりやすい",
      "analyze.basis_font_hinting",
    )
  } else if nonstream >= 40.0 {
    (
      PredictedBest::StrongThenGs,
      "辞書等の非ストリーム分が多い形ではstrong→gsが最小になりやすい",
      "analyze.basis_nonstream",
    )
  } else {
    (
      PredictedBest::Strong,
      "実測ではstrong単体が最小の文書が多かった",
      "analyze.basis_strong",
    )
  }
}

pub(crate) fn predict(doc: &Document, total: usize) -> PredictedBest {
  let p = collect(doc, total);
  predict_from_profile(&p).0
}

fn build_report(
  doc: &Document,
  input: &std::path::Path,
  total: usize,
  version: &str,
  claims: &[String],
  encrypted: bool,
) -> AnalyzeReport {
  let p = collect(doc, total);
  let detailed = collect_detailed_metrics(doc);
  // constraints / reasons keep their Japanese values for JSON, which must
  // not change with the display language; the *_display counterparts carry
  // the same content through the message catalog for human output.
  let mut constraints = Vec::new();
  let mut constraints_display = Vec::new();
  let mut constraint_codes = Vec::new();
  for (flag, label, code, display_id) in [
    (p.has_signature, "署名あり", "signature", "analyze.constraint_signature"),
    (p.has_acroform, "AcroFormあり", "acroform", "analyze.constraint_acroform"),
    (
      p.has_structure,
      "構造ツリーあり",
      "structure_tree",
      "analyze.constraint_structure_tree",
    ),
    (
      p.has_javascript,
      "JavaScriptあり",
      "javascript",
      "analyze.constraint_javascript",
    ),
    (
      p.has_attachments,
      "添付あり",
      "attachments",
      "analyze.constraint_attachments",
    ),
    (
      p.has_piece_info,
      "PieceInfoあり",
      "piece_info",
      "analyze.constraint_piece_info",
    ),
    (p.has_layers, "レイヤーあり", "layers", "analyze.constraint_layers"),
    (
      p.transparency_groups > 0,
      "透明度グループあり",
      "transparency_groups",
      "analyze.constraint_transparency_groups",
    ),
    (encrypted, "暗号化あり", "encrypted", "analyze.constraint_encrypted"),
  ] {
    if flag {
      constraints.push(label.to_string());
      constraints_display.push(crate::msg!(display_id));
      constraint_codes.push(code.to_string());
    }
  }
  if p.annots > 0 {
    constraints.push(format!("注釈{}件", p.annots));
    constraints_display.push(crate::msg!("analyze.constraint_annotations", p.annots));
    constraint_codes.push("annotations".into());
  }
  if !claims.is_empty() {
    constraints.push(format!("適合宣言あり ({})", claims.join("/")));
    constraints_display.push(crate::msg!(
      "analyze.constraint_claims",
      claims.join("/")
    ));
    constraint_codes.push("conformance_claims".into());
  }
  let mut reasons: Vec<String> = Vec::new();
  let mut reasons_display: Vec<String> = Vec::new();
  let mut preset = "standard";
  if p.has_signature {
    reasons
      .push("署名付きのため、圧縮すると署名が無効になる。処理しないか --force を明示する。".into());
    reasons_display.push(crate::msg!("analyze.reason_signed"));
  } else {
    if pct(p.font_bytes, p.total) >= 30.0 {
      reasons.push(format!(
        "フォントが{:.0}%を占めるため、サブセット化が最も効く",
        pct(p.font_bytes, p.total)
      ));
      reasons_display.push(crate::msg!(
        "analyze.reason_fonts_dominant",
        format!("{:.0}", pct(p.font_bytes, p.total))
      ));
    }
    if p.has_structure && p.structure_objects >= 100 {
      reasons.push(format!(
        "構造ツリー要素が{}件ある。読み上げが不要なら strong で落とすと効く場合がある",
        p.structure_objects
      ));
      reasons_display.push(crate::msg!(
        "analyze.reason_structure",
        p.structure_objects
      ));
    }
    if pct(p.image_bytes, p.total) >= 30.0 {
      match median(&p.image_dpis) {
        Some(dpi) if dpi > 200.0 => {
          reasons.push(format!(
            "画像が{:.0}%で実効解像度の中央値が{:.0}dpiあるため、縮小と再エンコードが効く",
            pct(p.image_bytes, p.total),
            dpi
          ));
          reasons_display.push(crate::msg!(
            "analyze.reason_images_high_dpi",
            format!("{:.0}", pct(p.image_bytes, p.total)),
            format!("{dpi:.0}")
          ));
        }
        Some(dpi) => {
          reasons.push(format!(
            "画像が{:.0}%だが実効解像度の中央値は{:.0}dpiで、再圧縮の余地は小さい",
            pct(p.image_bytes, p.total),
            dpi
          ));
          reasons_display.push(crate::msg!(
            "analyze.reason_images_low_dpi",
            format!("{:.0}", pct(p.image_bytes, p.total)),
            format!("{dpi:.0}")
          ));
        }
        None => {}
      }
    }
    if p.type1_fonts >= 5 || pct(p.form_bytes, p.total) >= 10.0 {
      reasons.push(format!(
        "Type1フォント{}件、Form XObject {:.0}%の形で、gs再蒸留 (--via-gs) でもっと圧縮できる可能性がある。実測で決めるなら --best",
        p.type1_fonts,
        pct(p.form_bytes, p.total)
      ));
      reasons_display.push(crate::msg!(
        "analyze.reason_type1_form",
        p.type1_fonts,
        format!("{:.0}", pct(p.form_bytes, p.total))
      ));
    }
    if !claims.is_empty() {
      preset = "archive";
      reasons.push("サブセット適合宣言があるため、archive で宣言とメタデータを保つ".into());
      reasons_display.push(crate::msg!("analyze.reason_claims_archive"));
    }
    if p.hinting_fonts > 0 && pct(p.font_bytes, p.total) >= 20.0 {
      reasons.push(format!(
        "ヒンティングありフォントが{}件ある。--strip-hinting や strong でさらに縮む場合がある",
        p.hinting_fonts
      ));
      reasons_display.push(crate::msg!("analyze.reason_hinting", p.hinting_fonts));
    }
    if pct(p.duplicate_bytes, p.total) >= 5.0 {
      reasons.push(format!(
        "重複ストリームが約{:.0}%あり、同一オブジェクト統合が効く",
        pct(p.duplicate_bytes, p.total)
      ));
      reasons_display.push(crate::msg!(
        "analyze.reason_duplicates",
        format!("{:.0}", pct(p.duplicate_bytes, p.total))
      ));
    }
    if pct(p.uncompressed_bytes, p.total) >= 5.0 {
      reasons.push(format!(
        "無圧縮ストリームが約{:.0}%あり、再圧縮が効く",
        pct(p.uncompressed_bytes, p.total)
      ));
      reasons_display.push(crate::msg!(
        "analyze.reason_uncompressed",
        format!("{:.0}", pct(p.uncompressed_bytes, p.total))
      ));
    }
    if reasons.is_empty() {
      reasons.push("支配的な容量要因が見当たらず、既に最適化されている可能性がある".into());
      reasons_display.push(crate::msg!("analyze.reason_no_dominant"));
    }
  }
  let (predicted, basis, basis_id) = predict_from_profile(&p);
  let nonstream = p.total.saturating_sub(stream_total(&p));
  let (gs_available, gs_path, gs_source) = ghostscript_status();
  let (eligible_pages, skip_reasons) = crate::prune_resources::assess_resource_pruning(doc);
  let skipped_pages: usize = skip_reasons.values().sum();
  let snapshot = capture_snapshot(doc);
  AnalyzeReport {
    schema_version: 1,
    tool_version: env!("CARGO_PKG_VERSION").into(),
    encrypted,
    ghostscript: GhostscriptStatus {
      available: gs_available,
      path: gs_path,
      source: gs_source.into(),
    },
    resource_pruning: ResourcePruning {
      eligible_pages,
      skipped_pages,
      skip_reasons,
    },
    verification_baseline: VerificationBaseline {
      pages: snapshot.page_count,
      text_pages: snapshot
        .page_texts
        .iter()
        .filter(|t| t.as_ref().is_some_and(|t| !t.is_empty()))
        .count(),
      annotation_counts: snapshot
        .annot_counts
        .iter()
        .map(|(k, v)| (String::from_utf8_lossy(k).into_owned(), *v))
        .collect(),
      form_fields: snapshot.form_fields.len(),
      image_draws: snapshot.image_refs,
      outline_destinations: snapshot.outline_dests,
      has_parent_tree: snapshot.has_parent_tree,
      dangling_references: snapshot.dangling_refs,
    },
    constraint_codes,
    input: input.display().to_string(),
    total_bytes: p.total,
    pdf_version: if version.is_empty() {
      "?".into()
    } else {
      version.into()
    },
    pages: p.pages,
    objects: p.objects,
    claims: claims.to_vec(),
    streams: StreamBreakdown {
      font_bytes: p.font_bytes,
      image_bytes: p.image_bytes,
      content_bytes: p.content_bytes,
      form_bytes: p.form_bytes,
      metadata_bytes: p.metadata_bytes,
      other_bytes: p.other_bytes,
      nonstream_bytes: nonstream,
      by_filter: detailed.filter_bytes,
    },
    skipped_reasons: detailed.skipped_reasons,
    redundant_state: detailed.redundant_state,
    fonts_total: p.fonts,
    font_files: p.font_files,
    subset_fonts: p.subset_fonts,
    type1_fonts: p.type1_fonts,
    hinting_fonts: p.hinting_fonts,
    font_details: detailed.font_details,
    images_total: p.images,
    unsupported_images: p.unsupported_images,
    image_dpi_median: median(&p.image_dpis),
    image_dpi_max: p.image_dpis.last().copied(),
    image_metrics: detailed.image_metrics,
    duplicate_stream_bytes: p.duplicate_bytes,
    uncompressed_stream_bytes: p.uncompressed_bytes,
    embedded_bytes: p.embedded_bytes,
    constraints,
    recommended_preserve: format!("--preset {preset}"),
    predicted_smallest: predicted.label().into(),
    predicted_basis: basis.into(),
    reasons,
    constraints_display,
    predicted_basis_display: crate::msg!(basis_id),
    reasons_display,
  }
}

pub(crate) fn analyze(
  doc: &Document,
  input: &std::path::Path,
  total: usize,
  version: &str,
  claims: &[String],
  encrypted: bool,
  as_json: bool,
) {
  let r = build_report(doc, input, total, version, claims, encrypted);
  crate::analyze_print::print_report(&r, as_json);
}
#[cfg(test)]
mod tests {
  use super::*;
  use lopdf::dictionary;

  #[test]
  fn analyze_helpers_predict_and_json_report() {
    assert_eq!(median(&[]), None);
    assert_eq!(median(&[150.0]), Some(150.0));
    assert_eq!(median(&[100.0, 200.0]), Some(150.0));
    assert!(!has_truetype_hinting(b"%!PS-AdobeFont-1.0: TestFont"));
    let mut ttf = vec![0, 1, 0, 0, 0, 1, 0, 16, 0, 0, 0, 0];
    ttf.extend_from_slice(b"fpgm");
    ttf.extend_from_slice(&[0; 12]);
    assert!(has_truetype_hinting(&ttf));

    let mut doc = Document::with_version("1.7");
    let content_id = doc.add_object(Stream::new(
      Dictionary::new(),
      b"q Q 1 0 0 1 0 0 cm 0 0 0 rg 0 0 0 rg".to_vec(),
    ));
    let page_id = doc.add_object(dictionary! {
      "Type" => "Page",
      "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
      "Contents" => content_id,
    });
    let pages_id = doc.add_object(dictionary! {
      "Type" => "Pages",
      "Kids" => vec![Object::Reference(page_id)],
      "Count" => 1,
    });
    let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", Object::Reference(catalog_id));
    assert_eq!(predict(&doc, 1024), PredictedBest::StrongThenGs);

    let report = build_report(&doc, std::path::Path::new("sample.pdf"), 1024, "1.7", &[], false);
    assert!(report.redundant_state.ops >= 4);
    let json = serde_json::to_string(&report).unwrap();
    assert!(json.contains("\"skipped_reasons\"") && json.contains("\"image_metrics\""));
    assert!(json.contains("\"schema_version\"") && json.contains("\"ghostscript\""));
    assert!(json.contains("\"resource_pruning\"") && json.contains("\"verification_baseline\""));
  }
}
