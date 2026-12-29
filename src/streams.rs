use crate::*;

// ---------- ストリームの再圧縮 ----------

pub(crate) fn brotli_compress(plain: &[u8]) -> Vec<u8> {
  let mut out = Vec::new();
  let params = brotli::enc::BrotliEncoderParams {
    quality: 9,
    ..Default::default()
  };
  let _ = brotli::BrotliCompress(&mut &plain[..], &mut out, &params);
  out
}

pub(crate) fn recompress_streams(
  doc: &mut Document,
  stats: &mut Stats,
  use_brotli: bool,
  keep_metadata_plain: bool,
) {
  let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
  for id in ids {
    let Some(stream) = doc
      .objects
      .get(&id)
      .and_then(|o| o.as_stream().ok())
      .cloned()
    else {
      continue;
    };
    let typ = get_name(doc, &stream.dict, b"Type");
    if matches!(typ, Some(b"XRef") | Some(b"ObjStm")) {
      continue;
    }
    // PDF/A では XMP メタデータストリームを圧縮できない
    if keep_metadata_plain && typ == Some(b"Metadata") {
      continue;
    }
    let filters = filter_names(&stream);
    if !decodable(&filters) {
      continue; // DCT/JPX/JBIG2/CCITT はそのまま
    }
    let Ok(plain) = stream.decompressed_content() else {
      continue;
    };
    if plain.is_empty() {
      continue;
    }
    let (compressed, filter): (Vec<u8>, &[u8]) = if use_brotli {
      (brotli_compress(&plain), b"BrotliDecode")
    } else {
      (flate(&plain), b"FlateDecode")
    };
    if compressed.len() + 19 < stream.content.len() {
      if let Some(s) = doc
        .objects
        .get_mut(&id)
        .and_then(|o| o.as_stream_mut().ok())
      {
        s.dict.remove(b"DecodeParms");
        s.dict.set("Filter", Object::Name(filter.to_vec()));
        s.set_content(compressed);
        stats.streams_recompressed += 1;
      }
    } else if !filters.is_empty()
      && plain.len() < stream.content.len()
      && let Some(s) = doc
        .objects
        .get_mut(&id)
        .and_then(|o| o.as_stream_mut().ok())
    {
      s.set_plain_content(plain);
      stats.streams_recompressed += 1;
    }
  }
}

// ---------- xref ストリームの圧縮 ----------

/// 末尾の xref ストリーム (無圧縮) を Flate + PNG予測子で圧縮し直す。
/// 形が想定と違う場合は None を返し、元のバイト列を使う。
pub(crate) fn compress_xref_stream(bytes: &[u8]) -> Option<Vec<u8>> {
  let startxref_pos = rfind(bytes, b"startxref")?;
  let offset: usize = std::str::from_utf8(&bytes[startxref_pos + 9..])
    .ok()?
    .trim()
    .lines()
    .next()?
    .trim()
    .parse()
    .ok()?;
  if offset >= startxref_pos {
    return None;
  }
  let tail = &bytes[offset..startxref_pos];
  // 辞書は stream キーワードの前にある
  let stream_kw = find(tail, b"stream")?;
  let dict = &tail[..stream_kw];
  if find(dict, b"/Type/XRef").is_none() && find(dict, b"/Type /XRef").is_none() {
    return None;
  }
  if find(dict, b"/Filter").is_some() {
    return None; // 既に圧縮されている
  }
  let length = parse_dict_int(dict, b"/Length")? as usize;
  // /W [a b c] から1行のバイト数を得る
  let w_pos = find(dict, b"/W")?;
  let w_open = find(&dict[w_pos..], b"[")? + w_pos;
  let w_close = find(&dict[w_open..], b"]")? + w_open;
  let columns: usize = std::str::from_utf8(&dict[w_open + 1..w_close])
    .ok()?
    .split_whitespace()
    .filter_map(|t| t.parse::<usize>().ok())
    .sum();
  if columns == 0 {
    return None;
  }
  let mut data_start = stream_kw + 6;
  if tail[data_start..].starts_with(b"\r\n") {
    data_start += 2;
  } else if tail[data_start..].starts_with(b"\n") {
    data_start += 1;
  } else {
    return None;
  }
  let data = tail.get(data_start..data_start + length)?;
  if data.len() % columns != 0 {
    return None;
  }
  // PNG予測子 (Up): 各行を前の行との差分にする
  let mut predicted = Vec::with_capacity(data.len() + data.len() / columns);
  let mut prev = vec![0u8; columns];
  for row in data.chunks_exact(columns) {
    predicted.push(2u8);
    for (i, &b) in row.iter().enumerate() {
      predicted.push(b.wrapping_sub(prev[i]));
    }
    prev.copy_from_slice(row);
  }
  let compressed = flate(&predicted);
  if compressed.len() + 64 >= length {
    return None;
  }
  // 辞書を書き換える: /Length の差し替えと /Filter の追加
  let mut new_dict = dict.to_vec();
  let len_pos = find(&new_dict, b"/Length")?;
  let mut num_start = len_pos + 7;
  while num_start < new_dict.len() && new_dict[num_start] == b' ' {
    num_start += 1;
  }
  let mut num_end = num_start;
  while num_end < new_dict.len() && new_dict[num_end].is_ascii_digit() {
    num_end += 1;
  }
  let new_length = compressed.len().to_string();
  new_dict.splice(num_start..num_end, new_length.bytes());
  let close = rfind(&new_dict, b">>")?;
  let extra = format!("/Filter/FlateDecode/DecodeParms<</Predictor 12/Columns {columns}>>");
  new_dict.splice(close..close, extra.bytes());

  let mut out = Vec::with_capacity(bytes.len() - length + compressed.len());
  out.extend_from_slice(&bytes[..offset]);
  out.extend_from_slice(&new_dict);
  out.extend_from_slice(b"stream\n");
  out.extend_from_slice(&compressed);
  out.extend_from_slice(b"\nendstream \nendobj\n\nstartxref\n");
  out.extend_from_slice(offset.to_string().as_bytes());
  out.extend_from_slice(b"\n%%EOF");
  Some(out)
}

pub(crate) fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
  haystack.windows(needle.len()).position(|w| w == needle)
}

pub(crate) fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
  haystack.windows(needle.len()).rposition(|w| w == needle)
}

pub(crate) fn parse_dict_int(dict: &[u8], key: &[u8]) -> Option<i64> {
  let pos = find(dict, key)? + key.len();
  let rest = std::str::from_utf8(&dict[pos..]).ok()?.trim_start();
  let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
  digits.parse().ok()
}

/// 色設定演算子と矩形短縮の差を除いて、2つの演算子列が同じかどうか。
pub(crate) fn operations_equivalent(a: &[Operation], b: &[Operation]) -> bool {
  let ca = canonical_operations(a);
  let cb = canonical_operations(b);
  ca.len() == cb.len()
    && ca.iter().zip(cb.iter()).all(|(x, y)| {
      x.operator == y.operator
        && x.operands.len() == y.operands.len()
        && x
          .operands
          .iter()
          .zip(y.operands.iter())
          .all(|(p, q)| objects_equivalent(p, q))
    })
}

pub(crate) fn canonical_operations(ops: &[Operation]) -> Vec<Operation> {
  const COLOR_OPS: &[&str] = &[
    "cs", "CS", "sc", "SC", "scn", "SCN", "g", "G", "rg", "RG", "k", "K",
  ];
  let mut out = Vec::new();
  let mut i = 0;
  while i < ops.len() {
    if let Some(rect) = match_rectangle(&ops[i..]) {
      out.push(rect);
      i += 5;
      continue;
    }
    let op = &ops[i];
    i += 1;
    if COLOR_OPS.contains(&op.operator.as_str()) {
      continue;
    }
    out.push(round_operation(op.clone()));
  }
  out
}

pub(crate) fn objects_equivalent(a: &Object, b: &Object) -> bool {
  match (a, b) {
    (Object::Integer(x), Object::Integer(y)) => x == y,
    (Object::Real(x), Object::Real(y)) => (x - y).abs() < 1e-4,
    (Object::Integer(x), Object::Real(y)) | (Object::Real(y), Object::Integer(x)) => {
      (*x as f64 - y).abs() < 1e-4
    }
    (Object::Name(x), Object::Name(y)) => x == y,
    (Object::String(x, _), Object::String(y, _)) => x == y,
    (Object::Boolean(x), Object::Boolean(y)) => x == y,
    (Object::Null, Object::Null) => true,
    (Object::Reference(x), Object::Reference(y)) => x == y,
    (Object::Array(x), Object::Array(y)) => {
      x.len() == y.len()
        && x
          .iter()
          .zip(y.iter())
          .all(|(p, q)| objects_equivalent(p, q))
    }
    (Object::Dictionary(x), Object::Dictionary(y)) => {
      x.len() == y.len()
        && x
          .iter()
          .all(|(k, v)| y.get(k).map(|w| objects_equivalent(v, w)).unwrap_or(false))
    }
    _ => false,
  }
}

/// BrotliDecode 拡張 (EXTN-BROTLI-1) の DeveloperExtensions 宣言をカタログへ足す。
pub(crate) fn add_brotli_extension(doc: &mut Document) {
  let Ok(catalog_id) = doc.trailer.get(b"Root").and_then(|o| o.as_reference()) else {
    return;
  };
  let mut ext = Dictionary::new();
  ext.set("Type", Object::Name(b"DeveloperExtensions".to_vec()));
  ext.set("BaseVersion", Object::Name(b"2.0".to_vec()));
  ext.set("ExtensionLevel", Object::Integer(1));
  ext.set(
    "ExtensionRevision",
    Object::String(b"2026".to_vec(), lopdf::StringFormat::Literal),
  );
  ext.set(
    "URL",
    Object::String(
      b"https://pdfa.org/resource/extension-brotli".to_vec(),
      lopdf::StringFormat::Literal,
    ),
  );
  let mut extensions = Dictionary::new();
  extensions.set("BROTLI", Object::Dictionary(ext));
  if let Some(catalog) = doc
    .objects
    .get_mut(&catalog_id)
    .and_then(|o| o.as_dict_mut().ok())
  {
    catalog.set("Extensions", Object::Dictionary(extensions));
  }
}

// ---------- 共通ヘルパー ----------

pub(crate) fn deref<'a>(
  doc: &'a Document,
  obj: &'a Object,
) -> Option<(Option<ObjectId>, &'a Object)> {
  doc.dereference(obj).ok()
}

pub(crate) fn dict_of(obj: &Object) -> Option<&Dictionary> {
  match obj {
    Object::Dictionary(d) => Some(d),
    Object::Stream(s) => Some(&s.dict),
    _ => None,
  }
}

pub(crate) fn dict_of_mut(obj: &mut Object) -> Option<&mut Dictionary> {
  match obj {
    Object::Dictionary(d) => Some(d),
    Object::Stream(s) => Some(&mut s.dict),
    _ => None,
  }
}

/// 辞書の値を参照解決して返す。
pub(crate) fn get<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
  let v = dict.get(key).ok()?;
  deref(doc, v).map(|(_, o)| o)
}

pub(crate) fn get_name<'a>(
  doc: &'a Document,
  dict: &'a Dictionary,
  key: &[u8],
) -> Option<&'a [u8]> {
  get(doc, dict, key)?.as_name().ok()
}

pub(crate) fn get_i64(doc: &Document, dict: &Dictionary, key: &[u8]) -> Option<i64> {
  get(doc, dict, key)?.as_i64().ok()
}

pub(crate) fn get_numbers(
  doc: &Document,
  dict: &Dictionary,
  key: &[u8],
  len: usize,
) -> Option<Vec<f64>> {
  let arr = get(doc, dict, key)?.as_array().ok()?;
  if arr.len() != len {
    return None;
  }
  arr
    .iter()
    .map(|o| deref(doc, o).and_then(|(_, v)| v.as_float_f64().ok()))
    .collect()
}

pub(crate) fn flate(data: &[u8]) -> Vec<u8> {
  let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
  let _ = enc.write_all(data);
  enc.finish().unwrap_or_default()
}

pub(crate) fn filter_names(stream: &Stream) -> Vec<Vec<u8>> {
  match stream.filters() {
    Ok(fs) => fs.iter().map(|f| normalize_filter(f)).collect(),
    Err(_) => Vec::new(),
  }
}

pub(crate) fn normalize_filter(f: &[u8]) -> Vec<u8> {
  match f {
    b"Fl" => b"FlateDecode".to_vec(),
    b"DCT" => b"DCTDecode".to_vec(),
    b"A85" => b"ASCII85Decode".to_vec(),
    b"AHx" => b"ASCIIHexDecode".to_vec(),
    b"LZW" => b"LZWDecode".to_vec(),
    b"RL" => b"RunLengthDecode".to_vec(),
    b"CCF" => b"CCITTFaxDecode".to_vec(),
    other => other.to_vec(),
  }
}

/// lopdfが解けるフィルタだけかどうか。
pub(crate) fn decodable(filters: &[Vec<u8>]) -> bool {
  filters.iter().all(|f| {
    matches!(
      f.as_slice(),
      b"FlateDecode" | b"LZWDecode" | b"ASCII85Decode" | b"ASCIIHexDecode" | b"RunLengthDecode"
    )
  })
}

// ---------- メタデータ除去 ----------

// ---------- コンテンツ文脈の収集 ----------

/// 1つのコンテンツストリームと、その資源辞書。
pub(crate) struct Context {
  pub(crate) stream_id: ObjectId,
  pub(crate) resources: Option<Dictionary>,
  /// ページのコンテンツ配列の一部なら、そのページID。
  /// 配列の途中で演算子が分割されることがあるため、状態の引継ぎに使う。
  pub(crate) page: Option<ObjectId>,
}

pub(crate) fn page_resources(doc: &Document, page_id: ObjectId) -> Option<Dictionary> {
  let mut cur = Some(page_id);
  let mut guard = 0;
  while let Some(id) = cur {
    guard += 1;
    if guard > 32 {
      break;
    }
    let dict = doc.objects.get(&id).and_then(dict_of)?;
    if let Some(res) = get(doc, dict, b"Resources")
      && let Some(d) = dict_of(res)
    {
      return Some(d.clone());
    }
    cur = dict.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
  }
  None
}

pub(crate) fn collect_contexts(doc: &Document) -> Vec<Context> {
  let mut contexts = Vec::new();
  for (_, page_id) in doc.get_pages() {
    let resources = page_resources(doc, page_id);
    for sid in doc.get_page_contents(page_id) {
      contexts.push(Context {
        stream_id: sid,
        resources: resources.clone(),
        page: Some(page_id),
      });
    }
  }
  // Form XObject / タイリングパターン (注釈の外観ストリームを含む)
  for (id, obj) in &doc.objects {
    let Object::Stream(s) = obj else { continue };
    let subtype = s.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok());
    let typ = s.dict.get(b"Type").ok().and_then(|o| o.as_name().ok());
    if subtype == Some(b"Form".as_slice()) || typ == Some(b"Pattern".as_slice()) {
      let resources = get(doc, &s.dict, b"Resources").and_then(dict_of).cloned();
      contexts.push(Context {
        stream_id: *id,
        resources,
        page: None,
      });
    }
  }
  // Type3 フォントの CharProcs
  for obj in doc.objects.values() {
    let Some(d) = dict_of(obj) else { continue };
    if get_name(doc, d, b"Subtype") != Some(b"Type3".as_slice()) {
      continue;
    }
    let resources = get(doc, d, b"Resources").and_then(dict_of).cloned();
    if let Some(charprocs) = get(doc, d, b"CharProcs").and_then(dict_of) {
      for (_, v) in charprocs.iter() {
        if let Ok(sid) = v.as_reference() {
          contexts.push(Context {
            stream_id: sid,
            resources: resources.clone(),
            page: None,
          });
        }
      }
    }
  }
  contexts
}

pub(crate) fn parse_content(doc: &Document, stream_id: ObjectId) -> Option<Vec<Operation>> {
  let stream = doc.objects.get(&stream_id)?.as_stream().ok()?;
  if !decodable(&filter_names(stream)) {
    return None;
  }
  let data = stream.decompressed_content().ok()?;
  Content::decode_strict(&data).ok().map(|c| c.operations)
}

/// 資源辞書のカテゴリ (Font / XObject / ColorSpace) を名前→オブジェクトに展開する。
pub(crate) fn resource_map<'a>(
  doc: &'a Document,
  resources: Option<&'a Dictionary>,
  category: &[u8],
) -> HashMap<Vec<u8>, &'a Object> {
  let mut map = HashMap::new();
  if let Some(res) = resources
    && let Some(cat) = get(doc, res, category).and_then(dict_of)
  {
    for (name, v) in cat.iter() {
      map.insert(name.clone(), v);
    }
  }
  map
}
