use crate::*;

// Structure tree removal for tagged PDFs.
//
// Ghostscript's pdfwrite does not carry the structure tree over, so this is
// a large difference for tagged PDFs. Dropping it removes accessibility
// information (reading order, alternate text), so it runs only when
// explicitly requested.

/// Drop the structure tree and marked content. Returns the number of elements removed.
pub(crate) fn strip_structure(doc: &mut Document, contexts: &[Context]) -> usize {
  let mut removed = 0;
  if let Ok(catalog) = doc.catalog_mut() {
    for key in [b"StructTreeRoot".as_slice(), b"MarkInfo"] {
      if catalog.remove(key).is_some() {
        removed += 1;
      }
    }
  }
  // Drop structure references from pages and annotations.
  for obj in doc.objects.values_mut() {
    if let Some(d) = dict_of_mut(obj) {
      for key in [b"StructParents".as_slice(), b"StructParent"] {
        if d.remove(key).is_some() {
          removed += 1;
        }
      }
    }
  }
  // Drop marked-content operators from content streams. An /OC (layer)
  // BDC affects rendering, so it stays.
  let mut seen: HashSet<ObjectId> = HashSet::new();
  for ctx in contexts {
    if !seen.insert(ctx.stream_id) {
      continue;
    }
    let Some(ops) = parse_content(doc, ctx.stream_id) else {
      continue;
    };
    if !ops
      .iter()
      .any(|op| matches!(op.operator.as_str(), "BDC" | "BMC" | "EMC" | "DP" | "MP"))
    {
      continue;
    }
    let mut out: Vec<Operation> = Vec::with_capacity(ops.len());
    let mut depth: Vec<bool> = Vec::new(); // true = kept BDC/BMC
    for op in ops {
      match op.operator.as_str() {
        "BDC" => {
          let tag = op.operands.first().and_then(|o| o.as_name().ok());
          if tag == Some(b"OC".as_slice()) {
            depth.push(true);
            out.push(op);
          } else {
            depth.push(false);
            removed += 1;
          }
        }
        "BMC" => {
          depth.push(false);
          removed += 1;
        }
        "EMC" => {
          if depth.pop().unwrap_or(false) {
            out.push(op);
          } else {
            removed += 1;
          }
        }
        "DP" => {
          let tag = op.operands.first().and_then(|o| o.as_name().ok());
          if tag == Some(b"OC".as_slice()) {
            out.push(op);
          } else {
            removed += 1;
          }
        }
        "MP" => {
          removed += 1;
        }
        _ => out.push(op),
      }
    }
    let content = Content { operations: out };
    if let Ok(encoded) = content.encode()
      && let Some(stream) = doc
        .objects
        .get_mut(&ctx.stream_id)
        .and_then(|o| o.as_stream_mut().ok())
    {
      stream.set_plain_content(encoded);
    }
  }
  removed
}
