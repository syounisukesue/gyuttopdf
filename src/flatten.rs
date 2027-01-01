use crate::*;

// Baking form and annotation appearance streams into the page (--flatten).
// When a Widget that could not be baked (no appearance, and so on) remains,
// the AcroForm is kept so field values are not detached from the form and lost.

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
    && doc.objects.get(&id).is_some_and(|o| o.as_stream().is_ok())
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
  let r = round_f64(v);
  if r.fract() == 0.0 && r.abs() < 1e15 {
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
        .is_some_and(|o| matches!(o, Object::Array(_)));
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

fn count_remaining_widgets(doc: &Document, pages: &[ObjectId]) -> usize {
  let mut count = 0;
  for page_id in pages {
    let Some(page) = doc.objects.get(page_id).and_then(dict_of) else {
      continue;
    };
    let Some(annots) = get(doc, page, b"Annots").and_then(|o| o.as_array().ok()) else {
      continue;
    };
    for item in annots {
      if deref(doc, item)
        .and_then(|(_, o)| dict_of(o))
        .is_some_and(|d| get_name(doc, d, b"Subtype") == Some(b"Widget".as_slice()))
      {
        count += 1;
      }
    }
  }
  count
}

fn prune_baked_acroform_fields(doc: &mut Document, baked: &HashSet<ObjectId>) {
  if baked.is_empty() {
    return;
  }
  let standalone_baked: HashSet<ObjectId> = baked
    .iter()
    .copied()
    .filter(|id| {
      doc
        .objects
        .get(id)
        .and_then(dict_of)
        .is_none_or(|d| !d.has(b"Kids"))
    })
    .collect();
  if standalone_baked.is_empty() {
    return;
  }
  let acro_raw = doc
    .catalog()
    .ok()
    .and_then(|c| c.get(b"AcroForm").ok().cloned());
  match acro_raw {
    Some(Object::Reference(acro_id)) => {
      if let Some(acro) = doc.objects.get_mut(&acro_id).and_then(dict_of_mut)
        && let Ok(Object::Array(fields)) = acro.get_mut(b"Fields")
      {
        fields.retain(|o| {
          o.as_reference()
            .map(|id| !standalone_baked.contains(&id))
            .unwrap_or(true)
        });
      }
    }
    Some(Object::Dictionary(_)) => {
      if let Ok(catalog) = doc.catalog_mut()
        && let Ok(Object::Dictionary(acro)) = catalog.get_mut(b"AcroForm")
        && let Ok(Object::Array(fields)) = acro.get_mut(b"Fields")
      {
        fields.retain(|o| {
          o.as_reference()
            .map(|id| !standalone_baked.contains(&id))
            .unwrap_or(true)
        });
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
  let mut all_done: HashSet<ObjectId> = HashSet::new();
  let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
  for &page_id in &pages {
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
          .is_some_and(|s| s.dict.get(b"Subtype").is_err());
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
        all_done.insert(annot_id);
        flattened += 1;
      }
    }
    if !done.is_empty() {
      remove_annots(doc, page_id, &done);
    }
  }
  if no_appearance > 0 {
    stats
      .notes
      .push(crate::msg!("flatten.no_appearance_kept", no_appearance));
  }
  if rotated > 0 {
    stats
      .notes
      .push(crate::msg!("flatten.rotated_kept", rotated));
  }
  if hidden > 0 {
    stats
      .notes
      .push(crate::msg!("flatten.hidden_kept", hidden));
  }
  let had_acroform = doc.catalog().is_ok_and(|c| c.has(b"AcroForm"));
  let remaining_widgets = count_remaining_widgets(doc, &pages);
  if remaining_widgets == 0 {
    catalog_remove(doc, b"AcroForm");
  } else if had_acroform {
    prune_baked_acroform_fields(doc, &all_done);
    stats
      .notes
      .push(crate::msg!("flatten.acroform_kept", remaining_widgets));
  }
  flattened
}

#[cfg(test)]
mod tests {
  use super::*;
  use lopdf::dictionary;

  fn sample_doc(extra_widget_without_ap: bool) -> (Document, ObjectId, ObjectId) {
    let mut doc = Document::new();
    let ap = dictionary! {
      "Subtype" => "Form",
      "BBox" => vec![0.into(), 0.into(), 100_000.into(), 20.into()],
    };
    let ap_id = doc.add_object(Stream::new(ap, b"0 0 100 20 re f".to_vec()));
    let w1 = doc.add_object(dictionary! {
      "Subtype" => "Widget",
      "Rect" => vec![50.into(), 700.into(), 75.into(), 720.into()],
      "AP" => dictionary! { "N" => ap_id },
    });
    let mut annots = vec![Object::Reference(w1)];
    let mut fields = vec![Object::Reference(w1)];
    if extra_widget_without_ap {
      let w2 = doc.add_object(dictionary! {
        "Subtype" => "Widget",
        "FT" => "Tx",
        "V" => Object::string_literal("kept value"),
        "Rect" => vec![50.into(), 650.into(), 150.into(), 670.into()],
      });
      annots.push(Object::Reference(w2));
      fields.push(Object::Reference(w2));
    }
    let content_id = doc.add_object(Stream::new(Dictionary::new(), b"BT ET".to_vec()));
    let page_id = doc.add_object(dictionary! {
      "Type" => "Page",
      "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
      "Contents" => content_id,
      "Annots" => annots,
    });
    let pages_id = doc.add_object(dictionary! {
      "Type" => "Pages",
      "Kids" => vec![Object::Reference(page_id)],
      "Count" => 1,
    });
    let catalog_id = doc.add_object(dictionary! {
      "Type" => "Catalog",
      "Pages" => pages_id,
      "AcroForm" => dictionary! { "Fields" => fields },
    });
    doc.trailer.set("Root", Object::Reference(catalog_id));
    (doc, page_id, w1)
  }

  #[test]
  fn flatten_bakes_small_scale_and_drops_acroform_when_complete() {
    let (mut doc, page_id, _) = sample_doc(false);
    let mut stats = Stats::default();
    assert_eq!(flatten_forms(&mut doc, &mut stats), 1);
    let page = doc.objects.get(&page_id).and_then(dict_of).unwrap();
    assert!(page.get(b"Annots").is_err());
    let contents = get(&doc, page, b"Contents").unwrap().as_array().unwrap();
    let added = contents[1].as_reference().unwrap();
    let code = String::from_utf8_lossy(
      &doc
        .objects
        .get(&added)
        .unwrap()
        .as_stream()
        .unwrap()
        .content,
    );
    // 25 / 100_000 = 0.00025 must not collapse to 0.
    assert_eq!(code, "q 0.00025 0 0 1 50 700 cm /GyuttoFlat1 Do Q\n");
    assert!(doc.catalog().unwrap().get(b"AcroForm").is_err());
  }

  #[test]
  fn flatten_preserves_acroform_when_unbaked_widget_remains() {
    let (mut doc, page_id, baked_id) = sample_doc(true);
    let mut stats = Stats::default();
    assert_eq!(flatten_forms(&mut doc, &mut stats), 1);
    let page = doc.objects.get(&page_id).and_then(dict_of).unwrap();
    assert_eq!(page.get(b"Annots").unwrap().as_array().unwrap().len(), 1);
    let acro = doc
      .catalog()
      .unwrap()
      .get(b"AcroForm")
      .unwrap()
      .as_dict()
      .unwrap();
    let fields = acro.get(b"Fields").unwrap().as_array().unwrap();
    assert_eq!(fields.len(), 1);
    assert_ne!(fields[0].as_reference().unwrap(), baked_id);
    assert!(
      stats
        .notes
        .iter()
        .any(|n| n.contains("kept the AcroForm"))
    );
  }
}
