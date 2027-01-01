use crate::analyze::pct;
use crate::analyze_metrics::{FontDetail, ImageMetrics, RedundantStateMetrics};
use crate::*;
use serde::Serialize;

#[derive(Serialize)]
pub(crate) struct StreamBreakdown {
  pub(crate) font_bytes: usize,
  pub(crate) image_bytes: usize,
  pub(crate) content_bytes: usize,
  pub(crate) form_bytes: usize,
  pub(crate) metadata_bytes: usize,
  pub(crate) other_bytes: usize,
  pub(crate) nonstream_bytes: usize,
  pub(crate) by_filter: BTreeMap<String, usize>,
}

#[derive(Serialize)]
pub(crate) struct GhostscriptStatus {
  pub(crate) available: bool,
  pub(crate) path: Option<String>,
  // environment / path / not_found。言語で変えないコード
  pub(crate) source: String,
}

#[derive(Serialize)]
pub(crate) struct ResourcePruning {
  pub(crate) eligible_pages: usize,
  pub(crate) skipped_pages: usize,
  // 理由コード別のページ数。コードは言語で変えない
  pub(crate) skip_reasons: BTreeMap<String, usize>,
}

#[derive(Serialize)]
pub(crate) struct VerificationBaseline {
  pub(crate) pages: usize,
  pub(crate) text_pages: usize,
  pub(crate) annotation_counts: BTreeMap<String, usize>,
  pub(crate) form_fields: usize,
  pub(crate) image_draws: usize,
  pub(crate) outline_destinations: usize,
  pub(crate) has_parent_tree: bool,
  pub(crate) dangling_references: usize,
}

#[derive(Serialize)]
pub(crate) struct AnalyzeReport {
  // JSON の形の版。キーは言語で変えない
  pub(crate) schema_version: u32,
  pub(crate) tool_version: String,
  pub(crate) encrypted: bool,
  pub(crate) ghostscript: GhostscriptStatus,
  pub(crate) resource_pruning: ResourcePruning,
  pub(crate) verification_baseline: VerificationBaseline,
  // 制約のコード。constraints の日本語表示と対応する
  pub(crate) constraint_codes: Vec<String>,
  pub(crate) input: String,
  pub(crate) total_bytes: usize,
  pub(crate) pdf_version: String,
  pub(crate) pages: usize,
  pub(crate) objects: usize,
  pub(crate) claims: Vec<String>,
  pub(crate) streams: StreamBreakdown,
  pub(crate) skipped_reasons: BTreeMap<String, usize>,
  pub(crate) redundant_state: RedundantStateMetrics,
  pub(crate) fonts_total: usize,
  pub(crate) font_files: usize,
  pub(crate) subset_fonts: usize,
  pub(crate) type1_fonts: usize,
  pub(crate) hinting_fonts: usize,
  pub(crate) font_details: Vec<FontDetail>,
  pub(crate) images_total: usize,
  pub(crate) unsupported_images: usize,
  pub(crate) image_dpi_median: Option<f64>,
  pub(crate) image_dpi_max: Option<f64>,
  pub(crate) image_metrics: ImageMetrics,
  pub(crate) duplicate_stream_bytes: usize,
  pub(crate) uncompressed_stream_bytes: usize,
  pub(crate) embedded_bytes: usize,
  pub(crate) constraints: Vec<String>,
  pub(crate) recommended_preserve: String,
  pub(crate) predicted_smallest: String,
  pub(crate) predicted_basis: String,
  pub(crate) reasons: Vec<String>,
}

pub(crate) fn print_report(r: &AnalyzeReport, as_json: bool) {
  if as_json {
    if let Ok(json) = serde_json::to_string_pretty(r) {
      println!("{json}");
    }
    return;
  }
  println!(
    "{}: {} bytes、PDF {}、{}ページ、オブジェクト{}件",
    r.input, r.total_bytes, r.pdf_version, r.pages, r.objects
  );
  println!("容量内訳 (ストリーム圧縮後の実バイト数):");
  for (label, bytes) in [
    ("フォントファイル", r.streams.font_bytes),
    ("画像", r.streams.image_bytes),
    ("ページコンテンツ", r.streams.content_bytes),
    ("Form XObject", r.streams.form_bytes),
    ("メタデータ", r.streams.metadata_bytes),
    ("その他ストリーム", r.streams.other_bytes),
  ] {
    if bytes > 0 {
      println!(
        "  {label}: {bytes} bytes ({:.1}%)",
        pct(bytes, r.total_bytes)
      );
    }
  }
  println!(
    "  辞書・xref等の非ストリーム分: 約{} bytes ({:.1}%)",
    r.streams.nonstream_bytes,
    pct(r.streams.nonstream_bytes, r.total_bytes)
  );
  if !r.skipped_reasons.is_empty() {
    let items: Vec<String> = r
      .skipped_reasons
      .iter()
      .map(|(k, v)| format!("{k}={v}B"))
      .collect();
    println!("変換見送り理由別の残存容量: {}", items.join("、"));
  }
  println!(
    "フォント{}件 (埋め込みファイル{}件、サブセット接頭辞あり{}件)、画像{}件 (対象外フィルタ{}件)",
    r.fonts_total, r.font_files, r.subset_fonts, r.images_total, r.unsupported_images
  );
  if let Some(dpi) = r.image_dpi_median {
    println!(
      "画像の実効解像度: 中央値{:.0}dpi、最大{:.0}dpi",
      dpi,
      r.image_dpi_max.unwrap_or(0.0)
    );
  }
  let im = &r.image_metrics;
  if im.analyzed_images > 0 || im.placed_images > 0 || im.smask_total > 0 {
    let vis_text = im
      .avg_visible_ratio
      .map_or_else(|| "-".into(), |v| format!("{:.1}%", v * 100.0));
    println!(
      "画像の圧縮余地: 平均可視率{vis_text} (クリップ{}件)、重複{}件({}B / {:.1}%)、低色数(<=2/<=16/<=256)={}/{}/{}、グレー率{:.1}% (RGBグレー化可{}件/{}B)、SMask自明(不透明/2値)={}/{}(全{}件)",
      im.clipped_images,
      im.duplicate_images,
      im.duplicate_bytes,
      im.duplicate_ratio * 100.0,
      im.colors_le_2,
      im.colors_le_16,
      im.colors_le_256,
      im.grayscale_ratio * 100.0,
      im.rgb_effectively_gray,
      im.rgb_effectively_gray_bytes,
      im.smask_trivial_opaque,
      im.smask_trivial_binary,
      im.smask_total,
    );
  }
  if r.redundant_state.ops > 0 {
    println!(
      "冗長な状態設定の推定: {}演算子 / 約{} bytes",
      r.redundant_state.ops, r.redundant_state.estimated_bytes
    );
  }
  if !r.font_details.is_empty() {
    println!("フォント詳細 (上位最大5件):");
    for f in r.font_details.iter().take(5) {
      let max_cid = f.max_cid.map_or_else(|| "-".into(), |c| c.to_string());
      let form_tag = if f.is_form_font { " [Form]" } else { "" };
      println!(
        "  {} ({}){} : {}B、使用CID {}件 (最大{})",
        f.base_font, f.subtype, form_tag, f.stream_bytes, f.used_cids, max_cid
      );
    }
  }
  if !r.constraints.is_empty() {
    println!("制約・付随情報: {}", r.constraints.join("、"));
  }
  if r.hinting_fonts > 0
    || r.duplicate_stream_bytes > 0
    || r.uncompressed_stream_bytes > 0
    || r.embedded_bytes > 0
  {
    println!(
      "追加の材料: ヒンティングありフォント{}件、重複ストリーム約{} bytes、無圧縮ストリーム約{} bytes、添付約{} bytes",
      r.hinting_fonts, r.duplicate_stream_bytes, r.uncompressed_stream_bytes, r.embedded_bytes
    );
  }
  println!(
    "Ghostscript: {}",
    if r.ghostscript.available {
      format!(
        "あり ({})",
        r.ghostscript.path.as_deref().unwrap_or("?")
      )
    } else {
      "なし (--via-gs と --best の gs 候補は使えない)".into()
    }
  );
  if r.resource_pruning.skipped_pages > 0 {
    let items: Vec<String> = r
      .resource_pruning
      .skip_reasons
      .iter()
      .map(|(k, v)| format!("{k}={v}ページ"))
      .collect();
    println!(
      "未使用リソース剪定: 対象{}ページ、見送り{}ページ ({})",
      r.resource_pruning.eligible_pages,
      r.resource_pruning.skipped_pages,
      items.join("、")
    );
  }
  println!(
    "自己検証の基準: テキスト{}ページ、画像描画{}回、切れた参照{}件",
    r.verification_baseline.text_pages,
    r.verification_baseline.image_draws,
    r.verification_baseline.dangling_references
  );
  println!("診断と推奨:");
  for reason in &r.reasons {
    println!("  {reason}");
  }
  if r.constraints.iter().any(|c| c == "署名あり") {
    return;
  }
  println!(
    "  構造・注釈保持の推奨: gyuttopdf {} {}",
    r.recommended_preserve, r.input
  );
  println!(
    "  サイズ最小の予測: gyuttopdf {} ({})",
    r.predicted_smallest, r.predicted_basis
  );
  if !r.claims.is_empty() {
    println!(
      "  ※ --best / strong / --via-gs は適合宣言や構造ツリーを落とすため、適合維持なら --preset archive を使う。"
    );
  } else {
    println!("  予測は目安であり、実測で最小を採用するなら --best で試行する。");
  }
}
