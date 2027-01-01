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
  // environment / path / not_found; a code that does not change with language
  pub(crate) source: String,
}

#[derive(Serialize)]
pub(crate) struct ResourcePruning {
  pub(crate) eligible_pages: usize,
  pub(crate) skipped_pages: usize,
  // Page counts by reason code; the codes do not change with language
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
  // Version of the JSON shape; keys do not change with language
  pub(crate) schema_version: u32,
  pub(crate) tool_version: String,
  pub(crate) encrypted: bool,
  pub(crate) ghostscript: GhostscriptStatus,
  pub(crate) resource_pruning: ResourcePruning,
  pub(crate) verification_baseline: VerificationBaseline,
  // Constraint codes, corresponding to the constraints display strings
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
  // Human-readable counterparts of constraints / predicted_basis / reasons in
  // the display language. The serialized fields above keep their Japanese
  // values so JSON does not change with the language.
  #[serde(skip)]
  pub(crate) constraints_display: Vec<String>,
  #[serde(skip)]
  pub(crate) predicted_basis_display: String,
  #[serde(skip)]
  pub(crate) reasons_display: Vec<String>,
}

pub(crate) fn print_report(r: &AnalyzeReport, as_json: bool) {
  if as_json {
    if let Ok(json) = serde_json::to_string_pretty(r) {
      println!("{json}");
    }
    return;
  }
  println!(
    "{}",
    crate::msg!(
      "analyze.header",
      r.input,
      r.total_bytes,
      r.pdf_version,
      r.pages,
      r.objects
    )
  );
  println!("{}", crate::msg!("analyze.breakdown_heading"));
  for (label, bytes) in [
    (crate::msg!("analyze.label_font_files"), r.streams.font_bytes),
    (crate::msg!("analyze.label_images"), r.streams.image_bytes),
    (crate::msg!("analyze.label_content"), r.streams.content_bytes),
    (crate::msg!("analyze.label_form"), r.streams.form_bytes),
    (crate::msg!("analyze.label_metadata"), r.streams.metadata_bytes),
    (
      crate::msg!("analyze.label_other_streams"),
      r.streams.other_bytes,
    ),
  ] {
    if bytes > 0 {
      println!(
        "  {label}: {bytes} bytes ({:.1}%)",
        pct(bytes, r.total_bytes)
      );
    }
  }
  println!(
    "{}",
    crate::msg!(
      "analyze.nonstream_line",
      r.streams.nonstream_bytes,
      format!("{:.1}", pct(r.streams.nonstream_bytes, r.total_bytes))
    )
  );
  if !r.skipped_reasons.is_empty() {
    let items: Vec<String> = r
      .skipped_reasons
      .iter()
      .map(|(k, v)| format!("{k}={v}B"))
      .collect();
    println!(
      "{}",
      crate::msg!(
        "analyze.skipped_line",
        items.join(&crate::msg!("analyze.list_separator"))
      )
    );
  }
  println!(
    "{}",
    crate::msg!(
      "analyze.fonts_images_line",
      r.fonts_total,
      r.font_files,
      r.subset_fonts,
      r.images_total,
      r.unsupported_images
    )
  );
  if let Some(dpi) = r.image_dpi_median {
    println!(
      "{}",
      crate::msg!(
        "analyze.image_dpi_line",
        format!("{dpi:.0}"),
        format!("{:.0}", r.image_dpi_max.unwrap_or(0.0))
      )
    );
  }
  let im = &r.image_metrics;
  if im.analyzed_images > 0 || im.placed_images > 0 || im.smask_total > 0 {
    let vis_text = im
      .avg_visible_ratio
      .map_or_else(|| "-".into(), |v| format!("{:.1}%", v * 100.0));
    println!(
      "{}",
      crate::msg!(
        "analyze.image_headroom_line",
        vis_text,
        im.clipped_images,
        im.duplicate_images,
        im.duplicate_bytes,
        format!("{:.1}", im.duplicate_ratio * 100.0),
        im.colors_le_2,
        im.colors_le_16,
        im.colors_le_256,
        format!("{:.1}", im.grayscale_ratio * 100.0),
        im.rgb_effectively_gray,
        im.rgb_effectively_gray_bytes,
        im.smask_trivial_opaque,
        im.smask_trivial_binary,
        im.smask_total
      )
    );
  }
  if r.redundant_state.ops > 0 {
    println!(
      "{}",
      crate::msg!(
        "analyze.redundant_state_line",
        r.redundant_state.ops,
        r.redundant_state.estimated_bytes
      )
    );
  }
  if !r.font_details.is_empty() {
    println!("{}", crate::msg!("analyze.font_details_heading"));
    for f in r.font_details.iter().take(5) {
      let max_cid = f.max_cid.map_or_else(|| "-".into(), |c| c.to_string());
      let form_tag = if f.is_form_font { " [Form]" } else { "" };
      println!(
        "{}",
        crate::msg!(
          "analyze.font_detail_line",
          f.base_font,
          f.subtype,
          form_tag,
          f.stream_bytes,
          f.used_cids,
          max_cid
        )
      );
    }
  }
  if !r.constraints_display.is_empty() {
    println!(
      "{}",
      crate::msg!(
        "analyze.constraints_line",
        r.constraints_display
          .join(&crate::msg!("analyze.list_separator"))
      )
    );
  }
  if r.hinting_fonts > 0
    || r.duplicate_stream_bytes > 0
    || r.uncompressed_stream_bytes > 0
    || r.embedded_bytes > 0
  {
    println!(
      "{}",
      crate::msg!(
        "analyze.additional_line",
        r.hinting_fonts,
        r.duplicate_stream_bytes,
        r.uncompressed_stream_bytes,
        r.embedded_bytes
      )
    );
  }
  println!(
    "Ghostscript: {}",
    if r.ghostscript.available {
      crate::msg!(
        "analyze.gs_available",
        r.ghostscript.path.as_deref().unwrap_or("?")
      )
    } else {
      crate::msg!("analyze.gs_unavailable")
    }
  );
  if r.resource_pruning.skipped_pages > 0 {
    let items: Vec<String> = r
      .resource_pruning
      .skip_reasons
      .iter()
      .map(|(k, v)| format!("{k}={}", crate::msg!("analyze.pages_count", v)))
      .collect();
    println!(
      "{}",
      crate::msg!(
        "analyze.pruning_line",
        r.resource_pruning.eligible_pages,
        r.resource_pruning.skipped_pages,
        items.join(&crate::msg!("analyze.list_separator"))
      )
    );
  }
  println!(
    "{}",
    crate::msg!(
      "analyze.verification_line",
      r.verification_baseline.text_pages,
      r.verification_baseline.image_draws,
      r.verification_baseline.dangling_references
    )
  );
  println!("{}", crate::msg!("analyze.diagnosis_heading"));
  for reason in &r.reasons_display {
    println!("  {reason}");
  }
  if r.constraint_codes.iter().any(|c| c == "signature") {
    return;
  }
  println!(
    "{}",
    crate::msg!(
      "analyze.recommended_preserve",
      r.recommended_preserve,
      r.input
    )
  );
  println!(
    "{}",
    crate::msg!(
      "analyze.predicted_smallest",
      r.predicted_smallest,
      r.predicted_basis_display
    )
  );
  if !r.claims.is_empty() {
    println!("{}", crate::msg!("analyze.claims_note"));
  } else {
    println!("{}", crate::msg!("analyze.prediction_note"));
  }
}
