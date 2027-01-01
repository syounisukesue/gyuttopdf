use crate::*;

// Removal of annotations, JavaScript, and attachments, and form
// flattening. These can change what is displayed or drop document
// features, so they run only when explicitly requested. Elements that fail
// are noted and left in place, and processing continues.
pub(crate) fn catalog_remove(doc: &mut Document, key: &[u8]) -> bool {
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
pub(crate) fn page_annots(doc: &Document, page_id: ObjectId) -> Vec<ObjectId> {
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
      .push(crate::msg!("strip.acroform_dropped_with_annotations"));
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
fn is_direct_bad(obj: &Object, bad_ids: &HashSet<ObjectId>) -> bool {
  match obj {
    Object::Reference(id) => bad_ids.contains(id),
    Object::Dictionary(d) => bad_action_dict(d),
    Object::Stream(s) => bad_action_dict(&s.dict),
    _ => false,
  }
}

/// Walk dictionaries, inline sub-dictionaries, and arrays recursively,
/// removing dangerous actions (JavaScript / Launch) and AA while keeping
/// harmless ones such as GoTo.
fn clean_obj_actions(obj: &mut Object, bad_ids: &HashSet<ObjectId>, depth: usize) -> usize {
  if depth > 24 {
    return 0;
  }
  let mut removed = 0;
  if let Some(d) = dict_of_mut(obj) {
    if d.remove(b"AA").is_some() {
      removed += 1;
    }
    for key in [b"OpenAction".as_slice(), b"A", b"PA", b"Next"] {
      let direct_bad = d.get(key).is_ok_and(|v| is_direct_bad(v, bad_ids));
      if direct_bad {
        if d.remove(key).is_some() {
          removed += 1;
        }
        continue;
      }
      if key == b"Next"
        && let Ok(Object::Array(arr)) = d.get_mut(b"Next")
      {
        let before = arr.len();
        arr.retain(|item| !is_direct_bad(item, bad_ids));
        removed += before - arr.len();
        if arr.is_empty() {
          d.remove(b"Next");
        }
      }
    }
    let keys: Vec<Vec<u8>> = d.iter().map(|(k, _)| k.clone()).collect();
    for k in keys {
      if let Ok(v) = d.get_mut(&k) {
        removed += clean_obj_actions(v, bad_ids, depth + 1);
      }
    }
  } else if let Object::Array(arr) = obj {
    for item in arr.iter_mut() {
      removed += clean_obj_actions(item, bad_ids, depth + 1);
    }
  }
  removed
}

pub(crate) fn strip_javascript(doc: &mut Document, _stats: &mut Stats) -> usize {
  let mut removed = 0;
  if catalog_nested_remove(doc, b"Names", b"JavaScript") {
    removed += 1;
  }
  let bad_ids: HashSet<ObjectId> = doc
    .objects
    .iter()
    .filter(|(_, obj)| is_bad_action(doc, obj))
    .map(|(id, _)| *id)
    .collect();
  for (id, obj) in doc.objects.iter_mut() {
    if bad_ids.contains(id) {
      continue;
    }
    removed += clean_obj_actions(obj, &bad_ids, 0);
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

  #[test]
  fn strip_javascript_cleans_inline_next_chains_and_keeps_goto() {
    let mut doc = Document::new();
    let indirect_js = doc.add_object(Object::Dictionary(dict(vec![("S", name("JavaScript"))])));
    let link_id = doc.add_object(Object::Dictionary(dict(vec![
      ("Subtype", name("Link")),
      (
        "A",
        Object::Dictionary(dict(vec![
          ("S", name("GoTo")),
          (
            "Next",
            Object::Array(vec![
              Object::Dictionary(dict(vec![("S", name("JavaScript"))])),
              Object::Dictionary(dict(vec![
                ("S", name("URI")),
                ("Next", Object::Reference(indirect_js)),
              ])),
            ]),
          ),
        ])),
      ),
      (
        "AA",
        Object::Dictionary(dict(vec![(
          "O",
          Object::Dictionary(dict(vec![("S", name("JavaScript"))])),
        )])),
      ),
    ])));
    let page_id = doc.add_object(Object::Dictionary(dict(vec![
      ("Type", name("Page")),
      ("MediaBox", ints(&[0, 0, 612, 792])),
      ("Annots", Object::Array(vec![Object::Reference(link_id)])),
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

    let mut stats = Stats::default();
    // OpenAction (1) + AA (1) + inline JS in the Next array (1) + indirect JS under the URI Next (1) = 4
    assert_eq!(strip_javascript(&mut doc, &mut stats), 4);
    let link = doc.objects.get(&link_id).and_then(dict_of).unwrap();
    assert!(link.get(b"AA").is_err());
    let a_dict = link.get(b"A").unwrap().as_dict().unwrap();
    assert_eq!(get_name(&doc, a_dict, b"S"), Some(b"GoTo".as_slice()));
    let next_arr = a_dict.get(b"Next").unwrap().as_array().unwrap();
    assert_eq!(next_arr.len(), 1);
    assert!(next_arr[0].as_dict().unwrap().get(b"Next").is_err());

    assert_eq!(strip_annotations(&mut doc, &mut stats), 1);
    let page = doc.objects.get(&page_id).and_then(dict_of).unwrap();
    assert!(page.get(b"Annots").is_err());
    assert!(doc.catalog().unwrap().get(b"AcroForm").is_err());
  }
}
