use crate::*;

// 未使用リソースの除去と、表示を変えない安全なデフォルト値の除去。
// 共有リソース・AcroForm DR・解析不能コンテンツは安全側に倒して触らない。

type UsedNames = HashMap<&'static [u8], HashSet<Vec<u8>>>;

fn collect_used_names(ops: &[Operation], used: &mut UsedNames) {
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
// ここで拾わないと剪定で色空間が欠ける。透明度グループの /CS、
// シェーディングや SMask の中の参照、[/Pattern /CS1] のような
// 色空間配列の下地色空間も同じ形で現れる。見つけていない形が
// あっても欠けないよう、辞書と配列をたどって名前参照を広く拾う。
// 自前の Resources の中はその資源の名前空間なのでたどらない。
fn collect_name_refs(
  doc: &Document,
  obj: &Object,
  used: &mut UsedNames,
  depth: usize,
  visited: &mut HashSet<ObjectId>,
) {
  if depth > 16 {
    return;
  }
  let Some((id, resolved)) = deref(doc, obj) else {
    return;
  };
  if let Some(id) = id
    && !visited.insert(id)
  {
    return;
  }
  match resolved {
    Object::Dictionary(d) => {
      for (key, value) in d.iter() {
        if key == b"Resources" {
          continue;
        }
        if matches!(key.as_slice(), b"ColorSpace" | b"CS")
          && let Ok(name) = value.as_name()
        {
          used.entry(b"ColorSpace").or_default().insert(name.to_vec());
        }
        collect_name_refs(doc, value, used, depth + 1, visited);
      }
    }
    Object::Stream(s) => {
      for (key, value) in s.dict.iter() {
        if key == b"Resources" {
          continue;
        }
        if matches!(key.as_slice(), b"ColorSpace" | b"CS")
          && let Ok(name) = value.as_name()
        {
          used.entry(b"ColorSpace").or_default().insert(name.to_vec());
        }
        collect_name_refs(doc, value, used, depth + 1, visited);
      }
    }
    Object::Array(a) => {
      // 色空間配列の下地・代替色空間が名前で参照される形。
      // Separation と DeviceN は色材名の次が代替色空間である
      let family = a.first().and_then(|o| o.as_name().ok());
      let base_index = match family {
        Some(b"Pattern" | b"Indexed" | b"I") => Some(1),
        Some(b"Separation" | b"DeviceN") => Some(2),
        _ => None,
      };
      if let Some(i) = base_index
        && let Some(name) = a.get(i).and_then(|o| o.as_name().ok())
      {
        used.entry(b"ColorSpace").or_default().insert(name.to_vec());
      }
      for v in a {
        collect_name_refs(doc, v, used, depth + 1, visited);
      }
    }
    _ => {}
  }
}

fn collect_dict_colorspace(
  doc: &Document,
  dict: &Dictionary,
  used: &mut UsedNames,
) {
  collect_name_refs(
    doc,
    &Object::Dictionary(dict.clone()),
    used,
    0,
    &mut HashSet::new(),
  );
}

// 注釈やフォームの /DA はフォント名を含む。外観が無い場合に
// 表示側が生成する外観で使われるため、使用中として数える。
fn collect_da_font(
  doc: &Document,
  dict: &Dictionary,
  used: &mut UsedNames,
) {
  let Some(da) = get(doc, dict, b"DA").and_then(|o| o.as_str().ok()) else {
    return;
  };
  let text = String::from_utf8_lossy(da);
  let tokens: Vec<&str> = text.split_whitespace().collect();
  // 形は /名前 サイズ Tf の3語
  for triple in tokens.windows(3) {
    if triple[2] == "Tf"
      && let Some(name) = triple[0].strip_prefix('/')
    {
      used.entry(b"Font").or_default().insert(name.as_bytes().to_vec());
    }
  }
}

// Resources を持たないストリームは、呼び出し側の資源を継承して描かれる。
// その内容流が使う名前も使用中として数える。解析できなければ false を返し、
// 呼び出し側は剪定そのものを見送る。
fn collect_inherited_stream_names(
  doc: &Document,
  stream_id: ObjectId,
  used: &mut UsedNames,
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
  used: &mut UsedNames,
) -> bool {
  // ページの透明度グループと、暗黙参照される Default* 色空間の参照先
  if let Some(page) = doc.objects.get(&page_id).and_then(dict_of)
    && let Some(group) = get(doc, page, b"Group")
  {
    collect_name_refs(doc, group, used, 0, &mut HashSet::new());
  }
  for (name, obj) in resource_map(doc, page_res, b"ColorSpace") {
    if matches!(
      name.as_slice(),
      b"DefaultGray" | b"DefaultRGB" | b"DefaultCMYK"
    ) {
      collect_name_refs(doc, obj, used, 0, &mut HashSet::new());
    }
  }

  // 注釈の外観ストリーム。Resources が無ければページ資源を継承する。
  // 注釈が解決できない形は、見落としを避けるため剪定を見送る
  if let Some(page) = doc.objects.get(&page_id).and_then(dict_of)
    && page.has(b"Annots")
  {
    let Some(annots) = get(doc, page, b"Annots").and_then(|o| o.as_array().ok()) else {
      return false;
    };
    for annot in annots {
      let Some(annot_dict) = deref(doc, annot).and_then(|(_, o)| dict_of(o)) else {
        return false;
      };
      collect_da_font(doc, annot_dict, used);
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
    for category in [
      b"XObject".as_slice(),
      b"Pattern",
      b"Shading",
      b"Font",
      b"ColorSpace",
      b"ExtGState",
      b"Properties",
    ] {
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
        // 色空間配列など、辞書でないエントリの名前参照も拾う
        collect_name_refs(doc, resolved, used, 0, &mut HashSet::new());
        let Some(dict) = dict_of(resolved) else {
          continue;
        };
        let Some(id) = id else { continue };
        if !visited.insert(id) {
          continue;
        }
        // Resources を持たない Form・パターンは呼び出し側の資源を継承する。
        // 注釈外観やパターンの中から呼ばれる Form もここで拾う
        if matches!(category, b"Pattern" | b"XObject")
          && let Object::Stream(stream) = resolved
          && !stream.dict.has(b"Resources")
          && !collect_inherited_stream_names(doc, id, used)
        {
          return false;
        }
        // ExtGState の SMask フォームが Resources を持たない場合も継承する
        if category == b"ExtGState"
          && let Some(smask) = get(doc, dict, b"SMask").and_then(dict_of)
          && let Some(form) = smask.get(b"G").ok()
        {
          let Some((form_id, form_obj)) = deref(doc, form) else {
            return false;
          };
          if let Object::Stream(stream) = form_obj
            && !stream.dict.has(b"Resources")
          {
            let Some(form_id) = form_id else { return false };
            if !collect_inherited_stream_names(doc, form_id, used) {
              return false;
            }
          }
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
  used: &UsedNames,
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

// ページ資源を剪定できるか判定し、使用名を集める。
// 見送る場合は理由コードを返す。--analyze の集計と共用する。
fn page_prune_plan(
  doc: &Document,
  page_id: ObjectId,
  ref_counts: &HashMap<ObjectId, usize>,
) -> Result<
  (
    Option<ObjectId>,
    UsedNames,
  ),
  &'static str,
> {
  let res_target =
    has_inline_resources_conflict(doc, page_id, ref_counts).ok_or("shared_or_inherited_resources")?;
  let mut used: UsedNames = HashMap::new();
  for sid in doc.get_page_contents(page_id) {
    let ops = parse_content(doc, sid).ok_or("unparseable_content")?;
    if ops.iter().any(|op| op.operator == "BI") {
      return Err("inline_image_content");
    }
    collect_used_names(&ops, &mut used);
  }
  // ページから直接呼ばれる Form のうち Resources を持たないものは
  // 親資源を継承するため、ページ単位で見送る
  let page_res = page_resources(doc, page_id);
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
    return Err("inheriting_form");
  }
  if !expand_used_names(doc, page_id, page_res.as_ref(), &mut used) {
    return Err("unresolved_references");
  }
  Ok((res_target, used))
}

/// --analyze 用に、剪定できるページ数と見送り理由を数える。
pub(crate) fn assess_resource_pruning(doc: &Document) -> (usize, BTreeMap<String, usize>) {
  let ref_counts = count_ref_occurrences(doc);
  let mut eligible = 0;
  let mut skipped: BTreeMap<String, usize> = BTreeMap::new();
  for page_id in doc.get_pages().values() {
    match page_prune_plan(doc, *page_id, &ref_counts) {
      Ok(_) => eligible += 1,
      Err(reason) => *skipped.entry(reason.to_string()).or_default() += 1,
    }
  }
  (eligible, skipped)
}

/// 単独所有のページ/Form 直属 Resources から未使用エントリを除去し、
/// 安全なデフォルト値も剪定する。
pub(crate) fn prune_unused_resources_and_defaults(
  doc: &mut Document,
  preserve_subset_explicit: bool,
) -> usize {
  let ref_counts = count_ref_occurrences(doc);
  let mut removed = 0usize;

  // 1. ページ直属 Resources の剪定。判定は page_prune_plan に寄せる
  let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
  for page_id in &pages {
    let Ok((res_target, used)) = page_prune_plan(doc, *page_id, &ref_counts) else {
      continue;
    };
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
  #[test]
  fn keeps_font_named_only_by_annotation_da() {
    let mut doc = Document::with_version("1.7");
    let f1 = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
    let f2 = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier" });
    let annot = doc.add_object(dictionary! { "Type" => "Annot", "Subtype" => "FreeText",
      "Rect" => vec![0.into(), 0.into(), 10.into(), 10.into()],
      "DA" => Object::string_literal("/F2 12 Tf 0 g") });
    let content = doc.add_object(Stream::new(Dictionary::new(), b"BT /F1 12 Tf (Hi) Tj ET".to_vec()));
    let page = doc.add_object(dictionary! { "Type" => "Page",
      "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
      "Contents" => content, "Annots" => vec![Object::Reference(annot)],
      "Resources" => dictionary! { "Font" => dictionary! { "F1" => f1, "F2" => f2 } } });
    let pages = doc.add_object(dictionary! { "Type" => "Pages",
      "Kids" => vec![Object::Reference(page)], "Count" => 1 });
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", Object::Reference(cat));
    prune_unused_resources_and_defaults(&mut doc, false);
    let fonts = doc.objects.get(&page).and_then(dict_of).unwrap()
      .get(b"Resources").unwrap().as_dict().unwrap()
      .get(b"Font").unwrap().as_dict().unwrap();
    assert!(fonts.has(b"F1") && fonts.has(b"F2"));
  }
}
