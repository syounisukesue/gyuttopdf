use crate::*;

pub(crate) fn agl_lookup(name: &str) -> Option<Vec<u32>> {
  // AGL rule: drop everything from the period on as a variant suffix
  let base = name.split('.').next().unwrap_or(name);
  if let Some(hex) = base.strip_prefix("uni")
    && hex.len() % 4 == 0
    && !hex.is_empty()
    && hex.chars().all(|c| c.is_ascii_hexdigit())
  {
    let mut out = Vec::new();
    for i in (0..hex.len()).step_by(4) {
      out.push(u32::from_str_radix(&hex[i..i + 4], 16).ok()?);
    }
    return Some(out);
  }
  if let Some(hex) = base.strip_prefix('u')
    && (4..=6).contains(&hex.len())
    && hex.chars().all(|c| c.is_ascii_hexdigit())
  {
    return u32::from_str_radix(hex, 16).ok().map(|c| vec![c]);
  }
  if base.contains('_') {
    let mut out = Vec::new();
    for part in base.split('_') {
      out.extend(agl_lookup(part)?);
    }
    return Some(out);
  }
  glyph_names::agl(base)
}

pub(crate) struct TtfInfo {
  pub(crate) cmap_unicode: HashMap<u32, u16>,
  pub(crate) cmap_symbolic: HashMap<u32, u16>,
  pub(crate) post_names: HashMap<Vec<u8>, u16>,
}

pub(crate) fn be16(b: &[u8], off: usize) -> Option<u16> {
  Some(u16::from_be_bytes([*b.get(off)?, *b.get(off + 1)?]))
}
pub(crate) fn be32(b: &[u8], off: usize) -> Option<u32> {
  Some(u32::from_be_bytes([
    *b.get(off)?,
    *b.get(off + 1)?,
    *b.get(off + 2)?,
    *b.get(off + 3)?,
  ]))
}

pub(crate) fn parse_ttf(font: &[u8]) -> Option<TtfInfo> {
  let mut base = 0usize;
  if font.get(0..4) == Some(b"ttcf".as_slice()) {
    base = be32(font, 12)? as usize;
  }
  let num_tables = be16(font, base + 4)? as usize;
  let mut tables: HashMap<[u8; 4], (usize, usize)> = HashMap::new();
  for i in 0..num_tables {
    let off = base + 12 + i * 16;
    let tag: [u8; 4] = font.get(off..off + 4)?.try_into().ok()?;
    let table_off = be32(font, off + 8)? as usize;
    let table_len = be32(font, off + 12)? as usize;
    tables.insert(tag, (table_off, table_len));
  }
  let mut info = TtfInfo {
    cmap_unicode: HashMap::new(),
    cmap_symbolic: HashMap::new(),
    post_names: HashMap::new(),
  };
  if let Some(&(off, _)) = tables.get(b"cmap") {
    parse_cmap(font, off, &mut info);
  }
  if let Some(&(off, len)) = tables.get(b"post") {
    parse_post(font, off, len, &mut info);
  }
  Some(info)
}

pub(crate) fn parse_cmap(font: &[u8], off: usize, info: &mut TtfInfo) {
  let Some(num) = be16(font, off + 2) else {
    return;
  };
  for i in 0..num as usize {
    let rec = off + 4 + i * 8;
    let (Some(platform), Some(encoding), Some(sub_off)) =
      (be16(font, rec), be16(font, rec + 2), be32(font, rec + 4))
    else {
      continue;
    };
    let sub = off + sub_off as usize;
    let target = match (platform, encoding) {
      (0, _) | (3, 1) | (3, 10) => &mut info.cmap_unicode,
      (3, 0) | (1, 0) => &mut info.cmap_symbolic,
      _ => continue,
    };
    parse_cmap_subtable(font, sub, target);
  }
}

pub(crate) fn parse_cmap_subtable(font: &[u8], sub: usize, map: &mut HashMap<u32, u16>) {
  let Some(format) = be16(font, sub) else {
    return;
  };
  match format {
    0 => {
      for code in 0..256usize {
        if let Some(&gid) = font.get(sub + 6 + code)
          && gid != 0
        {
          map.entry(code as u32).or_insert(gid as u16);
        }
      }
    }
    4 => {
      let Some(seg_count) = be16(font, sub + 6).map(|v| v as usize / 2) else {
        return;
      };
      let end_off = sub + 14;
      let start_off = end_off + 2 * seg_count + 2;
      let delta_off = start_off + 2 * seg_count;
      let range_off = delta_off + 2 * seg_count;
      for seg in 0..seg_count {
        let (Some(end), Some(start), Some(delta), Some(range)) = (
          be16(font, end_off + seg * 2),
          be16(font, start_off + seg * 2),
          be16(font, delta_off + seg * 2),
          be16(font, range_off + seg * 2),
        ) else {
          continue;
        };
        if start == 0xFFFF {
          continue;
        }
        for code in start..=end {
          let gid = if range == 0 {
            code.wrapping_add(delta)
          } else {
            let idx_off = range_off + seg * 2 + range as usize + (code - start) as usize * 2;
            match be16(font, idx_off) {
              Some(0) | None => 0,
              Some(g) => g.wrapping_add(delta),
            }
          };
          if gid != 0 {
            map.entry(code as u32).or_insert(gid);
          }
        }
      }
    }
    6 => {
      let (Some(first), Some(count)) = (be16(font, sub + 6), be16(font, sub + 8)) else {
        return;
      };
      for i in 0..count as usize {
        if let Some(gid) = be16(font, sub + 10 + i * 2)
          && gid != 0
        {
          map.entry(first as u32 + i as u32).or_insert(gid);
        }
      }
    }
    12 => {
      let Some(groups) = be32(font, sub + 12) else {
        return;
      };
      for g in 0..groups as usize {
        let goff = sub + 16 + g * 12;
        let (Some(start), Some(end), Some(gid0)) =
          (be32(font, goff), be32(font, goff + 4), be32(font, goff + 8))
        else {
          continue;
        };
        if end < start || end - start > 0x110000 {
          continue;
        }
        for code in start..=end {
          let gid = gid0 + (code - start);
          if gid != 0 && gid <= 0xFFFF {
            map.entry(code).or_insert(gid as u16);
          }
        }
      }
    }
    _ => {}
  }
}

pub(crate) fn parse_post(font: &[u8], off: usize, _len: usize, info: &mut TtfInfo) {
  // Only format 2.0 has glyph names. 2.5/3.0 have none.
  if be32(font, off) != Some(0x0002_0000) {
    return;
  }
  let Some(num_glyphs) = be16(font, off + 34).map(|v| v as usize) else {
    return;
  };
  let index_off = off + 36;
  let mut names: Vec<Vec<u8>> = Vec::new();
  let mut pos = index_off + num_glyphs * 2;
  // Read strings only as needed (at most num_glyphs)
  for _ in 0..num_glyphs {
    let Some(&n) = font.get(pos) else { break };
    let start = pos + 1;
    let Some(s) = font.get(start..start + n as usize) else {
      break;
    };
    names.push(s.to_vec());
    pos = start + n as usize;
  }
  for gid in 0..num_glyphs {
    let Some(idx) = be16(font, index_off + gid * 2).map(|v| v as usize) else {
      continue;
    };
    let name: Option<Vec<u8>> = if idx < 258 {
      Some(glyph_names::mac_glyph_name(idx).as_bytes().to_vec())
    } else {
      names.get(idx - 258).cloned()
    };
    if let Some(name) = name {
      info.post_names.entry(name).or_insert(gid as u16);
    }
  }
}

/// Read code -> Unicode from the original ToUnicode CMap.
/// None for an unreadable form (conversion is skipped).
pub(crate) fn parse_tounicode(
  doc: &Document,
  font: &Dictionary,
) -> Option<Option<HashMap<u8, Vec<u32>>>> {
  let Some(obj) = font.get(b"ToUnicode").ok() else {
    return Some(None);
  };
  let (_, resolved) = deref(doc, obj)?;
  let stream = resolved.as_stream().ok()?;
  let data = stream
    .decompressed_content_with_limit(MAX_STREAM_DECOMPRESSED_BYTES)
    .ok()?;
  let text = String::from_utf8_lossy(&data);
  let mut map: HashMap<u8, Vec<u32>> = HashMap::new();
  // Pick up <XX> <YYYY...> pairs and bfrange <XX> <YY> <ZZZZ> / [<..> <..>] forms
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
  let utf16 = |bytes: &[u8]| -> Option<Vec<u32>> {
    if !bytes.len().is_multiple_of(2) {
      return None;
    }
    let units: Vec<u16> = bytes
      .as_chunks::<2>()
      .0
      .iter()
      .map(|p| u16::from_be_bytes([p[0], p[1]]))
      .collect();
    String::from_utf16(&units)
      .ok()
      .map(|s| s.chars().map(|c| c as u32).collect())
  };
  let mut i = 0;
  let mut mode = "";
  while i < tokens.len() {
    match tokens[i] {
      "beginbfchar" => mode = "char",
      "beginbfrange" => mode = "range",
      "endbfchar" | "endbfrange" => mode = "",
      t if mode == "char" && t.starts_with('<') => {
        let src = hex(t)?;
        let dst = hex(tokens.get(i + 1)?)?;
        if src.len() != 1 {
          return None; // assumes a simple font (1-byte codes)
        }
        map.insert(src[0], utf16(&dst)?);
        i += 1;
      }
      t if mode == "range" && t.starts_with('<') => {
        let lo = hex(t)?;
        let hi = hex(tokens.get(i + 1)?)?;
        if lo.len() != 1 || hi.len() != 1 || hi[0] < lo[0] {
          return None;
        }
        let third = tokens.get(i + 2)?;
        if third.starts_with('[') {
          // [<..> <..> ...] form. Join tokens in case they were split
          let mut j = i + 2;
          let mut joined = String::new();
          loop {
            joined.push_str(tokens.get(j)?);
            if tokens[j].contains(']') {
              break;
            }
            j += 1;
            if j > i + 300 {
              return None;
            }
          }
          let inner = joined.trim_start_matches('[').trim_end_matches(']');
          let parts: Vec<&str> = inner.split('>').filter(|s| s.contains('<')).collect();
          if parts.len() != (hi[0] - lo[0]) as usize + 1 {
            return None;
          }
          for (k, part) in parts.iter().enumerate() {
            let dst = hex(&format!("{}>", part.trim()))?;
            map.insert(lo[0] + k as u8, utf16(&dst)?);
          }
          i = j;
        } else {
          let dst = hex(third)?;
          let base = utf16(&dst)?;
          if base.len() != 1 {
            return None;
          }
          for code in lo[0]..=hi[0] {
            map.insert(code, vec![base[0] + (code - lo[0]) as u32]);
          }
          i += 2;
        }
      }
      _ => {}
    }
    i += 1;
  }
  Some(Some(map))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn agl_names_resolve() {
    assert_eq!(agl_lookup("Euro"), Some(vec![0x20AC]));
    assert_eq!(agl_lookup("uni65E5"), Some(vec![0x65E5]));
    assert_eq!(agl_lookup("f_i"), Some(vec![0x66, 0x69]));
    assert_eq!(agl_lookup("A.alt"), Some(vec![0x41]));
    assert_eq!(agl_lookup("no_such_glyph_name_xyz"), None);
  }

  #[test]
  fn encoding_tables_resolve() {
    assert_eq!(glyph_names::win_ansi(0x80), Some(0x20AC));
    assert_eq!(glyph_names::win_ansi(0x41), Some(0x41));
    assert_eq!(glyph_names::win_ansi(0x81), None);
    assert_eq!(glyph_names::standard_name(0x41), "A");
    assert_eq!(glyph_names::mac_glyph_name(0), ".notdef");
  }
}
