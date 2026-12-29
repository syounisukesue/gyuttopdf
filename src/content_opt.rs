use crate::*;

// ---------- 描画コマンドの短縮 ----------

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
      continue; // インライン画像は書き直さない
    }
    let Some((original_len, original_plain)) = doc
      .objects
      .get(&stream_id)
      .and_then(|o| o.as_stream().ok())
      .and_then(|s| s.decompressed_content().ok().map(|p| (s.content.len(), p)))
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
    // 書き直した結果を読み戻し、色設定と矩形短縮を除いて
    // 元の演算子列と一致することを確かめる。解析や書き出しで
    // 演算子が落ちた場合はそのストリームを触らない。
    let Some(reparsed) = Content::decode_strict(&encoded).ok().map(|c| c.operations) else {
      stats
        .notes
        .push("描画コマンドの検証に失敗したストリームを残した".into());
      continue;
    };
    if !operations_equivalent(&ops, &reparsed) {
      stats
        .notes
        .push("描画コマンドの検証に失敗したストリームを残した".into());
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

/// 塗り/線それぞれの色空間状態。
/// `collapsed_from` が Some の間、実際の色空間は DeviceGray に切り替わっており、
/// 元の色空間名を保持している。灰色でない色が来たら元へ戻す。
#[derive(Clone, Default)]
pub(crate) struct ColorSide {
  pub(crate) cs: Option<Vec<u8>>,
  pub(crate) collapsed_from: Option<Vec<u8>>,
}

pub(crate) fn optimize_operations(
  doc: &Document,
  ops: &[Operation],
  resources_list: &[Option<Dictionary>],
) -> Vec<Operation> {
  let mut out: Vec<Operation> = Vec::with_capacity(ops.len());
  let mut fill = ColorSide::default();
  let mut stroke = ColorSide::default();
  let mut saved: Vec<(ColorSide, ColorSide)> = Vec::new();

  let mut i = 0;
  while i < ops.len() {
    if let Some(rect) = match_rectangle(&ops[i..]) {
      out.push(rect);
      i += 5;
      continue;
    }
    let op = &ops[i];
    let next = ops.get(i + 1);
    i += 1;
    match op.operator.as_str() {
      "q" => {
        saved.push((fill.clone(), stroke.clone()));
        out.push(op.clone());
      }
      "Q" => {
        if let Some((f, s)) = saved.pop() {
          fill = f;
          stroke = s;
        }
        out.push(op.clone());
      }
      "cs" => handle_cs(op, next, &mut fill, "sc", &mut out),
      "CS" => handle_cs(op, next, &mut stroke, "SC", &mut out),
      "sc" | "scn" => handle_sc(doc, op, &mut fill, "g", "cs", resources_list, &mut out),
      "SC" | "SCN" => handle_sc(doc, op, &mut stroke, "G", "CS", resources_list, &mut out),
      "rg" => {
        fill = ColorSide {
          cs: Some(b"DeviceRGB".to_vec()),
          collapsed_from: None,
        };
        out.push(round_operation(op.clone()));
      }
      "RG" => {
        stroke = ColorSide {
          cs: Some(b"DeviceRGB".to_vec()),
          collapsed_from: None,
        };
        out.push(round_operation(op.clone()));
      }
      "g" => {
        fill = ColorSide {
          cs: Some(b"DeviceGray".to_vec()),
          collapsed_from: None,
        };
        out.push(round_operation(op.clone()));
      }
      "G" => {
        stroke = ColorSide {
          cs: Some(b"DeviceGray".to_vec()),
          collapsed_from: None,
        };
        out.push(round_operation(op.clone()));
      }
      "k" => {
        fill = ColorSide {
          cs: Some(b"DeviceCMYK".to_vec()),
          collapsed_from: None,
        };
        out.push(round_operation(op.clone()));
      }
      "K" => {
        stroke = ColorSide {
          cs: Some(b"DeviceCMYK".to_vec()),
          collapsed_from: None,
        };
        out.push(round_operation(op.clone()));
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
  // 灰色に畳んだ状態で元の色空間の再指定が来て、直後に灰色の sc が続くなら
  // 再指定は落として畳んだままにする (cs は色を初期値に戻すので、
  // 間に描画が挟まる場合は落とせない。直後が sc の場合だけ落とす)。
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
      out.push(Operation::new(gray_op, vec![number(gray)]));
      return;
    }
  }
  // 灰色でない色: 畳んでいたら元の色空間へ戻してから書く
  if let Some(orig) = side.collapsed_from.take() {
    out.push(Operation::new(cs_op, vec![Object::Name(orig.clone())]));
    side.cs = Some(orig);
  }
  out.push(round_operation(op.clone()));
}

/// 3成分が等しい sc/SC なら灰色の値を返す。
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
  // ありうる全ての資源で DeviceRGB に解決できる場合だけ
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

/// m l l l h の軸平行矩形を re に置き換える。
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
  let p0 = pt(&ops[0])?;
  let p1 = pt(&ops[1])?;
  let p2 = pt(&ops[2])?;
  let p3 = pt(&ops[3])?;
  let eps = 1e-6;
  let axis_aligned =
    |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < eps || (a.1 - b.1).abs() < eps;
  if !axis_aligned(p0, p1)
    || !axis_aligned(p1, p2)
    || !axis_aligned(p2, p3)
    || !axis_aligned(p3, p0)
  {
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

/// 実数を小数4桁に丸める。整数になれば整数として書く。
pub(crate) fn number(v: f64) -> Object {
  let rounded = (v * 10_000.0).round() / 10_000.0;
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
      Object::Array(a) => {
        for item in a.iter_mut() {
          round_obj(item);
        }
      }
      _ => {}
    }
  }
  for operand in op.operands.iter_mut() {
    round_obj(operand);
  }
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
  fn rectangle_collapses() {
    let ops = vec![
      op("m", vec![real(10.0), real(20.0)]),
      op("l", vec![real(110.0), real(20.0)]),
      op("l", vec![real(110.0), real(70.0)]),
      op("l", vec![real(10.0), real(70.0)]),
      op("h", vec![]),
    ];
    let rect = match_rectangle(&ops).expect("矩形になるはず");
    assert_eq!(rect.operator, "re");
    assert_eq!(rect.operands.len(), 4);
  }

  #[test]
  fn non_rectangle_kept() {
    let ops = vec![
      op("m", vec![real(0.0), real(0.0)]),
      op("l", vec![real(10.0), real(10.0)]),
      op("l", vec![real(20.0), real(0.0)]),
      op("l", vec![real(30.0), real(10.0)]),
      op("h", vec![]),
    ];
    assert!(match_rectangle(&ops).is_none());
  }

  #[test]
  fn gray_run_collapses_and_restores() {
    let doc = Document::new();
    let ops = vec![
      op("cs", vec![Object::Name(b"DeviceRGB".to_vec())]),
      op("sc", vec![real(0.5), real(0.5), real(0.5)]),
      op("re", vec![real(0.0), real(0.0), real(10.0), real(10.0)]),
      op("f", vec![]),
      op("cs", vec![Object::Name(b"DeviceRGB".to_vec())]),
      op("sc", vec![real(0.25), real(0.25), real(0.25)]),
      op("re", vec![real(0.0), real(0.0), real(10.0), real(10.0)]),
      op("f", vec![]),
      // 灰色でない色が来たら色空間を戻す
      op("sc", vec![real(1.0), real(0.0), real(0.0)]),
      op("f", vec![]),
    ];
    let out = optimize_operations(&doc, &ops, &[None]);
    let names: Vec<&str> = out.iter().map(|o| o.operator.as_str()).collect();
    assert_eq!(
      names,
      ["cs", "g", "re", "f", "g", "re", "f", "cs", "sc", "f"]
    );
  }

  #[test]
  fn jpeg_components_reads_sof() {
    let mut data = vec![0xff, 0xd8];
    data.extend([0xff, 0xe0, 0x00, 0x04, 0x00, 0x00]);
    data.extend([0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x10, 0x00, 0x10, 0x03]);
    data.extend([0u8; 9]);
    assert_eq!(jpeg_components(&data), Some(3));
  }
}
