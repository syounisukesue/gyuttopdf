use crate::*;

// Expansion body for single-reference Form XObjects (resource renaming,
// transparency compositing, MCID checks).

fn resource_operands(op: &Operation) -> Vec<(&'static [u8], usize)> {
  match op.operator.as_str() {
    "Tf" => vec![(b"Font", 0)],
    "Do" => vec![(b"XObject", 0)],
    "gs" => vec![(b"ExtGState", 0)],
    "cs" | "CS" => vec![(b"ColorSpace", 0)],
    "sh" => vec![(b"Shading", 0)],
    "scn" | "SCN" => (0..op.operands.len())
      .map(|i| (b"Pattern" as &[u8], i))
      .collect(),
    "BDC" | "DP" => vec![(b"Properties", 1)],
    _ => Vec::new(),
  }
}

fn number(x: f64) -> Object {
  if x == x.trunc() && x.abs() < 1e9 {
    Object::Integer(x as i64)
  } else {
    Object::Real(x)
  }
}

/// Marked content containing an MCID is tied to the ParentTree through the Form's StructParents, so
/// expanding it into the page would break the correspondence. Check both inline
/// dictionaries and Properties references.
fn form_ops_have_mcid(
  doc: &Document,
  ops: &[Operation],
  form_resources: Option<&Dictionary>,
) -> bool {
  let props_map = resource_map(doc, form_resources, b"Properties");
  ops.iter().any(|op| {
    if !matches!(op.operator.as_str(), "BDC" | "DP") {
      return false;
    }
    op.operands.get(1).is_some_and(|operand| match operand {
      Object::Dictionary(d) => d.has(b"MCID"),
      Object::Name(name) => props_map
        .get(name)
        .and_then(|v| deref(doc, v))
        .and_then(|(_, o)| dict_of(o))
        .is_some_and(|d| d.has(b"MCID")),
      _ => false,
    })
  })
}

/// Build the expansion content for one Form. Resource additions go into additions.
pub(crate) fn build_expansion(
  doc: &Document,
  form_id: ObjectId,
  alpha: (f64, f64),
  caller_is_group: bool,
  aggressive: bool,
  counter: &mut usize,
  additions: &mut Vec<(&'static [u8], Vec<u8>, Object)>,
) -> Result<Vec<Operation>, bool> {
  let stream = doc
    .objects
    .get(&form_id)
    .and_then(|o| o.as_stream().ok())
    .ok_or(false)?;
  let dict = &stream.dict;
  if dict.get(b"OC").is_ok()
    || dict.get(b"Ref").is_ok()
    || dict.get(b"StructParents").is_ok()
    || dict.get(b"StructParent").is_ok()
  {
    return Err(false);
  }
  if let Some(group) = get(doc, dict, b"Group").and_then(dict_of) {
    let flag = |key: &[u8]| get(doc, group, key).and_then(|o| o.as_bool().ok()) == Some(true);
    if !aggressive && (flag(b"I") || flag(b"K")) {
      return Err(true);
    }
    // Folding a group directly into the page changes how overlapping translucent
    // elements composite.
    // With aggressive, accept the rendering difference and fold anyway (closer to gs redistilling)
    if !aggressive && !caller_is_group {
      return Err(false);
    }
  }
  let form_resources = get(doc, dict, b"Resources").and_then(dict_of).cloned();
  if let Some(res) = &form_resources
    && [b"DefaultGray".as_slice(), b"DefaultRGB", b"DefaultCMYK"]
      .iter()
      .any(|k| res.get(k).is_ok())
  {
    return Err(false);
  }
  let ops = parse_content(doc, form_id).ok_or(false)?;
  if ops.iter().any(|op| op.operator == "BI")
    || form_ops_have_mcid(doc, &ops, form_resources.as_ref())
  {
    return Err(false);
  }
  // Move only the resource names actually used to the caller under unique names
  let mut rename: HashMap<(&'static [u8], Vec<u8>), Vec<u8>> = HashMap::new();
  if let Some(res) = &form_resources {
    for op in &ops {
      for (cat, idx) in resource_operands(op) {
        let Some(name) = op.operands.get(idx).and_then(|o| o.as_name().ok()) else {
          continue;
        };
        let Some(entry) = get(doc, res, cat)
          .and_then(dict_of)
          .and_then(|d| d.get(name).ok())
        else {
          // Names that are not resources, such as Device spaces in cs or numbers
          // in scn, stay as-is.
          // For other operators, if the resource cannot be found, skip expansion to be safe.
          if matches!(
            op.operator.as_str(),
            "cs" | "CS" | "scn" | "SCN" | "BDC" | "DP"
          ) {
            continue;
          }
          return Err(false);
        };
        if rename.contains_key(&(cat, name.to_vec())) {
          continue;
        }
        *counter += 1;
        let new_name = format!("g{}", *counter).into_bytes();
        let entry = if cat == b"ExtGState" {
          adjust_gs(doc, entry, alpha).ok_or(false)?
        } else {
          entry.clone()
        };
        additions.push((cat, new_name.clone(), entry));
        rename.insert((cat, name.to_vec()), new_name);
      }
    }
  }
  let mut out = vec![Operation::new("q", Vec::new())];
  if let Some(m) = get_numbers(doc, dict, b"Matrix", 6)
    && m != [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]
  {
    out.push(Operation::new("cm", m.iter().map(|&x| number(x)).collect()));
  }
  if let Some(b) = get_numbers(doc, dict, b"BBox", 4) {
    out.push(Operation::new(
      "re",
      vec![
        number(b[0]),
        number(b[1]),
        number(b[2] - b[0]),
        number(b[3] - b[1]),
      ],
    ));
    out.push(Operation::new("W", Vec::new()));
    out.push(Operation::new("n", Vec::new()));
  }
  for mut op in ops {
    for (cat, idx) in resource_operands(&op) {
      if let Some(Object::Name(name)) = op.operands.get(idx)
        && let Some(new) = rename.get(&(cat, name.clone()))
      {
        op.operands[idx] = Object::Name(new.clone());
      }
    }
    // Also rename names inside BDC / DP inline dictionaries
    if matches!(op.operator.as_str(), "BDC" | "DP")
      && let Some(Object::Dictionary(d)) = op.operands.get_mut(1)
    {
      for (_, v) in d.iter_mut() {
        if let Object::Name(name) = v
          && let Some(new) = rename.get(&(b"Properties" as &[u8], name.clone()))
        {
          *name = new.clone();
        }
      }
    }
    out.push(op);
  }
  out.push(Operation::new("Q", Vec::new()));
  Ok(out)
}

/// Inspect the ExtGState and fold the transparency group's compositing alpha into the inner ca/CA.
fn adjust_gs(doc: &Document, entry: &Object, alpha: (f64, f64)) -> Option<Object> {
  let gs = deref(doc, entry).and_then(|(_, o)| dict_of(o))?;
  let bm_ok = get_name(doc, gs, b"BM").is_none_or(|n| n == b"Normal");
  let sm_ok = get_name(doc, gs, b"SMask").is_none_or(|n| n == b"None");
  let ais = get(doc, gs, b"AIS")
    .and_then(|o| o.as_bool().ok())
    .unwrap_or(false);
  if !bm_ok || !sm_ok || ais {
    return None;
  }
  if alpha == (1.0, 1.0) {
    return Some(entry.clone());
  }
  let mut gs = gs.clone();
  for (key, a) in [(b"ca".as_slice(), alpha.0), (b"CA".as_slice(), alpha.1)] {
    if let Some(v) = get(doc, &gs, key).and_then(|o| o.as_float_f64().ok()) {
      gs.set(String::from_utf8_lossy(key).into_owned(), number(v * a));
    }
  }
  Some(Object::Dictionary(gs))
}
