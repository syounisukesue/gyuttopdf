use crate::*;

// タグ付きPDFの構造ツリー除去。
//
// Ghostscript の pdfwrite は構造ツリーを持ち越さないため、
// タグ付きPDFではここが大きな差になる。落とすとアクセシビリティ情報
// (読み上げ順、代替テキスト) が消えるので、明示指定の場合だけ行う。

/// 構造ツリーと marked content を落とす。落とした要素数を返す。
pub(crate) fn strip_structure(doc: &mut Document, contexts: &[Context]) -> usize {
  let mut removed = 0;
  if let Ok(catalog) = doc.catalog_mut() {
    for key in [b"StructTreeRoot".as_slice(), b"MarkInfo"] {
      if catalog.remove(key).is_some() {
        removed += 1;
      }
    }
  }
  // ページと注釈の構造への参照を落とす
  for obj in doc.objects.values_mut() {
    if let Some(d) = dict_of_mut(obj) {
      for key in [b"StructParents".as_slice(), b"StructParent"] {
        if d.remove(key).is_some() {
          removed += 1;
        }
      }
    }
  }
  // コンテンツストリームから marked content 演算子を落とす。
  // /OC (レイヤー) の BDC は表示に効くので残す。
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
    let mut depth: Vec<bool> = Vec::new(); // true = 残した BDC/BMC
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
