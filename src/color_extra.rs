use crate::*;

// Lab color space conversion to sRGB, solid/interpolated color conversion in shading dictionaries,
// and removal of unused Type3 font CharProcs.

/// Convert CIE Lab (L in [0,100], a/b in Range) to 8-bit sRGB.
pub(crate) fn lab_to_srgb_u8(l: f64, a: f64, b: f64, wp: [f64; 3]) -> [u8; 3] {
  let fy = (l + 16.0) / 116.0;
  let fx = fy + a / 500.0;
  let fz = fy - b / 200.0;
  let inv = |t: f64| {
    if t > 6.0 / 29.0 {
      t * t * t
    } else {
      3.0 * (6.0 / 29.0) * (6.0 / 29.0) * (t - 4.0 / 29.0)
    }
  };
  let x = wp[0] * inv(fx);
  let y = wp[1] * inv(fy);
  let z = wp[2] * inv(fz);
  let rl = 3.2406 * x - 1.5372 * y - 0.4986 * z;
  let gl = -0.9689 * x + 1.8758 * y + 0.0415 * z;
  let bl = 0.0557 * x - 0.2040 * y + 1.0570 * z;
  let gamma = |c: f64| -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
      12.92 * c
    } else {
      1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
  };
  [gamma(rl), gamma(gl), gamma(bl)]
}

fn convert_color_vec(v: &[f64], target: ColorTarget, mono_threshold: f64) -> Option<Vec<f64>> {
  let clamp = |x: f64| x.clamp(0.0, 1.0);
  let lum = |r: f64, g: f64, b: f64| 0.299 * r + 0.587 * g + 0.114 * b;
  let cmyk_rgb = |c: f64, m: f64, y: f64, k: f64| {
    [
      1.0 - (c + k).min(1.0),
      1.0 - (m + k).min(1.0),
      1.0 - (y + k).min(1.0),
    ]
  };
  let bin = |l: f64| if l >= mono_threshold { 1.0 } else { 0.0 };
  match (v.len(), target) {
    (3, ColorTarget::Gray) => Some(vec![clamp(lum(v[0], v[1], v[2]))]),
    (4, ColorTarget::Gray) => {
      let [r, g, b] = cmyk_rgb(v[0], v[1], v[2], v[3]);
      Some(vec![clamp(lum(r, g, b))])
    }
    (1, ColorTarget::Mono) => Some(vec![bin(clamp(v[0]))]),
    (3, ColorTarget::Mono) => Some(vec![bin(clamp(lum(v[0], v[1], v[2])))]),
    (4, ColorTarget::Mono) => {
      let [r, g, b] = cmyk_rgb(v[0], v[1], v[2], v[3]);
      Some(vec![bin(clamp(lum(r, g, b)))])
    }
    (4, ColorTarget::Rgb) => Some(
      cmyk_rgb(v[0], v[1], v[2], v[3])
        .into_iter()
        .map(clamp)
        .collect(),
    ),
    (3, ColorTarget::Cmyk) => {
      let k = 1.0 - v[0].max(v[1]).max(v[2]);
      if k >= 1.0 {
        Some(vec![0.0, 0.0, 0.0, 1.0])
      } else {
        Some(vec![
          clamp((1.0 - v[0] - k) / (1.0 - k)),
          clamp((1.0 - v[1] - k) / (1.0 - k)),
          clamp((1.0 - v[2] - k) / (1.0 - k)),
          clamp(k),
        ])
      }
    }
    (1, ColorTarget::Cmyk) => Some(vec![0.0, 0.0, 0.0, clamp(1.0 - v[0])]),
    _ => None,
  }
}

fn target_cs_name(target: ColorTarget) -> Vec<u8> {
  match target {
    ColorTarget::Gray | ColorTarget::Mono => b"DeviceGray".to_vec(),
    ColorTarget::Rgb => b"DeviceRGB".to_vec(),
    ColorTarget::Cmyk => b"DeviceCMYK".to_vec(),
  }
}

fn convert_func2(
  dict: &mut Dictionary,
  expected_comps: usize,
  target: ColorTarget,
  mono_threshold: f64,
) -> bool {
  let c0: Vec<f64> = dict
    .get(b"C0")
    .ok()
    .and_then(|o| o.as_array().ok())
    .map(|a| a.iter().filter_map(|o| o.as_float_f64().ok()).collect())
    .unwrap_or_else(|| vec![0.0; expected_comps]);
  let c1: Vec<f64> = dict
    .get(b"C1")
    .ok()
    .and_then(|o| o.as_array().ok())
    .map(|a| a.iter().filter_map(|o| o.as_float_f64().ok()).collect())
    .unwrap_or_else(|| vec![1.0; expected_comps]);
  if c0.len() != expected_comps || c1.len() != expected_comps {
    return false;
  }
  let (Some(nc0), Some(nc1)) = (
    convert_color_vec(&c0, target, mono_threshold),
    convert_color_vec(&c1, target, mono_threshold),
  ) else {
    return false;
  };
  dict.set("C0", Object::Array(nc0.into_iter().map(number).collect()));
  dict.set("C1", Object::Array(nc1.into_iter().map(number).collect()));
  true
}

/// Convert colors in shading dictionaries (FunctionType 2 linear/exponential interpolation).
pub(crate) fn convert_shadings(doc: &mut Document, target: ColorTarget, mono_threshold: f64) {
  let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
  for id in ids {
    let Some(dict) = doc.objects.get(&id).and_then(dict_of).cloned() else {
      continue;
    };
    if !dict.has(b"ShadingType") {
      continue;
    }
    let comps = match get_name(doc, &dict, b"ColorSpace") {
      Some(b"DeviceGray") => 1usize,
      Some(b"DeviceRGB") => 3usize,
      Some(b"DeviceCMYK") => 4usize,
      _ => continue,
    };
    let func_raw = dict.get(b"Function").ok().cloned();
    let converted = match func_raw {
      Some(Object::Dictionary(mut fd)) if get_i64(doc, &fd, b"FunctionType") == Some(2) => {
        if convert_func2(&mut fd, comps, target, mono_threshold) {
          if let Some(sd) = doc.objects.get_mut(&id).and_then(dict_of_mut) {
            sd.set("Function", Object::Dictionary(fd));
          }
          true
        } else {
          false
        }
      }
      Some(Object::Reference(fid))
        if doc
          .objects
          .get(&fid)
          .and_then(dict_of)
          .is_some_and(|fd| get_i64(doc, fd, b"FunctionType") == Some(2)) =>
      {
        let mut fd = doc.objects.get(&fid).and_then(dict_of).unwrap().clone();
        if convert_func2(&mut fd, comps, target, mono_threshold) {
          let new_fid = doc.add_object(Object::Dictionary(fd));
          if let Some(sd) = doc.objects.get_mut(&id).and_then(dict_of_mut) {
            sd.set("Function", Object::Reference(new_fid));
          }
          true
        } else {
          false
        }
      }
      _ => false,
    };
    if converted && let Some(sd) = doc.objects.get_mut(&id).and_then(dict_of_mut) {
      sd.set("ColorSpace", Object::Name(target_cs_name(target)));
      if let Some(bg) = sd.get(b"Background").ok().and_then(|o| o.as_array().ok()) {
        let vals: Vec<f64> = bg.iter().filter_map(|o| o.as_float_f64().ok()).collect();
        if let Some(nbg) = convert_color_vec(&vals, target, mono_threshold) {
          sd.set(
            "Background",
            Object::Array(nbg.into_iter().map(number).collect()),
          );
        }
      }
    }
  }
}

/// Remove unused CharProcs entries from Type3 fonts.
pub(crate) fn prune_unused_type3_charprocs(
  doc: &mut Document,
  contexts: &[Context],
  subset_form_fonts: bool,
  stats: &mut Stats,
) -> usize {
  let Ok(form_fonts) = collect_form_fonts(doc) else {
    return 0;
  };
  let mut used: HashMap<ObjectId, BTreeSet<u8>> = HashMap::new();
  let mut last_page = None;
  let mut last_font = None;
  for ctx in contexts {
    if ctx.page != last_page {
      last_font = None;
      last_page = ctx.page;
    }
    let Some(ops) = parse_content(doc, ctx.stream_id) else {
      return 0;
    };
    let fonts = resource_map(doc, ctx.resources.as_ref(), b"Font");
    let mut current = last_font;
    for op in &ops {
      match op.operator.as_str() {
        "Tf" => {
          current = op
            .operands
            .first()
            .and_then(|o| o.as_name().ok())
            .and_then(|n| fonts.get(n))
            .and_then(|v| v.as_reference().ok());
        }
        "Tj" | "'" | "\"" => {
          if let (Some(fid), Some(b)) = (current, op.operands.iter().find_map(|o| o.as_str().ok()))
          {
            used.entry(fid).or_default().extend(b.iter().copied());
          }
        }
        "TJ" => {
          if let (Some(fid), Some(arr)) =
            (current, op.operands.first().and_then(|o| o.as_array().ok()))
          {
            for item in arr {
              if let Ok(b) = item.as_str() {
                used.entry(fid).or_default().extend(b.iter().copied());
              }
            }
          }
        }
        _ => {}
      }
    }
    last_font = current;
  }

  let mut removed = 0usize;
  let font_ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
  for fid in font_ids {
    if !subset_form_fonts && form_fonts.contains_key(&fid) {
      continue;
    }
    let Some(font) = doc.objects.get(&fid).and_then(dict_of).cloned() else {
      continue;
    };
    if get_name(doc, &font, b"Subtype") != Some(b"Type3".as_slice()) {
      continue;
    }
    let Some(codes) = used.get(&fid) else {
      continue;
    };
    let Some(enc_dict) = get(doc, &font, b"Encoding").and_then(dict_of) else {
      continue;
    };
    let Some(diffs) = get(doc, enc_dict, b"Differences").and_then(|o| o.as_array().ok()) else {
      continue;
    };
    let mut code_to_name: HashMap<u8, Vec<u8>> = HashMap::new();
    let mut cur: Option<i64> = None;
    for item in diffs {
      if let Ok(n) = item.as_i64() {
        cur = Some(n);
      } else if let Ok(name) = item.as_name()
        && let Some(c) = cur
        && (0..=255).contains(&c)
      {
        code_to_name.insert(c as u8, name.to_vec());
        cur = Some(c + 1);
      }
    }
    let keep_names: HashSet<Vec<u8>> = codes
      .iter()
      .filter_map(|c| code_to_name.get(c).cloned())
      .chain(std::iter::once(b".notdef".to_vec()))
      .collect();
    if let Ok(Object::Dictionary(mut cp)) = font.get(b"CharProcs").cloned() {
      let drop_keys: Vec<Vec<u8>> = cp
        .iter()
        .map(|(k, _)| k.clone())
        .filter(|k| !keep_names.contains(k))
        .collect();
      for k in drop_keys {
        if cp.remove(&k).is_some() {
          removed += 1;
        }
      }
      if removed > 0
        && let Some(fd) = doc.objects.get_mut(&fid).and_then(dict_of_mut)
      {
        fd.set("CharProcs", Object::Dictionary(cp));
      }
    }
  }
  if removed > 0 {
    stats
      .notes
      .push(crate::msg!("color_extra.type3_charprocs_removed", removed));
  }
  removed
}

#[cfg(test)]
mod tests {
  use super::*;
  use lopdf::dictionary;

  #[test]
  fn lab_white_and_black_convert_cleanly() {
    let w = lab_to_srgb_u8(100.0, 0.0, 0.0, [0.9505, 1.0, 1.0890]);
    assert!(w[0] >= 254 && w[1] >= 254 && w[2] >= 254);
    let b = lab_to_srgb_u8(0.0, 0.0, 0.0, [0.9505, 1.0, 1.0890]);
    assert_eq!(b, [0, 0, 0]);
  }

  #[test]
  fn shading_func2_converts_to_gray() {
    let mut doc = Document::new();
    let sid = doc.add_object(dictionary! {
      "ShadingType" => 2,
      "ColorSpace" => "DeviceRGB",
      "Function" => dictionary! {
        "FunctionType" => 2,
        "C0" => vec![Object::Real(1.0), Object::Real(0.0), Object::Real(0.0)],
        "C1" => vec![Object::Real(0.0), Object::Real(1.0), Object::Real(0.0)],
        "N" => 1,
      },
    });
    convert_shadings(&mut doc, ColorTarget::Gray, 0.5);
    let s = doc.objects.get(&sid).and_then(dict_of).unwrap();
    assert_eq!(
      get_name(&doc, s, b"ColorSpace"),
      Some(b"DeviceGray".as_slice())
    );
  }
}
