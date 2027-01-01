use crate::*;

// Color conversion (--gray / --rgb / --cmyk), equivalent to Ghostscript's
// ColorConversionStrategy. Images are converted in images.rs; here,
// color specifications in drawing commands and annotation colors are moved to
// the target color space.
// The conversion formulas are simple and use no ICC; color accuracy is not guaranteed.
// Shadings and patterns (tiling content streams, underlying colors, shading
// patterns) are converted too.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ColorTarget {
  Gray,
  Rgb,
  Cmyk,
  Mono,
}

/// Kind of the source color space. Keep means no conversion
/// (Indexed / Separation / Pattern / DeviceN / unknown).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SrcKind {
  Gray,
  Rgb,
  Cmyk,
  Keep,
}

fn luminance(r: f64, g: f64, b: f64) -> f64 {
  // ITU-R BT.601
  0.299 * r + 0.587 * g + 0.114 * b
}

fn cmyk_to_rgb(c: f64, m: f64, y: f64, k: f64) -> [f64; 3] {
  [
    1.0 - (c + k).min(1.0),
    1.0 - (m + k).min(1.0),
    1.0 - (y + k).min(1.0),
  ]
}

fn rgb_to_cmyk(r: f64, g: f64, b: f64) -> [f64; 4] {
  let k = 1.0 - r.max(g).max(b);
  if k >= 1.0 {
    return [0.0, 0.0, 0.0, 1.0];
  }
  [
    (1.0 - r - k) / (1.0 - k),
    (1.0 - g - k) / (1.0 - k),
    (1.0 - b - k) / (1.0 - k),
    k,
  ]
}

/// Convert color values to the target. None when no conversion is needed.
fn convert_values(
  v: &[f64],
  src: SrcKind,
  target: ColorTarget,
  mono_threshold: f64,
) -> Option<Vec<f64>> {
  let clamp = |x: f64| x.clamp(0.0, 1.0);
  let binarize = |lum: f64| if lum >= mono_threshold { 1.0 } else { 0.0 };
  match (src, target) {
    (SrcKind::Rgb, ColorTarget::Gray) if v.len() == 3 => {
      Some(vec![clamp(luminance(v[0], v[1], v[2]))])
    }
    (SrcKind::Cmyk, ColorTarget::Gray) if v.len() == 4 => {
      let [r, g, b] = cmyk_to_rgb(v[0], v[1], v[2], v[3]);
      Some(vec![clamp(luminance(r, g, b))])
    }
    (SrcKind::Gray, ColorTarget::Mono) if v.len() == 1 => Some(vec![binarize(clamp(v[0]))]),
    (SrcKind::Rgb, ColorTarget::Mono) if v.len() == 3 => {
      Some(vec![binarize(clamp(luminance(v[0], v[1], v[2])))])
    }
    (SrcKind::Cmyk, ColorTarget::Mono) if v.len() == 4 => {
      let [r, g, b] = cmyk_to_rgb(v[0], v[1], v[2], v[3]);
      Some(vec![binarize(clamp(luminance(r, g, b)))])
    }
    (SrcKind::Cmyk, ColorTarget::Rgb) if v.len() == 4 => Some(
      cmyk_to_rgb(v[0], v[1], v[2], v[3])
        .iter()
        .map(|&x| clamp(x))
        .collect(),
    ),
    (SrcKind::Rgb, ColorTarget::Cmyk) if v.len() == 3 => Some(
      rgb_to_cmyk(v[0], v[1], v[2])
        .iter()
        .map(|&x| clamp(x))
        .collect(),
    ),
    (SrcKind::Gray, ColorTarget::Cmyk) if v.len() == 1 => {
      Some(vec![0.0, 0.0, 0.0, clamp(1.0 - v[0])])
    }
    // Gray to Rgb stays DeviceGray. Everything else needs no conversion or is out of scope
    _ => None,
  }
}

fn target_space(target: ColorTarget) -> &'static [u8] {
  match target {
    ColorTarget::Gray | ColorTarget::Mono => b"DeviceGray",
    ColorTarget::Rgb => b"DeviceRGB",
    ColorTarget::Cmyk => b"DeviceCMYK",
  }
}

fn target_op(target: ColorTarget, stroke: bool) -> &'static str {
  match (target, stroke) {
    (ColorTarget::Gray | ColorTarget::Mono, false) => "g",
    (ColorTarget::Gray | ColorTarget::Mono, true) => "G",
    (ColorTarget::Rgb, false) => "rg",
    (ColorTarget::Rgb, true) => "RG",
    (ColorTarget::Cmyk, false) => "k",
    (ColorTarget::Cmyk, true) => "K",
  }
}

fn nums(op: &Operation) -> Vec<f64> {
  op.operands
    .iter()
    .filter_map(|o| o.as_float_f64().ok())
    .collect()
}

fn color_op(name: &str, values: &[f64]) -> Operation {
  Operation::new(
    name,
    values.iter().map(|&v| number(v.clamp(0.0, 1.0))).collect(),
  )
}

/// Estimate the component count and kind from a color space name. None when unknown.
fn classify(
  doc: &Document,
  resources: Option<&Dictionary>,
  name: &[u8],
) -> Option<(usize, SrcKind)> {
  match name {
    b"DeviceGray" | b"CalGray" => Some((1, SrcKind::Gray)),
    b"DeviceRGB" | b"CalRGB" => Some((3, SrcKind::Rgb)),
    b"DeviceCMYK" => Some((4, SrcKind::Cmyk)),
    // Lab components mean something different, so leave them alone
    b"Lab" => Some((3, SrcKind::Keep)),
    b"Pattern" => None,
    _ => {
      let cs_dict = resources
        .and_then(|r| get(doc, r, b"ColorSpace"))
        .and_then(dict_of)?;
      let cs = cs_dict.get(name).ok()?;
      let (_, resolved) = deref(doc, cs)?;
      if let Ok(arr) = resolved.as_array() {
        let head = arr.first()?.as_name().ok()?;
        return match head {
          // Approximate the kind of ICCBased by component count alone
          b"ICCBased" => {
            let (_, profile) = deref(doc, arr.get(1)?)?;
            let n = get_i64(doc, dict_of(profile)?, b"N")? as usize;
            let kind = match n {
              1 => SrcKind::Gray,
              3 => SrcKind::Rgb,
              4 => SrcKind::Cmyk,
              _ => SrcKind::Keep,
            };
            Some((n, kind))
          }
          b"Indexed" | b"I" | b"Separation" => Some((1, SrcKind::Keep)),
          b"DeviceN" => arr
            .get(1)
            .and_then(|o| o.as_array().ok())
            .map(|a| (a.len(), SrcKind::Keep)),
          b"CalGray" => Some((1, SrcKind::Gray)),
          b"CalRGB" => Some((3, SrcKind::Rgb)),
          b"Lab" => Some((3, SrcKind::Keep)),
          b"Pattern" => None,
          _ => None,
        };
      }
      if let Ok(n) = resolved.as_name() {
        return classify(doc, resources, n);
      }
      None
    }
  }
}

/// Fill / stroke state: source color space component count and kind, and whether to convert.
#[derive(Clone, Copy)]
struct Side {
  comps: usize,
  kind: SrcKind,
  convert: bool,
  pattern: bool,
}

/// For a pattern color space, return the underlying color space's component count and kind.
/// A /Pattern with no underlying color is (0, Keep).
fn classify_pattern(
  doc: &Document,
  resources: Option<&Dictionary>,
  name: &[u8],
) -> Option<(usize, SrcKind)> {
  if name == b"Pattern" {
    return Some((0, SrcKind::Keep));
  }
  let cs_dict = resources
    .and_then(|r| get(doc, r, b"ColorSpace"))
    .and_then(dict_of)?;
  let cs = cs_dict.get(name).ok()?;
  let (_, resolved) = deref(doc, cs)?;
  let arr = resolved.as_array().ok()?;
  if arr.first()?.as_name().ok()? != b"Pattern" {
    return None;
  }
  match arr.get(1) {
    None => Some((0, SrcKind::Keep)),
    Some(under) => {
      // Resolve the underlying color space as a name even when it is an indirect reference
      let (_, resolved) = deref(doc, under)?;
      let uname = resolved.as_name().ok()?;
      classify(doc, resources, uname)
    }
  }
}

/// Rewrite the underlying color space of [/Pattern underlying] in resources to the target.
fn rewrite_pattern_colorspaces(doc: &mut Document, target: ColorTarget, mono_threshold: f64) {
  let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
  for id in ids {
    let Some(dict) = doc.objects.get(&id).and_then(dict_of).cloned() else {
      continue;
    };
    let Some(cs) = get(doc, &dict, b"ColorSpace").and_then(dict_of).cloned() else {
      continue;
    };
    let mut new_cs = cs.clone();
    let mut changed = false;
    for (name, value) in cs.iter() {
      // Also cover indirect [/Pattern underlying] references
      let Some((_, resolved)) = deref(doc, value) else { continue };
      let Ok(arr) = resolved.as_array() else { continue };
      if arr.first().and_then(|o| o.as_name().ok()) != Some(b"Pattern".as_slice()) {
        continue;
      }
      let Some(under_obj) = arr.get(1) else { continue };
      let Some((_, under_resolved)) = deref(doc, under_obj) else { continue };
      let Some(under) = under_resolved.as_name().ok() else { continue };
      let Some((comps, kind)) = classify(doc, Some(&dict), under) else {
        continue;
      };
      if convert_values(&vec![0.5; comps], kind, target, mono_threshold).is_none() {
        continue;
      }
      new_cs.set(
        String::from_utf8_lossy(name).into_owned(),
        Object::Array(vec![
          Object::Name(b"Pattern".to_vec()),
          Object::Name(target_space(target).to_vec()),
        ]),
      );
      changed = true;
    }
    if changed
      && let Some(d) = doc.objects.get_mut(&id).and_then(dict_of_mut)
    {
      d.set("ColorSpace", Object::Dictionary(new_cs));
    }
  }
}

/// Convert color specifications in an operator sequence to the target color space.
fn convert_operations(
  doc: &Document,
  ops: &[Operation],
  resources: Option<&Dictionary>,
  target: ColorTarget,
  mono_threshold: f64,
) -> Vec<Operation> {
  let mut out: Vec<Operation> = Vec::with_capacity(ops.len());
  let mut fill: Option<Side> = None;
  let mut stroke: Option<Side> = None;
  let mut stack: Vec<(Option<Side>, Option<Side>)> = Vec::new();
  for op in ops {
    match op.operator.as_str() {
      "q" => {
        stack.push((fill, stroke));
        out.push(op.clone());
      }
      "Q" => {
        if let Some((f, s)) = stack.pop() {
          fill = f;
          stroke = s;
        }
        out.push(op.clone());
      }
      // Direct color specification operators
      "g" | "G" | "rg" | "RG" | "k" | "K" => {
        let is_stroke = op.operator.chars().next().is_some_and(|c| c.is_uppercase());
        let (comps, kind) = match op.operator.to_lowercase().as_str() {
          "g" => (1, SrcKind::Gray),
          "rg" => (3, SrcKind::Rgb),
          _ => (4, SrcKind::Cmyk),
        };
        let v = nums(op);
        let converted = if v.len() == comps {
          convert_values(&v, kind, target, mono_threshold)
        } else {
          None
        };
        let did_convert = converted.is_some();
        match converted {
          Some(values) => out.push(color_op(target_op(target, is_stroke), &values)),
          None => out.push(op.clone()),
        }
        // Later sc/SC operands come in the components of the color space this operator set
        let side = Side {
          comps,
          kind,
          convert: did_convert,
          pattern: false,
        };
        if is_stroke {
          stroke = Some(side);
        } else {
          fill = Some(side);
        }
      }
      "cs" | "CS" => {
        let is_stroke = op.operator == "CS";
        let name = op.operands.first().and_then(|o| o.as_name().ok());
        let pattern_cs = name.and_then(|n| classify_pattern(doc, resources, n));
        let classified = pattern_cs.or_else(|| name.and_then(|n| classify(doc, resources, n)));
        // Decide whether the color space needs conversion using a representative value
        let convert = classified.is_some_and(|(comps, kind)| {
          convert_values(&vec![0.5; comps], kind, target, mono_threshold).is_some()
        });
        let side = classified.map(|(comps, kind)| Side {
          comps,
          kind,
          convert,
          pattern: pattern_cs.is_some(),
        });
        if is_stroke {
          stroke = side;
        } else {
          fill = side;
        }
        if convert && pattern_cs.is_none() {
          out.push(Operation::new(
            &op.operator,
            vec![Object::Name(target_space(target).to_vec())],
          ));
        } else {
          out.push(op.clone());
        }
      }
      "sc" | "scn" | "SC" | "SCN" => {
        let is_stroke = op.operator.starts_with('S');
        let side = if is_stroke { stroke } else { fill };
        let v = nums(op);
        let pattern_name = op.operands.iter().find_map(|o| o.as_name().ok());
        let converted = match side {
          Some(s) if s.convert && v.len() == s.comps && (pattern_name.is_none() || s.pattern) => {
            convert_values(&v, s.kind, target, mono_threshold)
          }
          _ => None,
        };
        match (converted, pattern_name) {
          (Some(values), Some(pname)) => {
            // In a pattern color space, convert only the underlying color and keep the pattern name
            let mut operands: Vec<Object> =
              values.iter().map(|&x| number(x.clamp(0.0, 1.0))).collect();
            operands.push(Object::Name(pname.to_vec()));
            out.push(Operation::new(&op.operator, operands));
          }
          (Some(values), None) => out.push(color_op(target_op(target, is_stroke), &values)),
          _ => out.push(op.clone()),
        }
      }
      _ => out.push(op.clone()),
    }
  }
  out
}

/// Convert colors in all content streams and annotations to the target color space.
pub(crate) fn convert_colors(
  doc: &mut Document,
  contexts: &[Context],
  target: ColorTarget,
  mono_threshold: f64,
  stats: &mut Stats,
) {
  let mut seen: HashSet<ObjectId> = HashSet::new();
  let mut skipped = 0;
  for ctx in contexts {
    if !seen.insert(ctx.stream_id) {
      continue;
    }
    let Some(ops) = parse_content(doc, ctx.stream_id) else {
      skipped += 1;
      continue;
    };
    if ops.iter().any(|op| op.operator == "BI") {
      skipped += 1;
      continue;
    }
    let converted = convert_operations(doc, &ops, ctx.resources.as_ref(), target, mono_threshold);
    let encoded = Content {
      operations: converted,
    }
    .encode();
    if let Ok(encoded) = encoded
      && let Some(stream) = doc
        .objects
        .get_mut(&ctx.stream_id)
        .and_then(|o| o.as_stream_mut().ok())
    {
      stream.set_plain_content(encoded);
    }
  }
  if skipped > 0 {
    stats
      .warnings
      .push(crate::msg!("gray.unconvertible_streams", skipped));
  }
  // Annotation /C (border color) and /IC (interior color). The component count
  // determines the color space
  for obj in doc.objects.values_mut() {
    if let Some(d) = dict_of_mut(obj) {
      for key in [b"C".as_slice(), b"IC"] {
        if let Some(arr) = d.get(key).ok().and_then(|o| o.as_array().ok()).cloned() {
          let v: Vec<f64> = arr.iter().filter_map(|o| o.as_float_f64().ok()).collect();
          let kind = match v.len() {
            1 => SrcKind::Gray,
            3 => SrcKind::Rgb,
            4 => SrcKind::Cmyk,
            _ => SrcKind::Keep,
          };
          if let Some(values) = convert_values(&v, kind, target, mono_threshold) {
            d.set(
              String::from_utf8_lossy(key).into_owned(),
              Object::Array(values.iter().map(|&x| number(x.clamp(0.0, 1.0))).collect()),
            );
          }
        }
      }
    }
  }
  rewrite_pattern_colorspaces(doc, target, mono_threshold);
  crate::color_extra::convert_shadings(doc, target, mono_threshold);
}

#[cfg(test)]
mod tests {
  use super::*;
  use lopdf::dictionary;

  fn ops(list: &[(&str, &[f64])]) -> Vec<Operation> {
    list
      .iter()
      .map(|(name, values)| color_op(name, values))
      .collect()
  }

  fn names(ops: &[Operation]) -> Vec<&str> {
    ops.iter().map(|o| o.operator.as_str()).collect()
  }

  #[test]
  fn cmyk_to_rgb_and_gray() {
    let doc = Document::new();
    let input = ops(&[("k", &[0.0, 1.0, 1.0, 0.0]), ("RG", &[1.0, 0.0, 0.0])]);
    let out = convert_operations(&doc, &input, None, ColorTarget::Rgb, 0.5);
    assert_eq!(names(&out), ["rg", "RG"]);
    assert_eq!(nums(&out[0]), [1.0, 0.0, 0.0]);
    let out = convert_operations(&doc, &input, None, ColorTarget::Gray, 0.5);
    assert_eq!(names(&out), ["g", "G"]);
  }

  #[test]
  fn rgb_and_gray_to_cmyk() {
    let doc = Document::new();
    let input = ops(&[("rg", &[1.0, 0.0, 0.0]), ("g", &[0.25])]);
    let out = convert_operations(&doc, &input, None, ColorTarget::Cmyk, 0.5);
    assert_eq!(names(&out), ["k", "k"]);
    assert_eq!(nums(&out[0]), [0.0, 1.0, 1.0, 0.0]);
    assert_eq!(nums(&out[1]), [0.0, 0.0, 0.0, 0.75]);
    // Gray stays as-is for an RGB target
    let out = convert_operations(&doc, &input, None, ColorTarget::Rgb, 0.5);
    assert_eq!(names(&out), ["rg", "g"]);
  }

  #[test]
  fn cs_sc_state_is_tracked() {
    let doc = Document::new();
    let mut input = vec![Operation::new(
      "cs",
      vec![Object::Name(b"DeviceCMYK".to_vec())],
    )];
    input.extend(ops(&[("sc", &[0.0, 1.0, 1.0, 0.0])]));
    input.push(Operation::new(
      "CS",
      vec![Object::Name(b"DeviceRGB".to_vec())],
    ));
    input.extend(ops(&[("SC", &[0.0, 0.0, 1.0])]));
    let out = convert_operations(&doc, &input, None, ColorTarget::Rgb, 0.5);
    assert_eq!(names(&out), ["cs", "rg", "CS", "SC"]);
    assert_eq!(
      out[0].operands[0].as_name().unwrap(),
      b"DeviceRGB".as_slice()
    );
    assert_eq!(nums(&out[1]), [1.0, 0.0, 0.0]);
  }

  #[test]
  fn pattern_underlying_color_converts_and_keeps_name() {
    let mut doc = Document::new();
    let resources = dictionary! {
      "ColorSpace" => dictionary! {
        "PCS" => Object::Array(vec![
          Object::Name(b"Pattern".to_vec()),
          Object::Name(b"DeviceRGB".to_vec()),
        ]),
      },
    };
    let input = vec![
      Operation::new("cs", vec![Object::Name(b"PCS".to_vec())]),
      Operation::new(
        "scn",
        vec![
          Object::Real(1.0),
          Object::Real(0.0),
          Object::Real(0.0),
          Object::Name(b"P1".to_vec()),
        ],
      ),
    ];
    let out = convert_operations(&doc, &input, Some(&resources), ColorTarget::Gray, 0.5);
    assert_eq!(names(&out), ["cs", "scn"]);
    assert_eq!(out[0].operands[0].as_name().unwrap(), b"PCS".as_slice());
    assert_eq!(nums(&out[1]), [0.299]);
    assert_eq!(out[1].operands[1].as_name().unwrap(), b"P1".as_slice());
    // The underlying color space on the resource side is rewritten too
    let res_id = doc.add_object(resources);
    let _ = res_id;
    rewrite_pattern_colorspaces(&mut doc, ColorTarget::Gray, 0.5);
    let d = doc.objects.get(&res_id).and_then(dict_of).unwrap();
    let cs = get(&doc, d, b"ColorSpace").and_then(dict_of).unwrap();
    let arr = cs.get(b"PCS").unwrap().as_array().unwrap();
    assert_eq!(arr[1].as_name().unwrap(), b"DeviceGray".as_slice());
  }

  #[test]
  fn mono_threshold_binarizes_rgb_gray_cmyk() {
    let doc = Document::new();
    let input = ops(&[
      ("rg", &[0.8, 0.8, 0.8]),
      ("G", &[0.4]),
      ("k", &[0.0, 0.0, 0.0, 0.2]),
    ]);
    let out = convert_operations(&doc, &input, None, ColorTarget::Mono, 0.5);
    assert_eq!(names(&out), ["g", "G", "g"]);
    assert_eq!(nums(&out[0]), [1.0]);
    assert_eq!(nums(&out[1]), [0.0]);
    assert_eq!(nums(&out[2]), [1.0]);
  }
}
