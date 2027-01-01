use crate::*;

// Read-back equivalence verification after rewriting drawing commands, and
// shortest-form numeric literals.

/// Whether two operator sequences are the same apart from color-setting
/// operators and rectangle shortening.
pub(crate) fn operations_equivalent(a: &[Operation], b: &[Operation]) -> bool {
  let ca = canonical_operations(a);
  let cb = canonical_operations(b);
  ca.len() == cb.len()
    && ca.iter().zip(cb.iter()).all(|(x, y)| {
      x.operator == y.operator
        && x.operands.len() == y.operands.len()
        && x
          .operands
          .iter()
          .zip(y.operands.iter())
          .all(|(p, q)| objects_equivalent(p, q))
    })
}

pub(crate) fn canonical_operations(ops: &[Operation]) -> Vec<Operation> {
  const COLOR_OPS: &[&str] = &[
    "cs", "CS", "sc", "SC", "scn", "SCN", "g", "G", "rg", "RG", "k", "K",
  ];
  let mut out: Vec<Operation> = Vec::new();
  let mut font_stack: Vec<Option<(Vec<u8>, i64)>> = Vec::new();
  let mut cur_font: Option<(Vec<u8>, i64)> = None;
  let mut last_gs: Option<Vec<u8>> = None;
  let mut i = 0;
  while i < ops.len() {
    if let Some(rect) = match_rectangle(&ops[i..]) {
      last_gs = None;
      out.push(rect);
      i += 5;
      continue;
    }
    let op = &ops[i];
    i += 1;
    if COLOR_OPS.contains(&op.operator.as_str()) {
      continue;
    }
    if op.operator != "gs" {
      last_gs = None;
    }
    match op.operator.as_str() {
      "q" => {
        font_stack.push(cur_font.clone());
        out.push(op.clone());
      }
      "Q" => {
        cur_font = font_stack.pop().unwrap_or(None);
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
          if cur_font.as_ref() == Some(&key) {
            continue;
          }
          cur_font = Some(key);
        } else {
          cur_font = None;
        }
        out.push(round_operation(op.clone()));
      }
      "gs" => {
        if let Some(name) = op.operands.first().and_then(|o| o.as_name().ok()) {
          if last_gs.as_deref() == Some(name) {
            continue;
          }
          last_gs = Some(name.to_vec());
        }
        cur_font = None;
        out.push(op.clone());
      }
      "Do" => {
        cur_font = None;
        out.push(op.clone());
      }
      _ => out.push(round_operation(op.clone())),
    }
  }
  out
}

pub(crate) fn objects_equivalent(a: &Object, b: &Object) -> bool {
  match (a, b) {
    (Object::Integer(x), Object::Integer(y)) => x == y,
    (Object::Real(x), Object::Real(y)) => (x - y).abs() < 1e-4,
    (Object::Integer(x), Object::Real(y)) | (Object::Real(y), Object::Integer(x)) => {
      (*x as f64 - y).abs() < 1e-4
    }
    (Object::Name(x), Object::Name(y)) => x == y,
    (Object::String(x, _), Object::String(y, _)) => x == y,
    (Object::Boolean(x), Object::Boolean(y)) => x == y,
    (Object::Null, Object::Null) => true,
    (Object::Reference(x), Object::Reference(y)) => x == y,
    (Object::Array(x), Object::Array(y)) => {
      x.len() == y.len()
        && x
          .iter()
          .zip(y.iter())
          .all(|(p, q)| objects_equivalent(p, q))
    }
    (Object::Dictionary(x), Object::Dictionary(y)) => {
      x.len() == y.len()
        && x
          .iter()
          .all(|(k, v)| y.get(k).map(|w| objects_equivalent(v, w)).unwrap_or(false))
    }
    _ => false,
  }
}

/// Strip the leading 0 of numeric tokens outside strings, hex strings, names, and
/// comments (`0.5` -> `.5`, `-0.5` -> `-.5`).
pub(crate) fn shorten_numeric_literals(data: &[u8]) -> Vec<u8> {
  let is_delim = |b: u8| b.is_ascii_whitespace() || b"()<>[]{}/%".contains(&b);
  let mut out = Vec::with_capacity(data.len());
  let (mut i, mut paren, mut in_hex, mut in_name) = (0usize, 0usize, false, false);
  while i < data.len() {
    let b = data[i];
    if paren > 0 {
      if b == b'\\' && i + 1 < data.len() {
        out.extend_from_slice(&data[i..i + 2]);
        i += 2;
        continue;
      }
      if b == b'(' {
        paren += 1;
      } else if b == b')' {
        paren -= 1;
      }
      out.push(b);
      i += 1;
      continue;
    }
    if in_hex {
      in_hex = b != b'>';
      out.push(b);
      i += 1;
      continue;
    }
    if in_name {
      if is_delim(b) {
        in_name = false;
      } else {
        out.push(b);
        i += 1;
        continue;
      }
    }
    match b {
      b'(' => {
        paren = 1;
        out.push(b);
        i += 1;
      }
      b'<' if data.get(i + 1) != Some(&b'<') => {
        in_hex = true;
        out.push(b);
        i += 1;
      }
      b'/' => {
        in_name = true;
        out.push(b);
        i += 1;
      }
      b'%' => {
        while i < data.len() && !matches!(data[i], b'\r' | b'\n') {
          out.push(data[i]);
          i += 1;
        }
      }
      b'0'
        if data.get(i + 1) == Some(&b'.')
          && data.get(i + 2).is_some_and(u8::is_ascii_digit)
          && (i == 0 || is_delim(data[i - 1]) || data[i - 1] == b'-') =>
      {
        i += 1;
      }
      _ => {
        out.push(b);
        i += 1;
      }
    }
  }
  out
}
