use crate::*;

// ---------- Stream recompression ----------

pub(crate) fn brotli_compress(plain: &[u8]) -> Vec<u8> {
  let mut out = Vec::new();
  let params = brotli::enc::BrotliEncoderParams {
    quality: 9,
    ..Default::default()
  };
  let _ = brotli::BrotliCompress(&mut &plain[..], &mut out, &params);
  out
}

/// Total time budget for zopfli across one document. Past this, remaining
/// streams fall back to ordinary Flate so a large file cannot run unbounded.
const ZOPFLI_BUDGET_SECS: u64 = 120;

pub(crate) fn zopfli_compress(plain: &[u8]) -> Vec<u8> {
  let mut out = Vec::new();
  let options = zopfli::Options::default();
  if zopfli::compress(options, zopfli::Format::Zlib, plain, &mut out).is_err() {
    return flate(plain);
  }
  out
}

pub(crate) fn recompress_streams(
  doc: &mut Document,
  stats: &mut Stats,
  use_brotli: bool,
  use_zopfli: bool,
  keep_metadata_plain: bool,
) {
  let zopfli_start = std::time::Instant::now();
  let mut zopfli_skipped = 0usize;
  let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
  let mut skipped_large = 0usize;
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
    // Under PDF/A, the XMP metadata stream must not be compressed
    if keep_metadata_plain && typ == Some(b"Metadata") {
      continue;
    }
    let filters = filter_names(&stream);
    if !decodable(&filters) {
      continue; // leave DCT/JPX/JBIG2/CCITT as-is
    }
    let plain = match decompress_stream_limited(&stream, MAX_STREAM_DECOMPRESSED_BYTES) {
      Ok(v) => v,
      Err(e) => {
        if e.contains("上限") || e.contains("limit") {
          skipped_large += 1;
        }
        continue;
      }
    };
    if plain.is_empty() {
      continue;
    }
    let (compressed, filter): (Vec<u8>, &[u8]) = if use_brotli {
      (brotli_compress(&plain), b"BrotliDecode")
    } else if use_zopfli && zopfli_start.elapsed().as_secs() < ZOPFLI_BUDGET_SECS {
      let z = zopfli_compress(&plain);
      let f = flate(&plain);
      (if z.len() < f.len() { z } else { f }, b"FlateDecode")
    } else {
      if use_zopfli {
        zopfli_skipped += 1;
      }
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
  if zopfli_skipped > 0 {
    stats
      .notes
      .push(crate::msg!("streams.zopfli_budget", zopfli_skipped));
  }
  if skipped_large > 0 {
    stats
      .notes
      .push(crate::msg!("streams.skipped_large", skipped_large));
  }
}

// ---------- Xref stream compression ----------

/// Recompress the trailing xref stream (uncompressed) with Flate + PNG predictor.
/// If the shape is not as expected, return None and use the original bytes.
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
  // The dictionary is before the stream keyword
  let stream_kw = find(tail, b"stream")?;
  let dict = &tail[..stream_kw];
  if find(dict, b"/Type/XRef").is_none() && find(dict, b"/Type /XRef").is_none() {
    return None;
  }
  if find(dict, b"/Filter").is_some() {
    return None; // already compressed
  }
  let length = parse_dict_int(dict, b"/Length")? as usize;
  // Get the bytes per row from /W [a b c]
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
  // PNG predictor (Up): make each row the difference from the previous row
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
  // Rewrite the dictionary: replace /Length and add /Filter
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

/// Add the DeveloperExtensions declaration for the BrotliDecode extension
/// (EXTN-BROTLI-1) to the catalog.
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

// ---------- Common helpers ----------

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

/// Return a dictionary value with references resolved.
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

/// Whether the filters are only ones lopdf can decode.
pub(crate) fn decodable(filters: &[Vec<u8>]) -> bool {
  filters.iter().all(|f| {
    matches!(
      f.as_slice(),
      b"FlateDecode" | b"LZWDecode" | b"ASCII85Decode" | b"ASCIIHexDecode" | b"RunLengthDecode"
    )
  })
}

// ---------- Metadata removal ----------

// ---------- Content context collection ----------

/// One content stream and its resource dictionary.
pub(crate) struct Context {
  pub(crate) stream_id: ObjectId,
  pub(crate) resources: Option<Dictionary>,
  /// If part of a page's content array, that page ID.
  /// Operators can be split across the array, so this carries state over.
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
  // Form XObjects / tiling patterns (including annotation appearance streams)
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
  // CharProcs of Type3 fonts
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
  let data = decompress_stream_limited(stream, MAX_STREAM_DECOMPRESSED_BYTES).ok()?;
  Content::decode_strict(&data).ok().map(|c| c.operations)
}

/// Expand a resource dictionary category (Font / XObject / ColorSpace) into name-to-object pairs.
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

#[cfg(test)]
mod tests {
  use super::*;
  use std::io::Read as _;

  #[test]
  fn zopfli_output_is_valid_zlib_and_not_larger_than_flate() {
    let plain = b"hello hello hello hello hello hello hello hello".repeat(20);
    let z = zopfli_compress(&plain);
    assert!(z.len() <= flate(&plain).len());
    let mut dec = flate2::read::ZlibDecoder::new(&z[..]);
    let mut back = Vec::new();
    dec.read_to_end(&mut back).unwrap();
    assert_eq!(back, plain);
  }
}
