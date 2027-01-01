use crate::*;
use serde::Serialize;

// Detailed --analyze measurements: entry point, filter totals, redundant-state estimate.

#[derive(Default, Serialize)]
pub(crate) struct RedundantStateMetrics {
  pub(crate) ops: usize,
  pub(crate) estimated_bytes: usize,
}

#[derive(Default, Serialize)]
pub(crate) struct ImageMetrics {
  pub(crate) analyzed_images: usize,
  pub(crate) placed_images: usize,
  pub(crate) avg_visible_ratio: Option<f64>,
  pub(crate) clipped_images: usize,
  pub(crate) duplicate_images: usize,
  pub(crate) duplicate_bytes: usize,
  pub(crate) duplicate_ratio: f64,
  pub(crate) colors_le_2: usize,
  pub(crate) colors_le_16: usize,
  pub(crate) colors_le_256: usize,
  pub(crate) gray_images: usize,
  pub(crate) rgb_effectively_gray: usize,
  pub(crate) rgb_effectively_gray_bytes: usize,
  pub(crate) grayscale_ratio: f64,
  pub(crate) smask_total: usize,
  pub(crate) smask_trivial_opaque: usize,
  pub(crate) smask_trivial_binary: usize,
}

#[derive(Serialize)]
pub(crate) struct FontDetail {
  pub(crate) object_id: String,
  pub(crate) base_font: String,
  pub(crate) subtype: String,
  pub(crate) stream_bytes: usize,
  pub(crate) plain_bytes: Option<usize>,
  pub(crate) used_cids: usize,
  pub(crate) max_cid: Option<u16>,
  pub(crate) is_form_font: bool,
  pub(crate) tables: BTreeMap<String, usize>,
}

pub(crate) struct DetailedMetrics {
  pub(crate) filter_bytes: BTreeMap<String, usize>,
  pub(crate) skipped_reasons: BTreeMap<String, usize>,
  pub(crate) redundant_state: RedundantStateMetrics,
  pub(crate) image_metrics: ImageMetrics,
  pub(crate) font_details: Vec<FontDetail>,
}

pub(crate) fn add_skip(map: &mut BTreeMap<String, usize>, reason: &str, bytes: usize) {
  if bytes > 0 {
    *map.entry(reason.to_string()).or_default() += bytes;
  }
}

pub(crate) fn collect_detailed_metrics(doc: &Document) -> DetailedMetrics {
  let contexts = collect_contexts(doc);
  let form_fonts: HashSet<ObjectId> = collect_form_fonts(doc)
    .map(|m| m.into_keys().collect())
    .unwrap_or_default();
  let filter_bytes = collect_filter_bytes(doc);
  let redundant_state = estimate_redundant_state(doc, &contexts);
  let mut skipped_reasons = BTreeMap::new();
  let image_metrics = crate::analyze_images::analyze_images(doc, &mut skipped_reasons);
  let font_details =
    crate::analyze_fonts::analyze_fonts(doc, &contexts, &form_fonts, &mut skipped_reasons);
  DetailedMetrics {
    filter_bytes,
    skipped_reasons,
    redundant_state,
    image_metrics,
    font_details,
  }
}

fn collect_filter_bytes(doc: &Document) -> BTreeMap<String, usize> {
  let mut out: BTreeMap<String, usize> = BTreeMap::new();
  for obj in doc.objects.values() {
    let Object::Stream(s) = obj else { continue };
    if s.content.is_empty() {
      continue;
    }
    let fs = filter_names(s);
    let label = if fs.is_empty() {
      "uncompressed".to_string()
    } else {
      fs.iter()
        .map(|f| String::from_utf8_lossy(f).into_owned())
        .collect::<Vec<_>>()
        .join("+")
    };
    *out.entry(label).or_default() += s.content.len();
  }
  out
}

#[derive(Clone, Default)]
struct TrackedState {
  font: Option<(Vec<u8>, i64)>,
  fill: Option<(String, Vec<i64>)>,
  stroke: Option<(String, Vec<i64>)>,
  last_gs: Option<Vec<u8>>,
}

fn quantize_nums(ops: &[Object]) -> Option<Vec<i64>> {
  ops
    .iter()
    .map(|o| o.as_float_f64().ok().map(|v| (v * 10_000.0).round() as i64))
    .collect()
}

fn est_op_bytes(op: &Operation) -> usize {
  let mut n = op.operator.len() + 1;
  for o in &op.operands {
    n += match o {
      Object::Integer(v) => v.to_string().len() + 1,
      Object::Real(v) => format!("{v:.4}").trim_end_matches('0').len() + 1,
      Object::Name(name) => name.len() + 2,
      Object::String(s, _) => s.len() + 3,
      Object::Array(a) => a.len() * 4 + 3,
      _ => 4,
    };
  }
  n
}

fn is_identity_cm(op: &Operation) -> bool {
  operands_matrix(op).is_some_and(|m| {
    (m[0] - 1.0).abs() < 1e-6
      && m[1].abs() < 1e-6
      && m[2].abs() < 1e-6
      && (m[3] - 1.0).abs() < 1e-6
      && m[4].abs() < 1e-6
      && m[5].abs() < 1e-6
  })
}

fn estimate_redundant_state(doc: &Document, contexts: &[Context]) -> RedundantStateMetrics {
  let mut metrics = RedundantStateMetrics::default();
  let mut seen: HashSet<ObjectId> = HashSet::new();
  for ctx in contexts {
    if !seen.insert(ctx.stream_id) {
      continue;
    }
    let Some(ops) = parse_content(doc, ctx.stream_id) else {
      continue;
    };
    let mut state = TrackedState::default();
    let mut stack: Vec<TrackedState> = Vec::new();
    let mut i = 0;
    while i < ops.len() {
      let op = &ops[i];
      if op.operator == "q" && ops.get(i + 1).is_some_and(|n| n.operator == "Q") {
        metrics.ops += 2;
        metrics.estimated_bytes += 4;
        i += 2;
        continue;
      }
      match op.operator.as_str() {
        "q" => stack.push(state.clone()),
        "Q" => state = stack.pop().unwrap_or_default(),
        "cm" if is_identity_cm(op) => {
          metrics.ops += 1;
          metrics.estimated_bytes += est_op_bytes(op);
        }
        "Tf" => {
          if let (Some(name), Some(size)) = (
            op.operands.first().and_then(|o| o.as_name().ok()),
            op.operands.get(1).and_then(|o| o.as_float_f64().ok()),
          ) {
            let key = (name.to_vec(), (size * 1000.0).round() as i64);
            if state.font.as_ref() == Some(&key) {
              metrics.ops += 1;
              metrics.estimated_bytes += est_op_bytes(op);
            } else {
              state.font = Some(key);
            }
          }
        }
        "cs" => state.fill = None,
        "CS" => state.stroke = None,
        "g" | "rg" | "k" | "sc" | "scn" => {
          if let Some(nums) = quantize_nums(&op.operands) {
            let key = (op.operator.clone(), nums);
            if state.fill.as_ref() == Some(&key) {
              metrics.ops += 1;
              metrics.estimated_bytes += est_op_bytes(op);
            } else {
              state.fill = Some(key);
            }
          } else {
            state.fill = None;
          }
        }
        "G" | "RG" | "K" | "SC" | "SCN" => {
          if let Some(nums) = quantize_nums(&op.operands) {
            let key = (op.operator.clone(), nums);
            if state.stroke.as_ref() == Some(&key) {
              metrics.ops += 1;
              metrics.estimated_bytes += est_op_bytes(op);
            } else {
              state.stroke = Some(key);
            }
          } else {
            state.stroke = None;
          }
        }
        "gs" => {
          if let Some(name) = op.operands.first().and_then(|o| o.as_name().ok()) {
            if state.last_gs.as_deref() == Some(name) {
              metrics.ops += 1;
              metrics.estimated_bytes += est_op_bytes(op);
            } else {
              state.last_gs = Some(name.to_vec());
            }
          }
        }
        _ => state.last_gs = None,
      }
      i += 1;
    }
  }
  metrics
}

#[cfg(test)]
mod tests {
  #[test]
  fn visibility_and_sfnt_table_parser_work() {
    let r_full = crate::analyze_images::ctm_visible_ratio(
      [100.0, 0.0, 0.0, 100.0, 10.0, 10.0],
      [0.0, 0.0, 200.0, 200.0],
    );
    assert!((r_full - 1.0).abs() < 1e-9);
    let r_half = crate::analyze_images::ctm_visible_ratio(
      [100.0, 0.0, 0.0, 100.0, 150.0, 10.0],
      [0.0, 0.0, 200.0, 200.0],
    );
    assert!((r_half - 0.5).abs() < 1e-9);

    let mut ttf = vec![0, 1, 0, 0, 0, 1, 0, 16, 0, 0, 0, 0];
    ttf.extend_from_slice(b"glyf");
    ttf.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 28, 0, 0, 1, 0]);
    let tables = crate::analyze_fonts::sfnt_tables(&ttf);
    assert_eq!(tables.get("glyf"), Some(&256));
  }
}
