use crate::*;

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

// Document cleanup: removing auxiliary information, merging identical
// objects, and compacting width arrays and ToUnicode.

/// Drop auxiliary information that does not affect rendering, such as authoring tools' private data.
pub(crate) fn strip_auxiliary(doc: &mut Document) -> usize {
  let mut removed = 0;
  for obj in doc.objects.values_mut() {
    if let Some(d) = dict_of_mut(obj) {
      // PieceInfo is private editing data (Illustrator and the like) and can be large.
      if d.remove(b"PieceInfo").is_some() {
        removed += 1;
      }
    }
  }
  if let Ok(catalog) = doc.catalog_mut() {
    for key in [b"LastModified".as_slice(), b"ViewerPreferences"] {
      if catalog.remove(key).is_some() {
        removed += 1;
      }
    }
  }
  removed
}

fn object_key(obj: &Object) -> Option<u64> {
  let mut hasher = DefaultHasher::new();
  match obj {
    Object::Stream(s) => {
      // Streams are judged identical by dictionary (except Length) and raw data.
      0u8.hash(&mut hasher);
      let mut dict = s.dict.clone();
      dict.remove(b"Length");
      format!("{dict:?}").hash(&mut hasher);
      s.content.hash(&mut hasher);
    }
    Object::Dictionary(d) => {
      1u8.hash(&mut hasher);
      format!("{d:?}").hash(&mut hasher);
    }
    _ => return None,
  }
  Some(hasher.finish())
}

fn objects_same_for_dedup(a: &Object, b: &Object) -> bool {
  match (a, b) {
    (Object::Stream(sa), Object::Stream(sb)) => {
      if sa.content != sb.content {
        return false;
      }
      let (mut da, mut db) = (sa.dict.clone(), sb.dict.clone());
      da.remove(b"Length");
      db.remove(b"Length");
      format!("{da:?}") == format!("{db:?}")
    }
    (Object::Dictionary(da), Object::Dictionary(db)) => format!("{da:?}") == format!("{db:?}"),
    _ => false,
  }
}

/// Merge objects with identical content into one. Returns the number merged.
pub(crate) fn dedup_objects(doc: &mut Document) -> usize {
  // Do not merge objects whose identity itself carries meaning.
  const EXCLUDED_TYPES: &[&[u8]] = &[
    b"Page",
    b"Pages",
    b"Catalog",
    b"Annot",
    b"StructElem",
    b"StructTreeRoot",
    b"Outlines",
    b"AcroForm",
    b"ObjStm",
    b"XRef",
  ];
  let mut by_key: HashMap<u64, Vec<ObjectId>> = HashMap::new();
  let mut replace: HashMap<ObjectId, ObjectId> = HashMap::new();
  let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
  for id in ids {
    let Some(obj) = doc.objects.get(&id) else {
      continue;
    };
    if let Some(d) = dict_of(obj)
      && let Some(t) = d.get(b"Type").ok().and_then(|o| o.as_name().ok())
      && EXCLUDED_TYPES.contains(&t)
    {
      continue;
    }
    let Some(key) = object_key(obj) else { continue };
    let bucket = by_key.entry(key).or_default();
    let matched = bucket.iter().copied().find(|cand| {
      doc
        .objects
        .get(cand)
        .is_some_and(|existing| objects_same_for_dedup(obj, existing))
    });
    match matched {
      Some(keep) => {
        replace.insert(id, keep);
      }
      None => bucket.push(id),
    }
  }
  if replace.is_empty() {
    return 0;
  }
  fn rewrite(obj: &mut Object, replace: &HashMap<ObjectId, ObjectId>, depth: usize) {
    if depth > 16 {
      return;
    }
    match obj {
      Object::Reference(id) => {
        if let Some(keep) = replace.get(id) {
          *id = *keep;
        }
      }
      Object::Dictionary(d) => {
        for (_, v) in d.iter_mut() {
          rewrite(v, replace, depth + 1);
        }
      }
      Object::Stream(s) => {
        let keys: Vec<Vec<u8>> = s.dict.iter().map(|(k, _)| k.clone()).collect();
        for k in keys {
          if let Ok(v) = s.dict.get_mut(&k) {
            rewrite(v, replace, depth + 1);
          }
        }
      }
      Object::Array(a) => {
        for v in a.iter_mut() {
          rewrite(v, replace, depth + 1);
        }
      }
      _ => {}
    }
  }
  for obj in doc.objects.values_mut() {
    rewrite(obj, &replace, 0);
  }
  for (_, v) in doc.trailer.iter_mut() {
    rewrite(v, &replace, 0);
  }
  let count = replace.len();
  for id in replace.keys() {
    doc.objects.remove(id);
  }
  count
}

/// Repack a CID font's width array /W using the default width DW and ranges.
pub(crate) fn compact_widths(doc: &mut Document) -> usize {
  let mut changed = 0;
  let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
  for id in ids {
    let Some(dict) = doc.objects.get(&id).and_then(dict_of).cloned() else {
      continue;
    };
    if get_name(doc, &dict, b"Subtype") != Some(b"CIDFontType2".as_slice())
      && get_name(doc, &dict, b"Subtype") != Some(b"CIDFontType0".as_slice())
    {
      continue;
    }
    let Some(w) = get(doc, &dict, b"W")
      .and_then(|o| o.as_array().ok())
      .cloned()
    else {
      continue;
    };
    let mut widths: BTreeMap<i64, f64> = BTreeMap::new();
    let mut i = 0;
    let mut ok = true;
    while i < w.len() {
      let Some(c) = w[i].as_i64().ok() else {
        ok = false;
        break;
      };
      match w.get(i + 1) {
        Some(Object::Array(list)) => {
          for (j, v) in list.iter().enumerate() {
            if let Ok(width) = v.as_float_f64() {
              widths.insert(c + j as i64, width);
            }
          }
          i += 2;
        }
        Some(_) => {
          let (Some(c_last), Some(width)) = (
            w.get(i + 1).and_then(|o| o.as_i64().ok()),
            w.get(i + 2).and_then(|o| o.as_float_f64().ok()),
          ) else {
            ok = false;
            break;
          };
          if c_last - c > 100_000 {
            ok = false;
            break;
          }
          for cid in c..=c_last {
            widths.insert(cid, width);
          }
          i += 3;
        }
        None => {
          ok = false;
          break;
        }
      }
    }
    if !ok || widths.is_empty() {
      continue;
    }
    // DW is left unchanged; otherwise widths of CIDs not listed in W would change.
    let dw = get(doc, &dict, b"DW")
      .and_then(|o| o.as_float_f64().ok())
      .unwrap_or(1000.0);
    let mut new_w: Vec<Object> = Vec::new();
    let entries: Vec<(i64, f64)> = widths
      .into_iter()
      .filter(|(_, width)| *width != dw)
      .collect();
    let mut j = 0;
    while j < entries.len() {
      let (start, width) = entries[j];
      // A run of equal widths becomes the cfirst clast w form.
      let mut end = j;
      while end + 1 < entries.len()
        && entries[end + 1].0 == entries[end].0 + 1
        && entries[end + 1].1 == width
      {
        end += 1;
      }
      if end - j >= 2 {
        new_w.push(Object::Integer(start));
        new_w.push(Object::Integer(entries[end].0));
        new_w.push(Object::Real(width));
        j = end + 1;
      } else {
        // Consecutive CIDs are grouped in the c [w1 w2 ...] form.
        let mut list = vec![Object::Real(width)];
        let mut k = j;
        while k + 1 < entries.len() && entries[k + 1].0 == entries[k].0 + 1 {
          k += 1;
          list.push(Object::Real(entries[k].1));
        }
        new_w.push(Object::Integer(start));
        new_w.push(Object::Array(list));
        j = k + 1;
      }
    }
    let old_len = format!("{w:?}").len();
    let new_len = format!("{new_w:?}").len();
    if new_len >= old_len {
      continue;
    }
    if let Some(d) = doc.objects.get_mut(&id).and_then(dict_of_mut) {
      d.set("DW", Object::Real(dw));
      if new_w.is_empty() {
        d.remove(b"W");
      } else {
        d.set("W", Object::Array(new_w));
      }
      changed += 1;
    }
  }
  changed
}

/// Repack a ToUnicode CMap in bfrange form.
pub(crate) fn compact_tounicode(doc: &mut Document) -> usize {
  let mut changed = 0;
  let ids: Vec<ObjectId> = doc.objects.keys().copied().collect();
  for id in ids {
    let Some(stream) = doc.objects.get(&id).and_then(|o| o.as_stream().ok()) else {
      continue;
    };
    let Ok(data) = stream.decompressed_content_with_limit(MAX_STREAM_DECOMPRESSED_BYTES) else {
      continue;
    };
    if !data.windows(9).any(|w| w == b"begincmap") {
      continue;
    }
    let Some(map) = parse_cmap_entries(&data) else {
      continue;
    };
    if map.len() < 4 {
      continue;
    }
    let rebuilt = build_cmap(&map);
    if rebuilt.len() >= data.len() {
      continue;
    }
    if let Some(s) = doc
      .objects
      .get_mut(&id)
      .and_then(|o| o.as_stream_mut().ok())
    {
      s.set_plain_content(rebuilt);
      changed += 1;
    }
  }
  changed
}

/// Read bfchar and bfrange entries in <XXXX> <YYYY> form (2-byte codes assumed).
fn parse_cmap_entries(data: &[u8]) -> Option<BTreeMap<u16, Vec<u32>>> {
  let text = String::from_utf8_lossy(data);
  let tokens: Vec<&str> = text.split_whitespace().collect();
  let hex = |t: &str| -> Option<Vec<u8>> {
    let inner = t.strip_prefix('<')?.strip_suffix('>')?;
    if inner.len() % 2 != 0 || !inner.chars().all(|c| c.is_ascii_hexdigit()) {
      return None;
    }
    (0..inner.len())
      .step_by(2)
      .map(|i| u8::from_str_radix(&inner[i..i + 2], 16).ok())
      .collect()
  };
  let code = |t: &str| -> Option<u16> {
    let b = hex(t)?;
    if b.len() != 2 {
      return None;
    }
    Some(u16::from_be_bytes([b[0], b[1]]))
  };
  let utf16 = |t: &str| -> Option<Vec<u32>> {
    let b = hex(t)?;
    if b.len() % 2 != 0 {
      return None;
    }
    let units: Vec<u16> = b
      .as_chunks::<2>()
      .0
      .iter()
      .map(|p| u16::from_be_bytes([p[0], p[1]]))
      .collect();
    String::from_utf16(&units)
      .ok()
      .map(|s| s.chars().map(|c| c as u32).collect())
  };
  let mut map = BTreeMap::new();
  let mut mode = "";
  let mut i = 0;
  while i < tokens.len() {
    match tokens[i] {
      "beginbfchar" => mode = "char",
      "beginbfrange" => mode = "range",
      "endbfchar" | "endbfrange" => mode = "",
      t if mode == "char" && t.starts_with('<') => {
        map.insert(code(t)?, utf16(tokens.get(i + 1)?)?);
        i += 1;
      }
      t if mode == "range" && t.starts_with('<') => {
        let lo = code(t)?;
        let hi = code(tokens.get(i + 1)?)?;
        if hi < lo {
          return None;
        }
        let third = tokens.get(i + 2)?;
        if third.starts_with('[') {
          let mut j = i + 2;
          let mut joined = String::new();
          loop {
            joined.push_str(tokens.get(j)?);
            if tokens[j].contains(']') {
              break;
            }
            j += 1;
            if j > i + 2000 {
              return None;
            }
          }
          let inner = joined.trim_start_matches('[').trim_end_matches(']');
          let parts: Vec<&str> = inner.split('>').filter(|s| s.contains('<')).collect();
          if parts.len() != (hi - lo) as usize + 1 {
            return None;
          }
          for (k, part) in parts.iter().enumerate() {
            map.insert(lo + k as u16, utf16(&format!("{}>", part.trim()))?);
          }
          i = j;
        } else {
          let base = utf16(third)?;
          if base.len() != 1 {
            return None;
          }
          for c in lo..=hi {
            map.insert(c, vec![base[0] + (c - lo) as u32]);
          }
          i += 2;
        }
      }
      _ => {}
    }
    i += 1;
  }
  Some(map)
}

fn build_cmap(map: &BTreeMap<u16, Vec<u32>>) -> Vec<u8> {
  let hex_of = |unicode: &[u32]| -> String {
    let mut hex = String::new();
    for cp in unicode {
      if let Some(ch) = char::from_u32(*cp) {
        let mut buf = [0u16; 2];
        for unit in ch.encode_utf16(&mut buf) {
          hex.push_str(&format!("{unit:04X}"));
        }
      }
    }
    hex
  };
  // Ranges where consecutive codes also step Unicode by one become bfrange.
  let entries: Vec<(u16, &Vec<u32>)> = map.iter().map(|(c, u)| (*c, u)).collect();
  let mut ranges: Vec<String> = Vec::new();
  let mut chars: Vec<String> = Vec::new();
  let mut i = 0;
  while i < entries.len() {
    let (start, unicode) = entries[i];
    let mut end = i;
    if unicode.len() == 1 {
      while end + 1 < entries.len()
        && entries[end + 1].0 == entries[end].0 + 1
        && entries[end + 1].1.len() == 1
        && entries[end + 1].1[0] == entries[end].1[0] + 1
      {
        end += 1;
      }
    }
    if end - i >= 2 {
      ranges.push(format!(
        "<{start:04X}> <{:04X}> <{}>",
        entries[end].0,
        hex_of(unicode)
      ));
      i = end + 1;
    } else {
      chars.push(format!("<{start:04X}> <{}>", hex_of(unicode)));
      i += 1;
    }
  }
  let mut s = String::new();
  s.push_str(
    "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
  );
  for chunk in ranges.chunks(100) {
    s.push_str(&format!("{} beginbfrange\n", chunk.len()));
    for line in chunk {
      s.push_str(line);
      s.push('\n');
    }
    s.push_str("endbfrange\n");
  }
  for chunk in chars.chunks(100) {
    s.push_str(&format!("{} beginbfchar\n", chunk.len()));
    for line in chunk {
      s.push_str(line);
      s.push('\n');
    }
    s.push_str("endbfchar\n");
  }
  s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
  s.into_bytes()
}

pub(crate) fn has_signature(doc: &Document) -> bool {
  fn walk(obj: &Object, depth: usize) -> bool {
    if depth > 8 {
      return false;
    }
    match obj {
      Object::Dictionary(d) => d.has(b"ByteRange") || d.iter().any(|(_, v)| walk(v, depth + 1)),
      Object::Stream(s) => {
        s.dict.has(b"ByteRange") || s.dict.iter().any(|(_, v)| walk(v, depth + 1))
      }
      Object::Array(a) => a.iter().any(|v| walk(v, depth + 1)),
      _ => false,
    }
  }
  doc.objects.values().any(|o| walk(o, 0))
}

pub(crate) fn strip_metadata(doc: &mut Document) -> usize {
  fn walk(obj: &mut Object, count: &mut usize, depth: usize) {
    if depth > 16 {
      return;
    }
    match obj {
      Object::Dictionary(d) => {
        if d.remove(b"Metadata").is_some() {
          *count += 1;
        }
        for (_, v) in d.iter_mut() {
          walk(v, count, depth + 1);
        }
      }
      Object::Stream(s) => {
        if s.dict.remove(b"Metadata").is_some() {
          *count += 1;
        }
        let keys: Vec<Vec<u8>> = s.dict.iter().map(|(k, _)| k.clone()).collect();
        for k in keys {
          if let Ok(v) = s.dict.get_mut(&k) {
            walk(v, count, depth + 1);
          }
        }
      }
      Object::Array(a) => {
        for v in a.iter_mut() {
          walk(v, count, depth + 1);
        }
      }
      _ => {}
    }
  }
  let mut count = 0;
  for obj in doc.objects.values_mut() {
    walk(obj, &mut count, 0);
  }
  if doc.trailer.remove(b"Info").is_some() {
    count += 1;
  }
  // Drop page thumbnails too.
  let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
  for pid in pages {
    if let Some(d) = doc.objects.get_mut(&pid).and_then(dict_of_mut)
      && d.remove(b"Thumb").is_some()
    {
      count += 1;
    }
  }
  count
}
