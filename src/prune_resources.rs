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

// 使用中リソースの辞書が名前で参照する色空間を拾う。
// 画像辞書の /ColorSpace /CS1 のような参照は演算子に現れないため、
// ここで拾わないと剪定で色空間が欠ける。
fn collect_dict_colorspace(
  doc: &Document,
  dict: &Dictionary,
  used: &mut HashMap<&'static [u8], HashSet<Vec<u8>>>,
) {
  if let Some(name) = dict.get(b"ColorSpace").ok().and_then(|o| o.as_name().ok()) {
    used.entry(b"ColorSpace").or_default().insert(name.to_vec());
  }
  // シェーディングパターンは /Shading 辞書の中に色空間を持つ
  if let Some(shading) = get(doc, dict, b"Shading").and_then(dict_of) {
    collect_dict_colorspace(doc, shading, used);
  }
  // 画像の SMask も同じ形で色空間を参照しうる
  if let Some(smask) = get(doc, dict, b"SMask").and_then(dict_of) {
    collect_dict_colorspace(doc, smask, used);
  }
}

// Resources を持たないストリームは、呼び出し側の資源を継承して描かれる。
// その内容流が使う名前も使用中として数える。解析できなければ false を返し、
// 呼び出し側は剪定そのものを見送る。
fn collect_inherited_stream_names(
  doc: &Document,
  stream_id: ObjectId,
  used: &mut HashMap<&'static [u8], HashSet<Vec<u8>>>,
) -> bool {
  let Some(ops) = parse_content(doc, stream_id) else {
    return false;
  };
  if ops.iter().any(|op| op.operator == "BI") {
    return false;
  }
  collect_used_names(&ops, used);
  true
}

// ページ内容流の演算子だけでは見えない使用名を、使用中リソースと
// 注釈の外観ストリームからたどって補う。判断できない形があれば false。
fn expand_used_names(
  doc: &Document,
  page_id: ObjectId,
  page_res: Option<&Dictionary>,
  used: &mut HashMap<&'static [u8], HashSet<Vec<u8>>>,
) -> bool {
  // 注釈の外観ストリーム。Resources が無ければページ資源を継承する
  if let Some(page) = doc.objects.get(&page_id).and_then(dict_of)
    && let Some(annots) = get(doc, page, b"Annots").and_then(|o| o.as_array().ok())
  {
    for annot in annots {
      let Some(annot_dict) = deref(doc, annot).and_then(|(_, o)| dict_of(o)) else {
        continue;
      };
      let Some(ap) = get(doc, annot_dict, b"AP").and_then(dict_of) else {
        continue;
      };
      let mut stack: Vec<&Object> = ap.iter().map(|(_, v)| v).collect();
      while let Some(obj) = stack.pop() {
        let Some((id, resolved)) = deref(doc, obj) else {
          return false;
        };
        match resolved {
          Object::Stream(stream) => {
            collect_dict_colorspace(doc, &stream.dict, used);
            if !stream.dict.has(b"Resources") {
              let Some(id) = id else { return false };
              if !collect_inherited_stream_names(doc, id, used) {
                return false;
              }
            }
          }
          Object::Dictionary(d) => stack.extend(d.iter().map(|(_, v)| v)),
          _ => {}
        }
      }
    }
  }

  // 使用中リソースの辞書内参照と、Resources を持たないパターン・Type3 の内容流。
  // 新しく増えた使用名がさらに参照を連れてくるため、増えなくなるまで繰り返す
  let mut visited: HashSet<ObjectId> = HashSet::new();
  loop {
    let before: usize = used.values().map(|set| set.len()).sum();
    for category in [b"XObject".as_slice(), b"Pattern", b"Shading", b"Font"] {
      let entries = resource_map(doc, page_res, category);
      let names: Vec<Vec<u8>> = used
        .get(category)
        .map(|set| set.iter().cloned().collect())
        .unwrap_or_default();
      for name in names {
        let Some(obj) = entries.get(&name) else {
          continue;
        };
        let Some((id, resolved)) = deref(doc, obj) else {
          return false;
        };
        let Some(dict) = dict_of(resolved) else {
          continue;
        };
        collect_dict_colorspace(doc, dict, used);
        let Some(id) = id else { continue };
        if !visited.insert(id) {
          continue;
        }
        if category == b"Pattern"
          && let Object::Stream(stream) = resolved
          && !stream.dict.has(b"Resources")
          && !collect_inherited_stream_names(doc, id, used)
        {
          return false;
        }
        if category == b"Font"
          && get_name(doc, dict, b"Subtype") == Some(b"Type3".as_slice())
          && !dict.has(b"Resources")
        {
          let Some(charprocs) = get(doc, dict, b"CharProcs").and_then(dict_of) else {
            return false;
          };
          for (_, proc_obj) in charprocs.iter() {
            let Ok(proc_id) = proc_obj.as_reference() else {
              return false;
            };
            if !collect_inherited_stream_names(doc, proc_id, used) {
              return false;
            }
          }
        }
      }
    }
    if used.values().map(|set| set.len()).sum::<usize>() == before {
      return true;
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
    if !expand_used_names(doc, *page_id, page_res.as_ref(), &mut used) {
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
      // Rotate は親 Pages から継承される。明示的な 0 を消すと親の回転が
      // 効いて表示が変わるため、デフォルト値として扱わない
      let _ = typ;
      let drop_matrix = sub.as_deref() == Some(b"Form")
        && get_numbers(doc, d, b"Matrix", 6) == Some(vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
      let drop_interp = sub.as_deref() == Some(b"Image")
        && get(doc, d, b"Interpolate").and_then(|o| o.as_bool().ok()) == Some(false);
      if let Some(dm) = doc.objects.get_mut(&id).and_then(dict_of_mut) {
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
  fn prunes_unused_font_and_keeps_explicit_rotate_zero() {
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
    assert_eq!(n, 2); // F2 + ProcSet。Rotate 0 は親の回転を打ち消すため残す
    let pdict = doc.objects.get(&page).and_then(dict_of).unwrap();
    assert_eq!(pdict.get(b"Rotate").unwrap().as_i64().unwrap(), 0);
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
  #[test]
  fn keeps_colorspace_named_by_image_dict() {
    let mut doc = Document::with_version("1.7");
    let cs = doc.add_object(Object::Array(vec![Object::Name(b"DeviceRGB".to_vec())]));
    let image = doc.add_object(Stream::new(
      dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1,
        "BitsPerComponent" => 8, "ColorSpace" => Object::Name(b"CS1".to_vec()),
      },
      vec![0, 0, 0],
    ));
    let content = doc.add_object(Stream::new(
      Dictionary::new(),
      b"q 10 0 0 10 0 0 cm /Im1 Do Q".to_vec(),
    ));
    let page = doc.add_object(dictionary! {
      "Type" => "Page",
      "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
      "Contents" => content,
      "Resources" => dictionary! {
        "XObject" => dictionary! { "Im1" => image },
        "ColorSpace" => dictionary! { "CS1" => cs, "CS2" => Object::Name(b"DeviceGray".to_vec()) },
      },
    });
    let pages = doc.add_object(
      dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page)], "Count" => 1 },
    );
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", Object::Reference(cat));

    prune_unused_resources_and_defaults(&mut doc, false);
    let spaces = doc
      .objects
      .get(&page)
      .and_then(dict_of)
      .unwrap()
      .get(b"Resources")
      .unwrap()
      .as_dict()
      .unwrap()
      .get(b"ColorSpace")
      .unwrap()
      .as_dict()
      .unwrap();
    assert!(spaces.has(b"CS1") && !spaces.has(b"CS2"));
  }

  #[test]
  fn keeps_font_used_only_by_annotation_appearance() {
    let mut doc = Document::with_version("1.7");
    let f1 = doc.add_object(
      dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
    );
    let f2 = doc
      .add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier" });
    // Resources を持たない外観ストリームはページ資源を継承する
    let appearance = doc.add_object(Stream::new(
      dictionary! { "Type" => "XObject", "Subtype" => "Form" },
      b"BT /F2 12 Tf (Note) Tj ET".to_vec(),
    ));
    let annot = doc.add_object(dictionary! {
      "Type" => "Annot", "Subtype" => "Text",
      "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
      "AP" => dictionary! { "N" => appearance },
    });
    let content = doc.add_object(Stream::new(
      Dictionary::new(),
      b"BT /F1 12 Tf (Hi) Tj ET".to_vec(),
    ));
    let page = doc.add_object(dictionary! {
      "Type" => "Page",
      "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
      "Contents" => content,
      "Annots" => vec![Object::Reference(annot)],
      "Resources" => dictionary! {
        "Font" => dictionary! { "F1" => f1, "F2" => f2 },
      },
    });
    let pages = doc.add_object(
      dictionary! { "Type" => "Pages", "Kids" => vec![Object::Reference(page)], "Count" => 1 },
    );
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", Object::Reference(cat));

    prune_unused_resources_and_defaults(&mut doc, false);
    let fonts = doc
      .objects
      .get(&page)
      .and_then(dict_of)
      .unwrap()
      .get(b"Resources")
      .unwrap()
      .as_dict()
      .unwrap()
      .get(b"Font")
      .unwrap()
      .as_dict()
      .unwrap();
    assert!(fonts.has(b"F1") && fonts.has(b"F2"));
  }
}
