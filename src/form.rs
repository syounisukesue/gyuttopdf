use crate::*;

// Microsoft Print To PDF などは DescendantFonts と FontDescriptor を
// 直接辞書で書く。後段は間接オブジェクト前提なので、ここで昇格させる。
pub(crate) fn promote_direct_font_dicts(doc: &mut Document) {
  let font_ids: Vec<ObjectId> = doc
    .objects
    .iter()
    .filter(|(_, o)| {
      dict_of(o).is_some_and(|d| get_name(doc, d, b"Subtype") == Some(b"Type0".as_slice()))
    })
    .map(|(id, _)| *id)
    .collect();
  for font_id in font_ids {
    let direct = match doc.objects.get(&font_id).and_then(dict_of) {
      Some(font) => match get(doc, font, b"DescendantFonts").and_then(|o| o.as_array().ok()) {
        Some(arr) if arr.len() == 1 => match &arr[0] {
          Object::Dictionary(d) => Some(d.clone()),
          _ => None,
        },
        _ => None,
      },
      None => None,
    };
    if let Some(descendant) = direct {
      let descendant_id = doc.add_object(Object::Dictionary(descendant));
      if let Some(font) = doc.objects.get_mut(&font_id).and_then(dict_of_mut) {
        font.set("DescendantFonts", vec![Object::Reference(descendant_id)]);
      }
    }
  }
  let holder_ids: Vec<ObjectId> = doc
    .objects
    .iter()
    .filter(|(_, o)| {
      dict_of(o).is_some_and(|d| matches!(d.get(b"FontDescriptor"), Ok(Object::Dictionary(_))))
    })
    .map(|(id, _)| *id)
    .collect();
  for holder_id in holder_ids {
    let direct = match doc.objects.get(&holder_id).and_then(dict_of) {
      Some(d) => match d.get(b"FontDescriptor") {
        Ok(Object::Dictionary(desc)) => Some(desc.clone()),
        _ => None,
      },
      None => None,
    };
    if let Some(descriptor) = direct {
      let descriptor_id = doc.add_object(Object::Dictionary(descriptor));
      if let Some(d) = doc.objects.get_mut(&holder_id).and_then(dict_of_mut) {
        d.set("FontDescriptor", Object::Reference(descriptor_id));
      }
    }
  }
}

/// AcroForm / 注釈の DA が使うフォントと、残すべきコードを集める。
/// DA のフォントには ASCII 印字可能範囲を、フィールド値の文字も残す。
pub(crate) fn collect_form_fonts(
  doc: &Document,
) -> Result<HashMap<ObjectId, BTreeSet<u8>>, String> {
  let mut result: HashMap<ObjectId, BTreeSet<u8>> = HashMap::new();
  let catalog = doc.catalog().map_err(|_| "カタログが読めない")?;
  let acroform = get(doc, catalog, b"AcroForm").and_then(dict_of);
  let dr_fonts: HashMap<Vec<u8>, ObjectId> = acroform
    .and_then(|a| get(doc, a, b"DR"))
    .and_then(dict_of)
    .map(|dr| {
      resource_map(doc, Some(dr), b"Font")
        .into_iter()
        .filter_map(|(name, v)| v.as_reference().ok().map(|id| (name, id)))
        .collect()
    })
    .unwrap_or_default();

  // DA 文字列 "/F1 12 Tf ..." からフォント名を拾う
  let da_font = |da: &[u8]| -> Option<Vec<u8>> {
    let text = String::from_utf8_lossy(da);
    let mut prev: Option<&str> = None;
    for token in text.split_whitespace() {
      if token == "Tf" {
        // 2つ前のトークンがフォント名
        return prev.map(|t| t.trim_start_matches('/').as_bytes().to_vec());
      }
      if token.starts_with('/') {
        prev = Some(token);
      }
    }
    None
  };

  let mut all_dr_fonts = dr_fonts;
  let mut da_strings: Vec<Vec<u8>> = Vec::new();
  let mut field_values: Vec<Vec<u8>> = Vec::new();
  if let Some(a) = acroform
    && let Some(da) = get(doc, a, b"DA").and_then(|o| o.as_str().ok())
  {
    da_strings.push(da.to_vec());
  }
  for obj in doc.objects.values() {
    let Some(d) = dict_of(obj) else { continue };
    let is_annot = get_name(doc, d, b"Type") == Some(b"Annot".as_slice())
      || get_name(doc, d, b"Subtype") == Some(b"Widget".as_slice());
    let is_field = d.has(b"FT");
    if is_annot || is_field {
      if let Some(dr) = get(doc, d, b"DR").and_then(dict_of) {
        for (name, v) in resource_map(doc, Some(dr), b"Font") {
          if let Ok(id) = v.as_reference() {
            all_dr_fonts.entry(name).or_insert(id);
          }
        }
      }
      if let Some(da) = get(doc, d, b"DA").and_then(|o| o.as_str().ok()) {
        da_strings.push(da.to_vec());
      }
    }
    if is_field && let Some(value) = get(doc, d, b"V").and_then(|o| o.as_str().ok()) {
      field_values.push(value.to_vec());
    }
  }
  for da in &da_strings {
    let Some(name) = da_font(da) else { continue };
    let Some(&font_id) = all_dr_fonts.get(&name) else {
      return Err("フォームのDAが参照するフォントを特定できないためサブセット化を見送った".into());
    };
    result.entry(font_id).or_default().extend(0x20u8..=0x7E);
  }
  // DA フォントが確定した後に既存入力値のバイト列を全フォームフォントへ足す
  for value in &field_values {
    for codes in result.values_mut() {
      codes.extend(value.iter().copied());
    }
  }
  Ok(result)
}

/// サブセット化しなかったフォントも含め、FontFile2 のヒンティングを落とす。
pub(crate) fn strip_hinting_all(doc: &mut Document, stats: &mut Stats) {
  let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
  for id in ids {
    let Some(stream) = doc.objects.get(&id).and_then(|o| o.as_stream().ok()) else {
      continue;
    };
    if !stream.dict.has(b"Length1") {
      continue;
    }
    let Ok(data) = stream.decompressed_content_with_limit(MAX_STREAM_DECOMPRESSED_BYTES) else {
      continue;
    };
    let Some(stripped) = strip_hinting(&data) else {
      continue;
    };
    if flate(&stripped).len() >= flate(&data).len() {
      continue;
    }
    let saved = flate(&data).len() as i64 - flate(&stripped).len() as i64;
    if let Some(s) = doc
      .objects
      .get_mut(&id)
      .and_then(|o| o.as_stream_mut().ok())
    {
      let len = stripped.len();
      s.set_plain_content(stripped);
      s.dict.set("Length1", len as i64);
      stats.font_bytes_saved += saved;
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use lopdf::dictionary;

  #[test]
  fn collect_form_fonts_includes_field_values_and_subset_fonts_protects_by_default() {
    let mut doc = Document::with_version("1.7");
    let font_id = doc.add_object(dictionary! {
      "Type" => "Font",
      "Subtype" => "Type1",
      "BaseFont" => "Helvetica",
    });
    let _field_id = doc.add_object(dictionary! {
      "FT" => "Tx",
      "DA" => Object::string_literal("/F1 12 Tf 0 g"),
      "V" => Object::String(vec![0x82, 0xA0], lopdf::StringFormat::Literal),
    });
    let pages_id = doc.add_object(dictionary! {
      "Type" => "Pages",
      "Kids" => Vec::<Object>::new(),
      "Count" => 0,
    });
    let catalog_id = doc.add_object(dictionary! {
      "Type" => "Catalog",
      "Pages" => pages_id,
      "AcroForm" => dictionary! {
        "DR" => dictionary! { "Font" => dictionary! { "F1" => font_id } },
      },
    });
    doc.trailer.set("Root", Object::Reference(catalog_id));

    let collected = collect_form_fonts(&doc).unwrap();
    let codes = collected.get(&font_id).unwrap();
    assert!(codes.contains(&b'A') && codes.contains(&0x82) && codes.contains(&0xA0));

    let mut stats = Stats::default();
    let mut opts = cli::default_opts();
    subset_fonts(&mut doc, &[], &opts, &mut stats);
    assert!(
      stats
        .notes
        .iter()
        .any(|n| n.contains("記入フォーム用フォント1件をサブセット化の対象から外した"))
    );

    let mut stats_sub = Stats::default();
    opts.subset_form_fonts = true;
    subset_fonts(&mut doc, &[], &opts, &mut stats_sub);
    assert!(
      stats_sub
        .notes
        .iter()
        .any(|n| n.contains("フォーム用フォントはASCII範囲と既存の入力値だけ残した"))
    );
  }
}
