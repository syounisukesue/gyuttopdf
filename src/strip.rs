use crate::*;

// 注釈・JavaScript・添付ファイルの除去と、フォームのフラット化。
// 表示内容を変えうる、または文書の機能を落とす処理なので、
// 明示指定の場合だけ呼ぶ想定。失敗した要素は注記して残し、処理は続ける。
fn catalog_remove(doc: &mut Document, key: &[u8]) -> bool {
  doc
    .catalog_mut()
    .map(|c| c.remove(key).is_some())
    .unwrap_or(false)
}
fn catalog_nested_remove(doc: &mut Document, parent: &[u8], key: &[u8]) -> bool {
  let raw = doc.catalog().ok().and_then(|c| c.get(parent).ok().cloned());
  match raw {
    Some(Object::Reference(id)) => doc
      .objects
      .get_mut(&id)
      .and_then(dict_of_mut)
      .map(|d| d.remove(key).is_some())
      .unwrap_or(false),
    Some(Object::Dictionary(_)) => doc
      .catalog_mut()
      .ok()
      .and_then(|c| c.get_mut(parent).ok())
      .and_then(dict_of_mut)
      .map(|d| d.remove(key).is_some())
      .unwrap_or(false),
    _ => false,
  }
}
fn page_annots(doc: &Document, page_id: ObjectId) -> Vec<ObjectId> {
  let Some(page) = doc.objects.get(&page_id).and_then(dict_of) else {
    return Vec::new();
  };
  let Some(annots) = get(doc, page, b"Annots").and_then(|o| o.as_array().ok()) else {
    return Vec::new();
  };
  annots
    .iter()
    .filter_map(|o| o.as_reference().ok())
    .collect()
}
pub(crate) fn strip_annotations(doc: &mut Document, stats: &mut Stats) -> usize {
  let mut removed = 0;
  let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
  for page_id in pages {
    let count = page_annots(doc, page_id).len();
    let had = doc
      .objects
      .get_mut(&page_id)
      .and_then(dict_of_mut)
      .map(|d| d.remove(b"Annots").is_some())
      .unwrap_or(false);
    if had {
      removed += count;
    }
  }
  if catalog_remove(doc, b"AcroForm") {
    stats
      .notes
      .push("注釈除去に伴い AcroForm も落とした".into());
  }
  removed
}
fn bad_action_dict(d: &Dictionary) -> bool {
  matches!(
    d.get(b"S").ok().and_then(|o| o.as_name().ok()),
    Some(b"JavaScript") | Some(b"Launch")
  )
}
fn is_bad_action(doc: &Document, obj: &Object) -> bool {
  deref(doc, obj)
    .and_then(|(_, o)| dict_of(o))
    .map(bad_action_dict)
    .unwrap_or(false)
}
pub(crate) fn strip_javascript(doc: &mut Document, _stats: &mut Stats) -> usize {
  let mut removed = 0;
  for key in [b"OpenAction".as_slice(), b"AA"] {
    if catalog_remove(doc, key) {
      removed += 1;
    }
  }
  if catalog_nested_remove(doc, b"Names", b"JavaScript") {
    removed += 1;
  }
  let bad_ids: HashSet<ObjectId> = doc
    .objects
    .iter()
    .filter(|(_, obj)| is_bad_action(doc, obj))
    .map(|(id, _)| *id)
    .collect();
  for obj in doc.objects.values_mut() {
    let Some(d) = dict_of_mut(obj) else { continue };
    if d.remove(b"AA").is_some() {
      removed += 1;
    }
    for key in [b"A".as_slice(), b"PA"] {
      let bad = match d.get(key) {
        Ok(Object::Reference(id)) => bad_ids.contains(id),
        Ok(Object::Dictionary(ad)) => bad_action_dict(ad),
        _ => false,
      };
      if bad && d.remove(key).is_some() {
        removed += 1;
      }
    }
    let next_bad = match d.get(b"Next") {
      Ok(Object::Reference(id)) => bad_ids.contains(id),
      Ok(Object::Array(arr)) => arr.iter().any(|o| {
        o.as_reference()
          .map(|id| bad_ids.contains(&id))
          .unwrap_or(false)
      }),
      Ok(Object::Dictionary(ad)) => bad_action_dict(ad),
      _ => false,
    };
    if next_bad && d.remove(b"Next").is_some() {
      removed += 1;
    }
  }
  removed
}
pub(crate) fn strip_attachments(doc: &mut Document, _stats: &mut Stats) -> usize {
  let mut removed = 0;
  if catalog_nested_remove(doc, b"Names", b"EmbeddedFiles") {
    removed += 1;
  }
  if catalog_remove(doc, b"AF") {
    removed += 1;
  }
  for obj in doc.objects.values_mut() {
    let Some(d) = dict_of_mut(obj) else { continue };
    let is_file_annot = d
      .get(b"Subtype")
      .ok()
      .and_then(|o| o.as_name().ok())
      .map(|n| n == b"FileAttachment".as_slice())
      .unwrap_or(false);
    if !is_file_annot {
      continue;
    }
    for key in [b"FS".as_slice(), b"EF"] {
      if d.remove(key).is_some() {
        removed += 1;
      }
    }
  }
  removed
}
type Affine = [f64; 6];
fn compose(m: Affine, n: Affine) -> Affine {
  [
    m[0] * n[0] + m[1] * n[2],
    m[0] * n[1] + m[1] * n[3],
    m[2] * n[0] + m[3] * n[2],
    m[2] * n[1] + m[3] * n[3],
    m[4] * n[0] + m[5] * n[2] + n[4],
    m[4] * n[1] + m[5] * n[3] + n[5],
  ]
}
fn apply(m: Affine, x: f64, y: f64) -> (f64, f64) {
  (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}
fn appearance_stream(doc: &Document, annot: &Dictionary) -> Option<ObjectId> {
  let ap = get(doc, annot, b"AP").and_then(dict_of)?;
  let n = ap.get(b"N").ok()?;
  if let Ok(id) = n.as_reference()
    && doc
      .objects
      .get(&id)
      .map(|o| o.as_stream().is_ok())
      .unwrap_or(false)
  {
    return Some(id);
  }
  let states = get(doc, ap, b"N").and_then(dict_of)?;
  let state = get_name(doc, annot, b"AS")?;
  states.get(state).ok()?.as_reference().ok()
}
fn appearance_matrix(doc: &Document, annot: &Dictionary, stream_id: ObjectId) -> Option<Affine> {
  let rect = get_numbers(doc, annot, b"Rect", 4)?;
  let (rx1, ry1) = (rect[0].min(rect[2]), rect[1].min(rect[3]));
  let (rw, rh) = ((rect[2] - rect[0]).abs(), (rect[3] - rect[1]).abs());
  if rw <= 0.0 || rh <= 0.0 {
    return None;
  }
  let stream = doc.objects.get(&stream_id)?.as_stream().ok()?;
  let bbox = get_numbers(doc, &stream.dict, b"BBox", 4)?;
  let matrix: Affine = match get_numbers(doc, &stream.dict, b"Matrix", 6) {
    Some(v) => [v[0], v[1], v[2], v[3], v[4], v[5]],
    None => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
  };
  let corners = [
    apply(matrix, bbox[0], bbox[1]),
    apply(matrix, bbox[0], bbox[3]),
    apply(matrix, bbox[2], bbox[1]),
    apply(matrix, bbox[2], bbox[3]),
  ];
  let min_x = corners.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
  let max_x = corners
    .iter()
    .map(|c| c.0)
    .fold(f64::NEG_INFINITY, f64::max);
  let min_y = corners.iter().map(|c| c.1).fold(f64::INFINITY, f64::min);
  let max_y = corners
    .iter()
    .map(|c| c.1)
    .fold(f64::NEG_INFINITY, f64::max);
  if max_x - min_x <= 0.0 || max_y - min_y <= 0.0 {
    return None;
  }
  let sx = rw / (max_x - min_x);
  let sy = rh / (max_y - min_y);
  let to_rect: Affine = [sx, 0.0, 0.0, sy, rx1 - min_x * sx, ry1 - min_y * sy];
  Some(compose(matrix, to_rect))
}
fn fmt_num(v: f64) -> String {
  let r = (v * 10_000.0).round() / 10_000.0;
  if r.fract() == 0.0 {
    format!("{}", r as i64)
  } else {
    format!("{r}")
  }
}
fn register_xobject(
  doc: &mut Document,
  page_id: ObjectId,
  stream_id: ObjectId,
  counter: &mut usize,
) -> Option<Vec<u8>> {
  let mut resources = page_resources(doc, page_id).unwrap_or_default();
  let mut xobjects = get(doc, &resources, b"XObject")
    .and_then(dict_of)
    .cloned()
    .unwrap_or_default();
  let name = loop {
    *counter += 1;
    let candidate = format!("GyuttoFlat{counter}").into_bytes();
    if xobjects.get(&candidate).is_err() {
      break candidate;
    }
  };
  xobjects.set(name.clone(), Object::Reference(stream_id));
  resources.set("XObject", Object::Dictionary(xobjects));
  let page = doc.objects.get_mut(&page_id).and_then(dict_of_mut)?;
  page.set("Resources", Object::Dictionary(resources));
  Some(name)
}
fn append_content(doc: &mut Document, page_id: ObjectId, code: String) -> bool {
  let stream_id = doc.add_object(Stream::new(Dictionary::new(), code.into_bytes()));
  let raw = doc
    .objects
    .get(&page_id)
    .and_then(dict_of)
    .and_then(|p| p.get(b"Contents").ok().cloned());
  match raw {
    None => {
      if let Some(page) = doc.objects.get_mut(&page_id).and_then(dict_of_mut) {
        page.set("Contents", Object::Reference(stream_id));
        true
      } else {
        false
      }
    }
    Some(Object::Array(mut arr)) => {
      arr.push(Object::Reference(stream_id));
      if let Some(page) = doc.objects.get_mut(&page_id).and_then(dict_of_mut) {
        page.set("Contents", Object::Array(arr));
        true
      } else {
        false
      }
    }
    Some(Object::Reference(id)) => {
      let is_array = doc
        .objects
        .get(&id)
        .map(|o| matches!(o, Object::Array(_)))
        .unwrap_or(false);
      if is_array {
        if let Some(Object::Array(arr)) = doc.objects.get_mut(&id) {
          arr.push(Object::Reference(stream_id));
          true
        } else {
          false
        }
      } else if let Some(page) = doc.objects.get_mut(&page_id).and_then(dict_of_mut) {
        page.set(
          "Contents",
          Object::Array(vec![Object::Reference(id), Object::Reference(stream_id)]),
        );
        true
      } else {
        false
      }
    }
    Some(_) => false,
  }
}
fn remove_annots(doc: &mut Document, page_id: ObjectId, done: &HashSet<ObjectId>) {
  let raw = doc
    .objects
    .get(&page_id)
    .and_then(dict_of)
    .and_then(|p| p.get(b"Annots").ok().cloned());
  let keep = |arr: &[Object]| -> Vec<Object> {
    arr
      .iter()
      .filter(|o| {
        o.as_reference()
          .map(|id| !done.contains(&id))
          .unwrap_or(true)
      })
      .cloned()
      .collect()
  };
  match raw {
    Some(Object::Array(arr)) => {
      let kept = keep(&arr);
      if let Some(page) = doc.objects.get_mut(&page_id).and_then(dict_of_mut) {
        if kept.is_empty() {
          page.remove(b"Annots");
        } else {
          page.set("Annots", Object::Array(kept));
        }
      }
    }
    Some(Object::Reference(id)) => {
      let kept = doc
        .objects
        .get(&id)
        .and_then(|o| o.as_array().ok())
        .map(|arr| keep(arr));
      if let Some(kept) = kept {
        if kept.is_empty() {
          if let Some(page) = doc.objects.get_mut(&page_id).and_then(dict_of_mut) {
            page.remove(b"Annots");
          }
        } else if let Some(Object::Array(arr)) = doc.objects.get_mut(&id) {
          *arr = kept;
        }
      }
    }
    _ => {}
  }
}
pub(crate) fn flatten_forms(doc: &mut Document, stats: &mut Stats) -> usize {
  let mut flattened = 0;
  let mut no_appearance = 0;
  let mut rotated = 0;
  let mut hidden = 0;
  let mut counter = 0;
  let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
  for page_id in pages {
    let annots = page_annots(doc, page_id);
    let mut done: HashSet<ObjectId> = HashSet::new();
    for annot_id in annots {
      let Some(annot) = doc.objects.get(&annot_id).and_then(dict_of).cloned() else {
        continue;
      };
      if get_i64(doc, &annot, b"Rotate").unwrap_or(0) != 0 {
        rotated += 1;
        continue;
      }
      let flags = get_i64(doc, &annot, b"F").unwrap_or(0);
      if flags & 0b10_0011 != 0 {
        hidden += 1;
        continue;
      }
      let Some(stream_id) = appearance_stream(doc, &annot) else {
        no_appearance += 1;
        continue;
      };
      let Some(m) = appearance_matrix(doc, &annot, stream_id) else {
        no_appearance += 1;
        continue;
      };
      let stream_id = {
        let needs_subtype = doc
          .objects
          .get(&stream_id)
          .and_then(|o| o.as_stream().ok())
          .map(|s| s.dict.get(b"Subtype").is_err())
          .unwrap_or(false);
        if needs_subtype {
          match doc.objects.get(&stream_id).cloned() {
            Some(Object::Stream(mut s)) => {
              s.dict.set("Subtype", Object::Name(b"Form".to_vec()));
              doc.add_object(Object::Stream(s))
            }
            _ => stream_id,
          }
        } else {
          stream_id
        }
      };
      let Some(name) = register_xobject(doc, page_id, stream_id, &mut counter) else {
        continue;
      };
      let code = format!(
        "q {} {} {} {} {} {} cm /{} Do Q\n",
        fmt_num(m[0]),
        fmt_num(m[1]),
        fmt_num(m[2]),
        fmt_num(m[3]),
        fmt_num(m[4]),
        fmt_num(m[5]),
        String::from_utf8_lossy(&name)
      );
      if append_content(doc, page_id, code) {
        done.insert(annot_id);
        flattened += 1;
      }
    }
    if !done.is_empty() {
      remove_annots(doc, page_id, &done);
    }
  }
  if no_appearance > 0 {
    stats.notes.push(format!(
      "外観ストリームがない注釈{no_appearance}件は焼き込まず残した"
    ));
  }
  if rotated > 0 {
    stats
      .notes
      .push(format!("回転した注釈{rotated}件は焼き込まず残した"));
  }
  if hidden > 0 {
    stats
      .notes
      .push(format!("非表示の注釈{hidden}件は焼き込まず残した"));
  }
  catalog_remove(doc, b"AcroForm");
  flattened
}
#[cfg(test)]
mod tests {
  use super::*;
  fn dict(pairs: Vec<(&str, Object)>) -> Dictionary {
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
  }
  fn name(n: &str) -> Object {
    Object::Name(n.as_bytes().to_vec())
  }
  fn ints(v: &[i64]) -> Object {
    Object::Array(v.iter().map(|n| Object::Integer(*n)).collect())
  }
  fn sample_doc() -> (Document, ObjectId) {
    let mut doc = Document::new();
    let mut ap = Dictionary::new();
    ap.set("Subtype", name("Form"));
    ap.set("BBox", ints(&[0, 0, 100, 20]));
    let ap_id = doc.add_object(Stream::new(ap, b"0 0 100 20 re f".to_vec()));
    let annot_id = doc.add_object(Object::Dictionary(dict(vec![
      ("Subtype", name("Widget")),
      ("Rect", ints(&[50, 700, 150, 720])),
      (
        "AP",
        Object::Dictionary(dict(vec![("N", Object::Reference(ap_id))])),
      ),
    ])));
    let content_id = doc.add_object(Stream::new(Dictionary::new(), b"BT ET".to_vec()));
    let page_id = doc.add_object(Object::Dictionary(dict(vec![
      ("Type", name("Page")),
      ("MediaBox", ints(&[0, 0, 612, 792])),
      ("Contents", Object::Reference(content_id)),
      ("Annots", Object::Array(vec![Object::Reference(annot_id)])),
    ])));
    let pages_id = doc.add_object(Object::Dictionary(dict(vec![
      ("Type", name("Pages")),
      ("Kids", Object::Array(vec![Object::Reference(page_id)])),
      ("Count", Object::Integer(1)),
    ])));
    let catalog_id = doc.add_object(Object::Dictionary(dict(vec![
      ("Type", name("Catalog")),
      ("Pages", Object::Reference(pages_id)),
      ("AcroForm", Object::Dictionary(Dictionary::new())),
      (
        "OpenAction",
        Object::Dictionary(dict(vec![("S", name("JavaScript"))])),
      ),
    ])));
    doc.trailer.set("Root", Object::Reference(catalog_id));
    (doc, page_id)
  }
  #[test]
  fn flatten_bakes_appearance_and_drops_acroform() {
    let (mut doc, page_id) = sample_doc();
    let mut stats = Stats::default();
    assert_eq!(flatten_forms(&mut doc, &mut stats), 1);
    let page = doc.objects.get(&page_id).and_then(dict_of).unwrap().clone();
    assert!(page.get(b"Annots").is_err());
    let contents = get(&doc, &page, b"Contents")
      .and_then(|o| o.as_array().ok())
      .unwrap()
      .clone();
    assert_eq!(contents.len(), 2);
    let added = contents[1].as_reference().unwrap();
    let code = doc
      .objects
      .get(&added)
      .and_then(|o| o.as_stream().ok())
      .map(|s| String::from_utf8_lossy(&s.content).into_owned())
      .unwrap();
    assert_eq!(code, "q 1 0 0 1 50 700 cm /GyuttoFlat1 Do Q\n");
    assert!(doc.catalog().unwrap().get(b"AcroForm").is_err());
  }
  #[test]
  fn strip_javascript_keeps_goto_and_strip_annotations() {
    let (mut doc, page_id) = sample_doc();
    let link_id = doc.add_object(Object::Dictionary(dict(vec![
      ("Subtype", name("Link")),
      ("A", Object::Dictionary(dict(vec![("S", name("GoTo"))]))),
      (
        "AA",
        Object::Dictionary(dict(vec![(
          "O",
          Object::Dictionary(dict(vec![("S", name("JavaScript"))])),
        )])),
      ),
    ])));
    if let Some(page) = doc.objects.get_mut(&page_id).and_then(dict_of_mut)
      && let Ok(Object::Array(arr)) = page.get_mut(b"Annots")
    {
      arr.push(Object::Reference(link_id));
    }
    let mut stats = Stats::default();
    assert_eq!(strip_javascript(&mut doc, &mut stats), 2); // OpenActionとAA
    let link = doc.objects.get(&link_id).and_then(dict_of).unwrap();
    assert!(link.get(b"A").is_ok() && link.get(b"AA").is_err());
    assert_eq!(strip_annotations(&mut doc, &mut stats), 2);
    let page = doc.objects.get(&page_id).and_then(dict_of).unwrap();
    assert!(page.get(b"Annots").is_err());
    assert!(doc.catalog().unwrap().get(b"AcroForm").is_err());
  }
}
