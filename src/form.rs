use crate::*;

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

  let mut da_strings: Vec<Vec<u8>> = Vec::new();
  if let Some(a) = acroform
    && let Some(da) = get(doc, a, b"DA").and_then(|o| o.as_str().ok())
  {
    da_strings.push(da.to_vec());
  }
  for obj in doc.objects.values() {
    let Some(d) = dict_of(obj) else { continue };
    let is_annot = get_name(doc, d, b"Type") == Some(b"Annot".as_slice());
    let is_field = d.has(b"FT");
    if (is_annot || is_field)
      && let Some(da) = get(doc, d, b"DA").and_then(|o| o.as_str().ok())
    {
      da_strings.push(da.to_vec());
    }
    // フィールドの既存値の文字も残す (フォントは DA 側で決まるため、
    // ここでは全フォームフォントへ足す)
    if is_field && let Some(value) = get(doc, d, b"V").and_then(|o| o.as_str().ok()) {
      for codes in result.values_mut() {
        codes.extend(value.iter().copied());
      }
    }
  }
  for da in &da_strings {
    let Some(name) = da_font(da) else { continue };
    let Some(&font_id) = dr_fonts.get(&name) else {
      return Err("フォームのDAが参照するフォントを特定できないためサブセット化を見送った".into());
    };
    result.entry(font_id).or_default().extend(0x20u8..=0x7E);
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
    let Ok(data) = stream.decompressed_content() else {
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
