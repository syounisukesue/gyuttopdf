use crate::*;

// ---------- Image display sizes ----------

pub(crate) type Matrix = [f64; 6];

pub(crate) fn mat_mul(m: Matrix, n: Matrix) -> Matrix {
  // Composition applying n after m (PDF row-vector convention)
  [
    m[0] * n[0] + m[1] * n[2],
    m[0] * n[1] + m[1] * n[3],
    m[2] * n[0] + m[3] * n[2],
    m[2] * n[1] + m[3] * n[3],
    m[4] * n[0] + m[5] * n[2] + n[4],
    m[4] * n[1] + m[5] * n[3] + n[5],
  ]
}

pub(crate) fn operands_matrix(op: &Operation) -> Option<Matrix> {
  if op.operands.len() != 6 {
    return None;
  }
  let mut m = [0.0; 6];
  for (i, o) in op.operands.iter().enumerate() {
    m[i] = o.as_float_f64().ok()?;
  }
  Some(m)
}

pub(crate) fn array_matrix(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<Matrix> {
  let a = get(doc, dict, key)?.as_array().ok()?;
  if a.len() != 6 {
    return None;
  }
  let mut m = [0.0; 6];
  for (i, v) in a.iter().enumerate() {
    m[i] = v.as_float_f64().ok()?;
  }
  Some(m)
}

/// Image object ID to maximum display size (pt).
/// Images unreachable from pages are absent (= not downscaled).
pub(crate) fn image_display_sizes(doc: &Document) -> HashMap<ObjectId, (f64, f64)> {
  let mut sizes: HashMap<ObjectId, (f64, f64)> = HashMap::new();
  for (_, page_id) in doc.get_pages() {
    let resources = page_resources(doc, page_id);
    for sid in doc.get_page_contents(page_id) {
      let mut stack = Vec::new();
      walk_content(
        doc,
        sid,
        resources.as_ref(),
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        &mut stack,
        &mut sizes,
      );
    }
    // Annotation appearance streams are displayed at the Rect size
    let Some(page) = doc.objects.get(&page_id).and_then(dict_of) else {
      continue;
    };
    let Some(annots) = get(doc, page, b"Annots")
      .and_then(|o| o.as_array().ok())
      .cloned()
    else {
      continue;
    };
    for annot in &annots {
      let Some((_, annot_obj)) = deref(doc, annot) else {
        continue;
      };
      let Some(annot_dict) = dict_of(annot_obj) else {
        continue;
      };
      let rect: Vec<f64> = get(doc, annot_dict, b"Rect")
        .and_then(|o| o.as_array().ok())
        .map(|r| r.iter().filter_map(|o| o.as_float_f64().ok()).collect())
        .unwrap_or_default();
      let (rw, rh) = if rect.len() == 4 {
        ((rect[2] - rect[0]).abs(), (rect[3] - rect[1]).abs())
      } else {
        (0.0, 0.0)
      };
      let Some(ap) = get(doc, annot_dict, b"AP").and_then(dict_of) else {
        continue;
      };
      let Ok(n_id) = ap.get(b"N").and_then(|o| o.as_reference()) else {
        continue;
      };
      let Some(form) = doc.objects.get(&n_id).and_then(|o| o.as_stream().ok()) else {
        continue;
      };
      let bbox: Vec<f64> = get(doc, &form.dict, b"BBox")
        .and_then(|o| o.as_array().ok())
        .map(|r| r.iter().filter_map(|o| o.as_float_f64().ok()).collect())
        .unwrap_or_default();
      let (sx, sy) = if bbox.len() == 4 && rw > 0.0 && (bbox[2] - bbox[0]).abs() > 0.0 {
        (
          rw / (bbox[2] - bbox[0]).abs(),
          rh / (bbox[3] - bbox[1]).abs().max(1.0),
        )
      } else {
        (1.0, 1.0)
      };
      let res = get(doc, &form.dict, b"Resources")
        .and_then(dict_of)
        .cloned();
      let mut stack = Vec::new();
      walk_content(
        doc,
        n_id,
        res.as_ref().or(resources.as_ref()),
        [sx, 0.0, 0.0, sy, 0.0, 0.0],
        &mut stack,
        &mut sizes,
      );
    }
  }
  sizes
}

pub(crate) fn walk_content(
  doc: &Document,
  stream_id: ObjectId,
  resources: Option<&Dictionary>,
  initial_ctm: Matrix,
  stack: &mut Vec<ObjectId>,
  sizes: &mut HashMap<ObjectId, (f64, f64)>,
) {
  if stack.len() > 12 || stack.contains(&stream_id) {
    return;
  }
  let Some(ops) = parse_content(doc, stream_id) else {
    return;
  };
  let xobjects = resource_map(doc, resources, b"XObject");
  let mut ctm = initial_ctm;
  let mut saved: Vec<Matrix> = Vec::new();
  stack.push(stream_id);
  for op in &ops {
    match op.operator.as_str() {
      "q" => saved.push(ctm),
      "Q" => {
        if let Some(m) = saved.pop() {
          ctm = m;
        }
      }
      "cm" => {
        if let Some(m) = operands_matrix(op) {
          ctm = mat_mul(m, ctm);
        }
      }
      "Do" => {
        let Some(name) = op.operands.first().and_then(|o| o.as_name().ok()) else {
          continue;
        };
        let Some(target) = xobjects.get(name) else {
          continue;
        };
        let Ok(target_id) = target.as_reference() else {
          continue;
        };
        let Some(stream) = doc.objects.get(&target_id).and_then(|o| o.as_stream().ok()) else {
          continue;
        };
        match get_name(doc, &stream.dict, b"Subtype") {
          Some(b"Image") => {
            let (w_pt, h_pt) = ctm_image_span(ctm);
            let e = sizes.entry(target_id).or_insert((0.0, 0.0));
            e.0 = e.0.max(w_pt);
            e.1 = e.1.max(h_pt);
          }
          Some(b"Form") => {
            let form_matrix =
              array_matrix(doc, &stream.dict, b"Matrix").unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            let res = get(doc, &stream.dict, b"Resources")
              .and_then(dict_of)
              .cloned();
            walk_content(
              doc,
              target_id,
              res.as_ref().or(resources),
              mat_mul(form_matrix, ctm),
              stack,
              sizes,
            );
          }
          _ => {}
        }
      }
      _ => {}
    }
  }
  stack.pop();
}

/// Display size (pt) where a unit-square image lands under the CTM.
/// When orthogonal, keep each side length as-is; only with skew, multiply by the
/// maximum stretch factor for the non-orthogonal angle.
pub(crate) fn ctm_image_span(ctm: Matrix) -> (f64, f64) {
  let (a, b, c, d) = (ctm[0], ctm[1], ctm[2], ctm[3]);
  let lx = (a * a + b * b).sqrt();
  let ly = (c * c + d * d).sqrt();
  if lx == 0.0 || ly == 0.0 {
    return (lx, ly);
  }
  let cos_theta = ((a * c + b * d).abs() / (lx * ly)).min(1.0);
  let skew = (1.0 + cos_theta).sqrt();
  (lx * skew, ly * skew)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn orthogonal_keeps_aspect_and_skew_inflates_safely() {
    let (w, h) = ctm_image_span([400.0, 0.0, 0.0, 100.0, 0.0, 0.0]);
    assert!((w - 400.0).abs() < 1e-9 && (h - 100.0).abs() < 1e-9);
    let (sw, sh) = ctm_image_span([100.0, 0.0, 100.0, 100.0, 0.0, 0.0]);
    assert!(sw > 130.0 && sh > 180.0);
  }
}
