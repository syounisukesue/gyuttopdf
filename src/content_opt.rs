use crate::*;

// ---------- Drawing command shortening ----------

pub(crate) fn optimize_content_streams(
  doc: &mut Document,
  contexts: &[Context],
  stats: &mut Stats,
) {
  let mut resources_by_stream: BTreeMap<ObjectId, Vec<Option<Dictionary>>> = BTreeMap::new();
  for ctx in contexts {
    resources_by_stream
      .entry(ctx.stream_id)
      .or_default()
      .push(ctx.resources.clone());
  }
  for (stream_id, resources_list) in resources_by_stream {
    let Some(ops) = parse_content(doc, stream_id) else {
      continue;
    };
    if ops.iter().any(|op| op.operator == "BI") {
      continue; // do not rewrite inline images
    }
    let Some((original_len, original_plain)) = doc
      .objects
      .get(&stream_id)
      .and_then(|o| o.as_stream().ok())
      .and_then(|s| {
        decompress_stream_limited(s, MAX_STREAM_DECOMPRESSED_BYTES)
          .ok()
          .map(|p| (s.content.len(), p))
      })
    else {
      continue;
    };
    let optimized = optimize_operations(doc, &ops, &resources_list);
    let Ok(encoded) = Content {
      operations: optimized,
    }
    .encode() else {
      continue;
    };
    let encoded = shorten_numeric_literals(&encoded);
    let Some(reparsed) = Content::decode_strict(&encoded).ok().map(|c| c.operations) else {
      stats
        .notes
        .push(crate::msg!("content.verify_failed_kept"));
      continue;
    };
    if !operations_equivalent(&ops, &reparsed) {
      stats
        .notes
        .push(crate::msg!("content.verify_failed_kept"));
      continue;
    }
    let new_len = flate(&encoded).len();
    let baseline = original_len.min(flate(&original_plain).len());
    if new_len >= baseline {
      continue;
    }
    if let Some(stream) = doc
      .objects
      .get_mut(&stream_id)
      .and_then(|o| o.as_stream_mut().ok())
    {
      stream.set_plain_content(encoded);
      stats.content_streams += 1;
      stats.content_bytes_saved += baseline as i64 - new_len as i64;
    }
  }
}

#[derive(Clone, Default)]
pub(crate) struct ColorSide {
  pub(crate) cs: Option<Vec<u8>>,
  pub(crate) collapsed_from: Option<Vec<u8>>,
  pub(crate) last_val: Option<(String, Vec<i64>)>,
}

#[derive(Clone, Default)]
struct OptState {
  fill: ColorSide,
  stroke: ColorSide,
  font: Option<(Vec<u8>, i64)>,
  last_gs: Option<Vec<u8>>,
}

fn quantize(ops: &[Object]) -> Option<Vec<i64>> {
  ops
    .iter()
    .map(|o| o.as_float_f64().ok().map(|v| (v * 10_000.0).round() as i64))
    .collect()
}

pub(crate) fn is_identity_cm(op: &Operation) -> bool {
  operands_matrix(op).is_some_and(|m| {
    (m[0] - 1.0).abs() < 1e-6
      && m[1].abs() < 1e-6
      && m[2].abs() < 1e-6
      && (m[3] - 1.0).abs() < 1e-6
      && m[4].abs() < 1e-6
      && m[5].abs() < 1e-6
  })
}

fn emit_color_if_changed(side: &mut ColorSide, op: Operation, out: &mut Vec<Operation>) {
  if let Some(q) = quantize(&op.operands) {
    let key = (op.operator.clone(), q);
    if side.last_val.as_ref() == Some(&key) {
      return;
    }
    side.last_val = Some(key);
  } else {
    side.last_val = None;
  }
  out.push(op);
}

fn cmyk_gray_value(op: &Operation) -> Option<f64> {
  if op.operands.len() != 4 {
    return None;
  }
  let c = op.operands[0].as_float_f64().ok()?;
  let m = op.operands[1].as_float_f64().ok()?;
  let y = op.operands[2].as_float_f64().ok()?;
  let k = op.operands[3].as_float_f64().ok()?;
  if c.abs() <= 1e-6 && m.abs() <= 1e-6 && y.abs() <= 1e-6 {
    Some((1.0 - k).clamp(0.0, 1.0))
  } else {
    None
  }
}

pub(crate) fn optimize_operations(
  doc: &Document,
  ops: &[Operation],
  resources_list: &[Option<Dictionary>],
) -> Vec<Operation> {
  let mut out: Vec<Operation> = Vec::with_capacity(ops.len());
  let mut st = OptState::default();
  let mut saved: Vec<OptState> = Vec::new();

  let mut i = 0;
  while i < ops.len() {
    if let Some(rect) = match_rectangle(&ops[i..]) {
      st.last_gs = None;
      out.push(rect);
      i += 5;
      continue;
    }
    let op = &ops[i];
    let next = ops.get(i + 1);
    i += 1;
    if op.operator != "gs" {
      st.last_gs = None;
    }
    match op.operator.as_str() {
      "q" => {
        saved.push(st.clone());
        out.push(op.clone());
      }
      "Q" => {
        if let Some(prev) = saved.pop() {
          st = prev;
        }
        if out.last().is_some_and(|o| o.operator == "q") {
          out.pop();
        } else {
          out.push(op.clone());
        }
      }
      "cm" if is_identity_cm(op) => {}
      "Tf" => {
        if let (Some(name), Some(size)) = (
          op.operands.first().and_then(|o| o.as_name().ok()),
          op.operands.get(1).and_then(|o| o.as_float_f64().ok()),
        ) {
          let key = (name.to_vec(), (size * 1000.0).round() as i64);
          if st.font.as_ref() == Some(&key) {
            continue;
          }
          st.font = Some(key);
        } else {
          st.font = None;
        }
        out.push(round_operation(op.clone()));
      }
      "gs" => {
        if let Some(name) = op.operands.first().and_then(|o| o.as_name().ok()) {
          if st.last_gs.as_deref() == Some(name) {
            continue;
          }
          st.last_gs = Some(name.to_vec());
        }
        // gs can change the font, color space, and transparency together, so
        // reset color/font tracking to be safe
        st.font = None;
        st.fill.last_val = None;
        st.stroke.last_val = None;
        out.push(op.clone());
      }
      "Do" => {
        st.font = None;
        st.fill.last_val = None;
        st.stroke.last_val = None;
        out.push(op.clone());
      }
      "cs" => handle_cs(op, next, &mut st.fill, "sc", &mut out),
      "CS" => handle_cs(op, next, &mut st.stroke, "SC", &mut out),
      "sc" | "scn" => handle_sc(doc, op, &mut st.fill, "g", "cs", resources_list, &mut out),
      "SC" | "SCN" => handle_sc(doc, op, &mut st.stroke, "G", "CS", resources_list, &mut out),
      "rg" => {
        if let Some(gray) = gray_value(op) {
          st.fill.cs = Some(b"DeviceGray".to_vec());
          st.fill.collapsed_from = None;
          emit_color_if_changed(
            &mut st.fill,
            Operation::new("g", vec![number(gray)]),
            &mut out,
          );
        } else {
          st.fill.cs = Some(b"DeviceRGB".to_vec());
          st.fill.collapsed_from = None;
          emit_color_if_changed(&mut st.fill, round_operation(op.clone()), &mut out);
        }
      }
      "RG" => {
        if let Some(gray) = gray_value(op) {
          st.stroke.cs = Some(b"DeviceGray".to_vec());
          st.stroke.collapsed_from = None;
          emit_color_if_changed(
            &mut st.stroke,
            Operation::new("G", vec![number(gray)]),
            &mut out,
          );
        } else {
          st.stroke.cs = Some(b"DeviceRGB".to_vec());
          st.stroke.collapsed_from = None;
          emit_color_if_changed(&mut st.stroke, round_operation(op.clone()), &mut out);
        }
      }
      "g" => {
        st.fill.cs = Some(b"DeviceGray".to_vec());
        st.fill.collapsed_from = None;
        emit_color_if_changed(&mut st.fill, round_operation(op.clone()), &mut out);
      }
      "G" => {
        st.stroke.cs = Some(b"DeviceGray".to_vec());
        st.stroke.collapsed_from = None;
        emit_color_if_changed(&mut st.stroke, round_operation(op.clone()), &mut out);
      }
      "k" => {
        if let Some(gray) = cmyk_gray_value(op) {
          st.fill.cs = Some(b"DeviceGray".to_vec());
          st.fill.collapsed_from = None;
          emit_color_if_changed(
            &mut st.fill,
            Operation::new("g", vec![number(gray)]),
            &mut out,
          );
        } else {
          st.fill.cs = Some(b"DeviceCMYK".to_vec());
          st.fill.collapsed_from = None;
          emit_color_if_changed(&mut st.fill, round_operation(op.clone()), &mut out);
        }
      }
      "K" => {
        if let Some(gray) = cmyk_gray_value(op) {
          st.stroke.cs = Some(b"DeviceGray".to_vec());
          st.stroke.collapsed_from = None;
          emit_color_if_changed(
            &mut st.stroke,
            Operation::new("G", vec![number(gray)]),
            &mut out,
          );
        } else {
          st.stroke.cs = Some(b"DeviceCMYK".to_vec());
          st.stroke.collapsed_from = None;
          emit_color_if_changed(&mut st.stroke, round_operation(op.clone()), &mut out);
        }
      }
      _ => out.push(round_operation(op.clone())),
    }
  }
  out
}

pub(crate) fn handle_cs(
  op: &Operation,
  next: Option<&Operation>,
  side: &mut ColorSide,
  sc_op: &str,
  out: &mut Vec<Operation>,
) {
  let name = op
    .operands
    .first()
    .and_then(|o| o.as_name().ok())
    .map(|n| n.to_vec());
  if let (Some(orig), Some(name)) = (&side.collapsed_from, &name)
    && orig == name
    && let Some(next) = next
  {
    let scn_op = if sc_op == "sc" { "scn" } else { "SCN" };
    let next_is_gray_sc =
      (next.operator == sc_op || next.operator == scn_op) && gray_value(next).is_some();
    if next_is_gray_sc {
      return;
    }
  }
  side.cs = name;
  side.collapsed_from = None;
  side.last_val = None;
  out.push(op.clone());
}

pub(crate) fn handle_sc(
  doc: &Document,
  op: &Operation,
  side: &mut ColorSide,
  gray_op: &str,
  cs_op: &str,
  resources_list: &[Option<Dictionary>],
  out: &mut Vec<Operation>,
) {
  if let Some(gray) = gray_value(op) {
    let can_collapse = side.collapsed_from.is_some()
      || side
        .cs
        .as_deref()
        .map(|cs| is_device_rgb(doc, cs, resources_list))
        .unwrap_or(false);
    if can_collapse {
      if side.collapsed_from.is_none() {
        side.collapsed_from = side.cs.clone();
      }
      emit_color_if_changed(side, Operation::new(gray_op, vec![number(gray)]), out);
      return;
    }
  }
  if let Some(orig) = side.collapsed_from.take() {
    out.push(Operation::new(cs_op, vec![Object::Name(orig.clone())]));
    side.cs = Some(orig);
    side.last_val = None;
  }
  emit_color_if_changed(side, round_operation(op.clone()), out);
}

pub(crate) fn gray_value(op: &Operation) -> Option<f64> {
  if op.operands.len() != 3 {
    return None;
  }
  let r = op.operands[0].as_float_f64().ok()?;
  let g = op.operands[1].as_float_f64().ok()?;
  let b = op.operands[2].as_float_f64().ok()?;
  if (r - g).abs() > 1e-6 || (g - b).abs() > 1e-6 {
    return None;
  }
  Some(r)
}

pub(crate) fn is_device_rgb(
  doc: &Document,
  cs: &[u8],
  resources_list: &[Option<Dictionary>],
) -> bool {
  if cs == b"DeviceRGB" {
    return true;
  }
  !resources_list.is_empty()
    && resources_list.iter().all(|resources| {
      let map = resource_map(doc, resources.as_ref(), b"ColorSpace");
      match map.get(cs).and_then(|v| deref(doc, v)).map(|(_, o)| o) {
        Some(Object::Name(n)) => n == b"DeviceRGB",
        Some(Object::Array(a)) => {
          a.len() == 1 && a.first().and_then(|o| o.as_name().ok()) == Some(b"DeviceRGB".as_slice())
        }
        _ => false,
      }
    })
}

pub(crate) fn match_rectangle(ops: &[Operation]) -> Option<Operation> {
  if ops.len() < 5 {
    return None;
  }
  let names: Vec<&str> = ops[..5].iter().map(|o| o.operator.as_str()).collect();
  if names != ["m", "l", "l", "l", "h"] {
    return None;
  }
  let pt = |op: &Operation| -> Option<(f64, f64)> {
    Some((
      op.operands.first()?.as_float_f64().ok()?,
      op.operands.get(1)?.as_float_f64().ok()?,
    ))
  };
  let (p0, p1, p2, p3) = (pt(&ops[0])?, pt(&ops[1])?, pt(&ops[2])?, pt(&ops[3])?);
  let eps = 1e-6;
  let axis = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < eps || (a.1 - b.1).abs() < eps;
  if !axis(p0, p1) || !axis(p1, p2) || !axis(p2, p3) || !axis(p3, p0) {
    return None;
  }
  if (p0.0 - p2.0).abs() < eps || (p0.1 - p2.1).abs() < eps {
    return None;
  }
  let xs = [p0.0, p1.0, p2.0, p3.0];
  let ys = [p0.1, p1.1, p2.1, p3.1];
  let x_min = xs.iter().fold(f64::INFINITY, |a, &b| a.min(b));
  let x_max = xs.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b));
  let y_min = ys.iter().fold(f64::INFINITY, |a, &b| a.min(b));
  let y_max = ys.iter().fold(f64::NEG_INFINITY, |a, &b| a.max(b));
  for p in [p0, p1, p2, p3] {
    let on_x = (p.0 - x_min).abs() < eps || (p.0 - x_max).abs() < eps;
    let on_y = (p.1 - y_min).abs() < eps || (p.1 - y_max).abs() < eps;
    if !on_x || !on_y {
      return None;
    }
  }
  Some(Operation::new(
    "re",
    vec![
      number(x_min),
      number(y_min),
      number(x_max - x_min),
      number(y_max - y_min),
    ],
  ))
}

/// Round a real number to 4 decimal places. Nonzero values below 0.01 in absolute
/// value are rounded to
/// 4 significant digits so cm / Tm do not collapse to 0, and tiny values (absolute
/// value below 1e-12, such as rotation error) and non-finite values fall to 0.
pub(crate) fn round_f64(v: f64) -> f64 {
  if !v.is_finite() || v == 0.0 || v.abs() < 1e-12 {
    0.0
  } else if v.abs() < 0.01 {
    let exp = 3 - v.abs().log10().floor() as i32;
    let scale = 10f64.powi(exp);
    (v * scale).round() / scale
  } else {
    (v * 10_000.0).round() / 10_000.0
  }
}

pub(crate) fn number(v: f64) -> Object {
  let rounded = round_f64(v);
  if rounded.fract() == 0.0 && rounded.abs() < 1e15 {
    Object::Integer(rounded as i64)
  } else {
    Object::Real(rounded)
  }
}

pub(crate) fn round_operation(mut op: Operation) -> Operation {
  fn round_obj(obj: &mut Object) {
    match obj {
      Object::Real(v) => *obj = number(*v),
      Object::Array(a) => a.iter_mut().for_each(round_obj),
      _ => {}
    }
  }
  op.operands.iter_mut().for_each(round_obj);
  op
}

#[cfg(test)]
mod tests {
  use super::*;

  fn op(name: &str, operands: Vec<Object>) -> Operation {
    Operation::new(name, operands)
  }

  fn real(v: f64) -> Object {
    Object::Real(v)
  }

  #[test]
  fn rectangle_collapses_and_non_rectangle_kept() {
    let ops = vec![
      op("m", vec![real(10.0), real(20.0)]),
      op("l", vec![real(110.0), real(20.0)]),
      op("l", vec![real(110.0), real(70.0)]),
      op("l", vec![real(10.0), real(70.0)]),
      op("h", vec![]),
    ];
    assert_eq!(match_rectangle(&ops).unwrap().operator, "re");
    let bad = vec![
      op("m", vec![real(0.0), real(0.0)]),
      op("l", vec![real(10.0), real(10.0)]),
      op("l", vec![real(20.0), real(0.0)]),
      op("l", vec![real(30.0), real(10.0)]),
      op("h", vec![]),
    ];
    assert!(match_rectangle(&bad).is_none());
  }

  #[test]
  fn gray_and_redundant_state_and_short_numbers() {
    let doc = Document::new();
    let ops = vec![
      op("q", vec![]),
      op("Q", vec![]),
      op(
        "cm",
        vec![
          real(1.0),
          real(0.0),
          real(0.0),
          real(1.0),
          real(0.0),
          real(0.0),
        ],
      ),
      op("Tf", vec![Object::Name(b"F1".to_vec()), real(12.0)]),
      op("Tf", vec![Object::Name(b"F1".to_vec()), real(12.0)]),
      op("rg", vec![real(0.5), real(0.5), real(0.5)]),
      op("k", vec![real(0.0), real(0.0), real(0.0), real(0.5)]),
      op("re", vec![real(0.0), real(0.0), real(10.0), real(10.0)]),
      op("f", vec![]),
    ];
    let out = optimize_operations(&doc, &ops, &[None]);
    let names: Vec<&str> = out.iter().map(|o| o.operator.as_str()).collect();
    assert_eq!(names, ["Tf", "g", "re", "f"]);
    assert_eq!(
      shorten_numeric_literals(b"0.5 -0.25 (0.5) /N0.5 g"),
      b".5 -.25 (0.5) /N0.5 g"
    );
    assert_eq!(number(0.000123456), Object::Real(0.0001235));
    assert_eq!(number(6.12e-17), Object::Integer(0));
  }
}
