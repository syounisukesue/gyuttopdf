use crate::*;

// 未使用リソースの除去と、表示を変えない安全なデフォルト値の除去。
// 共有リソース・AcroForm DR・解析不能コンテンツは安全側に倒して触らない。

fn collect_used_names(ops: &[Operation], used: &mut HashMap<&'static [u8], HashSet<Vec<u8>>>) {
  for op in ops {
    match op.operator.as_str() {
      "Tf" => {
        if let Some(n) = op.operands.first().and_then(|o| o.as_name().ok()) {
          used.entry(b"Font").or_default().insert(n.to_vec());
        }
      }
      "Do" => {
        if let Some(n) = op.operands.first().and_then(|o| o.as_name().ok()) {
          used.entry(b"XObject").or_default().insert(n.to_vec());
        }
      }
      "gs" => {
        if let Some(n) = op.operands.first().and_then(|o| o.as_name().ok()) {
          used.entry(b"ExtGState").or_default().insert(n.to_vec());
        }
      }
      "cs" | "CS" => {
        if let Some(n) = op.operands.first().and_then(|o| o.as_name().ok()) {
          used.entry(b"ColorSpace").or_default().insert(n.to_vec());
        }
      }
      "sh" => {
        if let Some(n) = op.operands.first().and_then(|o| o.as_name().ok()) {
          used.entry(b"Shading").or_default().insert(n.to_vec());
        }
      }
      "scn" | "SCN" => {
        for o in &op.operands {
          if let Ok(n) = o.as_name() {
            used.entry(b"Pattern").or_default().insert(n.to_vec());
          }
        }
      }
      "BDC" | "DP" => {
        if let Some(o) = op.operands.get(1) {
          match o {
            Object::Name(n) => {
              used.entry(b"Properties").or_default().insert(n.clone());
            }
            Object::Dictionary(d) => {
              for (_, v) in d.iter() {
                if let Ok(n) = v.as_name() {
                  used.entry(b"Properties").or_default().insert(n.to_vec());
                }
              }
            }
            _ => {}
          }
        }
      }
      _ => {}
    }
  }
}

fn count_ref_occurrences(doc: &Document) -> HashMap<ObjectId, usize> {
  fn walk(obj: &Object, counts: &mut HashMap<ObjectId, usize>, depth: usize) {
    if depth > 16 {
      return;
    }
    match obj {
      Object::Reference(id) => *counts.entry(*id).or_default() += 1,
      Object::Array(a) => a.iter().for_each(|v| walk(v, counts, depth + 1)),
      Object::Dictionary(d) => d.iter().for_each(|(_, v)| walk(v, counts, depth + 1)),
      Object::Stream(s) => s.dict.iter().for_each(|(_, v)| walk(v, counts, depth + 1)),
      _ => {}
    }
  }
  let mut counts = HashMap::new();
  for obj in doc.objects.values() {
    walk(obj, &mut counts, 0);
  }
  counts
}

fn prune_resource_dict(
  res: &mut Dictionary,
  used: &HashMap<&'static [u8], HashSet<Vec<u8>>>,
  keep_procset: bool,
) -> usize {
  let mut removed = 0;
  if !keep_procset && res.remove(b"ProcSet").is_some() {
    removed += 1;
  }
  const CATS: &[&[u8]] = &[
    b"Font",
    b"XObject",
    b"ExtGState",
    b"ColorSpace",
    b"Shading",
    b"Pattern",
    b"Properties",
  ];
  for &cat in CATS {
    let Ok(Object::Dictionary(d)) = res.get_mut(cat) else {
      continue; // 間接参照のカテゴリ辞書は共有リスクがあるため触らない
    };
    let used_set = used.get(cat);
    let drop_keys: Vec<Vec<u8>> = d
      .iter()
      .map(|(k, _)| k.clone())
      .filter(|k| {
        // Default* ColorSpace は演算子名に出なくても暗黙参照されるため残す
        if cat == b"ColorSpace"
          && matches!(
            k.as_slice(),
            b"DefaultGray" | b"DefaultRGB" | b"DefaultCMYK"
          )
        {
          return false;
        }
        !used_set.is_some_and(|s| s.contains(k))
      })
      .collect();
    for k in drop_keys {
      if d.remove(&k).is_some() {
        removed += 1;
      }
    }
    if d.is_empty() {
      res.remove(cat);
    }
  }
  removed
}

fn has_inline_resources_conflict(
  doc: &Document,
  owner_id: ObjectId,
  ref_counts: &HashMap<ObjectId, usize>,
) -> Option<Option<ObjectId>> {
  let dict = doc.objects.get(&owner_id).and_then(dict_of)?;
  match dict.get(b"Resources").ok()? {
    Object::Dictionary(_) => Some(None),
    Object::Reference(rid) if ref_counts.get(rid) == Some(&1) => Some(Some(*rid)),
    _ => None,
  }
}

/// 単独所有のページ/Form 直属 Resources から未使用エントリを除去し、
/// 安全なデフォルト値も剪定する。
pub(crate) fn prune_unused_resources_and_defaults(
  doc: &mut Document,
  preserve_subset_explicit: bool,
) -> usize {
  let ref_counts = count_ref_occurrences(doc);
  let mut removed = 0usize;

  // 1. ページ直属 Resources の剪定 (注釈や子Formが無い単一コンテキストに限定しないよう、
  // ページ直下に Resources があり、全 Contents が厳密解析できた場合のみ行う。
  // 注釈 AP や子 Form は自身の Resources を使うため、継承が必要な子 Form がある場合は見送る)
  let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
  for page_id in &pages {
    let Some(res_target) = has_inline_resources_conflict(doc, *page_id, &ref_counts) else {
      continue;
    };
    let sids = doc.get_page_contents(*page_id);
    let mut used: HashMap<&'static [u8], HashSet<Vec<u8>>> = HashMap::new();
    let mut ok = true;
    for sid in sids {
      let Some(ops) = parse_content(doc, sid) else {
        ok = false;
        break;
      };
      if ops.iter().any(|op| op.operator == "BI") {
        ok = false;
        break;
      }
      collect_used_names(&ops, &mut used);
    }
    if !ok {
      continue;
    }
    // ページから呼ばれる Form のうち Resources を持たないものがあれば親資源を継承するため見送る
    let page_res = page_resources(doc, *page_id);
    let xobjs = resource_map(doc, page_res.as_ref(), b"XObject");
    let has_inheriting_form = used.get(b"XObject".as_slice()).is_some_and(|names| {
      names.iter().any(|n| {
        xobjs
          .get(n)
          .and_then(|v| v.as_reference().ok())
          .and_then(|id| doc.objects.get(&id))
          .and_then(|o| o.as_stream().ok())
          .is_some_and(|s| {
            get_name(doc, &s.dict, b"Subtype") == Some(b"Form".as_slice())
              && !s.dict.has(b"Resources")
          })
      })
    });
    if has_inheriting_form {
      continue;
    }
    match res_target {
      None => {
        if let Some(page) = doc.objects.get_mut(page_id).and_then(dict_of_mut)
          && let Ok(Object::Dictionary(res)) = page.get_mut(b"Resources")
        {
          removed += prune_resource_dict(res, &used, preserve_subset_explicit);
        }
      }
      Some(rid) => {
        if let Some(res) = doc.objects.get_mut(&rid).and_then(dict_of_mut) {
          removed += prune_resource_dict(res, &used, preserve_subset_explicit);
        }
      }
    }
  }

  // 2. 安全なデフォルト値の除去 (PDF/A やサブセット整形時は明示維持を優先)
  if !preserve_subset_explicit {
    let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
    for id in ids {
      let Some(obj) = doc.objects.get(&id) else {
        continue;
      };
      let Some(d) = dict_of(obj) else { continue };
      let typ = get_name(doc, d, b"Type").map(|n| n.to_vec());
      let sub = get_name(doc, d, b"Subtype").map(|n| n.to_vec());
      let drop_rotate = typ.as_deref() == Some(b"Page") && get_i64(doc, d, b"Rotate") == Some(0);
      let drop_matrix = sub.as_deref() == Some(b"Form")
        && get_numbers(doc, d, b"Matrix", 6) == Some(vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
      let drop_interp = sub.as_deref() == Some(b"Image")
        && get(doc, d, b"Interpolate").and_then(|o| o.as_bool().ok()) == Some(false);
      if let Some(dm) = doc.objects.get_mut(&id).and_then(dict_of_mut) {
        if drop_rotate && dm.remove(b"Rotate").is_some() {
          removed += 1;
        }
        if drop_matrix && dm.remove(b"Matrix").is_some() {
          removed += 1;
        }
        if drop_interp && dm.remove(b"Interpolate").is_some() {
          removed += 1;
        }
      }
    }
  }
  removed
}

#[cfg(test)]
mod tests {
  use super::*;
  use lopdf::dictionary;

  #[test]
  fn prunes_unused_font_and_default_rotate() {
    let mut doc = Document::with_version("1.7");
    let f1 = doc.add_object(
      dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
    );
    let f2 = doc
      .add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier" });
    let content = doc.add_object(Stream::new(
      Dictionary::new(),
      b"BT /F1 12 Tf (Hi) Tj ET".to_vec(),
    ));
    let page = doc.add_object(dictionary! {
      "Type" => "Page",
      "Rotate" => 0,
      "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
      "Contents" => content,
      "Resources" => dictionary! {
        "Font" => dictionary! { "F1" => f1, "F2" => f2 },
        "ProcSet" => vec![Object::Name(b"PDF".to_vec())],
      },
    });
    let pages = doc.add_object(
      dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page)], "Count" => 1 },
    );
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", Object::Reference(cat));

    let n = prune_unused_resources_and_defaults(&mut doc, false);
    assert_eq!(n, 3); // F2 + ProcSet + Rotate 0
    let pdict = doc.objects.get(&page).and_then(dict_of).unwrap();
    assert!(pdict.get(b"Rotate").is_err());
    let fonts = pdict
      .get(b"Resources")
      .unwrap()
      .as_dict()
      .unwrap()
      .get(b"Font")
      .unwrap()
      .as_dict()
      .unwrap();
    assert!(fonts.has(b"F1") && !fonts.has(b"F2"));
  }
}
