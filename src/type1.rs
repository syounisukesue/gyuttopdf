// Parsing of Type1 font programs and the PDF-side rewiring for
// Type1 to CFF (Type1C) conversion. CharString conversion lives in cff.rs.
use crate::cff::*;
use crate::*;
pub(crate) type Res<T> = Result<T, String>;
#[derive(Default)]
pub(crate) struct Type1Font {
  pub(crate) font_name: String,
  pub(crate) bbox: [f64; 4],
  pub(crate) matrix: [f64; 6],
  /// Built-in encoding. None means StandardEncoding.
  pub(crate) encoding: Option<HashMap<u8, String>>,
  pub(crate) private: PrivateDict,
  pub(crate) subrs: Vec<Vec<u8>>,
  pub(crate) charstrings: HashMap<String, Vec<u8>>,
}
fn decrypt(data: &[u8], mut r: u16, skip: usize) -> Vec<u8> {
  data
    .iter()
    .map(|&c| {
      let p = c ^ (r >> 8) as u8;
      r = (c as u16)
        .wrapping_add(r)
        .wrapping_mul(52845)
        .wrapping_add(22719);
      p
    })
    .skip(skip)
    .collect()
}
// PostScript-style scanning. Words are names (leading /), keywords, and numeric strings.
struct Cursor<'a>(&'a [u8], usize);
fn is_delim(b: u8) -> bool {
  b.is_ascii_whitespace() || b"()<>[]{}/%".contains(&b)
}
impl<'a> Cursor<'a> {
  fn new(data: &'a [u8]) -> Self {
    Cursor(data, 0)
  }
  fn take_while(&mut self, pred: impl Fn(u8) -> bool) -> &'a [u8] {
    let start = self.1;
    while self.1 < self.0.len() && pred(self.0[self.1]) {
      self.1 += 1;
    }
    &self.0[start..self.1]
  }
  fn word(&mut self) -> Option<String> {
    loop {
      self.take_while(|b| b.is_ascii_whitespace());
      if self.0.get(self.1) == Some(&b'%') {
        self.take_while(|b| b != b'\n');
        continue;
      }
      break;
    }
    let b = *self.0.get(self.1)?;
    if b"[]{}".contains(&b) {
      self.1 += 1;
      return Some((b as char).to_string());
    }
    if b == b'(' {
      self.take_while(|b| b != b')');
      self.1 += 1;
      return Some("(".into());
    }
    let word = self.take_while(|b| !is_delim(b));
    if word.is_empty() {
      // The / of /name is a delimiter but is read as part of the name
      self.1 += 1;
      let rest = self.take_while(|b| !is_delim(b));
      return Some(format!("{}{}", b as char, String::from_utf8_lossy(rest)));
    }
    Some(String::from_utf8_lossy(word).into_owned())
  }
  fn peek_word(&mut self) -> Option<String> {
    let saved = self.1;
    let word = self.word();
    self.1 = saved;
    word
  }
  fn number(&mut self) -> Option<f64> {
    self.word()?.parse().ok()
  }
  fn numbers(&mut self) -> Vec<f64> {
    let mut values = Vec::new();
    if !matches!(self.word().as_deref(), Some("[" | "{")) {
      return values;
    }
    while let Some(n) = self.peek_word().and_then(|w| w.parse::<f64>().ok()) {
      self.word();
      values.push(n);
    }
    self.word();
    values
  }
  /// Binary data right after RD / -|. Skips one delimiter whitespace.
  fn binary(&mut self, len: usize) -> Option<Vec<u8>> {
    if self.0.get(self.1).is_some_and(|b| b.is_ascii_whitespace()) {
      self.1 += 1;
    }
    let out = self.0.get(self.1..self.1 + len)?.to_vec();
    self.1 += len;
    Some(out)
  }
  fn read_rd(&mut self, len_iv: i64) -> Res<Vec<u8>> {
    let len = self
      .number()
      .filter(|n| *n >= 0.0)
      .ok_or(crate::msg!("type1.length_unreadable"))? as usize;
    if !matches!(self.word().as_deref(), Some("RD" | "-|")) {
      return Err(crate::msg!("type1.rd_not_found"));
    }
    let raw = self
      .binary(len)
      .ok_or(crate::msg!("type1.charstring_truncated"))?;
    Ok(if len_iv < 0 {
      raw
    } else {
      decrypt(&raw, 4330, len_iv as usize)
    })
  }
}
pub(crate) fn parse_type1(program: &[u8]) -> Res<Type1Font> {
  let mut font = Type1Font {
    bbox: [0.0, 0.0, 1000.0, 1000.0],
    matrix: [0.001, 0.0, 0.0, 0.001, 0.0, 0.0],
    ..Default::default()
  };
  let mut sc = Cursor::new(program);
  loop {
    match sc.word().as_deref() {
      None => return Err(crate::msg!("type1.eexec_not_found")),
      Some("eexec") => break,
      Some("/FontName") => {
        font.font_name = sc
          .word()
          .unwrap_or_default()
          .trim_start_matches('/')
          .to_string();
      }
      Some("/FontBBox") => font.bbox = sc.numbers().try_into().unwrap_or(font.bbox),
      Some("/FontMatrix") => font.matrix = sc.numbers().try_into().unwrap_or(font.matrix),
      Some("/Encoding") => parse_encoding(&mut sc, &mut font),
      Some(_) => {}
    }
  }
  // eexec part: ciphertext follows one delimiter whitespace (two for CRLF)
  let mut start = sc.1;
  if program.get(start).is_some_and(|b| b.is_ascii_whitespace()) {
    start += 1;
    if program[start - 1] == b'\r' && program.get(start) == Some(&b'\n') {
      start += 1;
    }
  }
  let encrypted = &program[start..];
  let plain = decrypt(encrypted, 55665, 4);
  let plain = if plain.windows(8).any(|w| w == b"/Private") {
    plain
  } else {
    // Hexadecimal eexec
    let hex: Vec<u8> = encrypted
      .iter()
      .filter(|b| b.is_ascii_hexdigit())
      .copied()
      .collect();
    let bytes: Vec<u8> = hex
      .chunks(2)
      .filter_map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok())
      .collect();
    decrypt(&bytes, 55665, 4)
  };
  parse_encrypted(&plain, &mut font)?;
  if !font.charstrings.contains_key(".notdef") {
    return Err(crate::msg!("type1.charstrings_unreadable"));
  }
  Ok(font)
}
fn parse_encoding(sc: &mut Cursor, font: &mut Type1Font) {
  match sc.peek_word().as_deref() {
    Some("StandardEncoding") => {
      sc.word();
    }
    Some(w) if w.parse::<f64>().is_ok() => {
      // 256 array ... dup <code> /<name> put ... readonly def
      let mut map = HashMap::new();
      for _ in 0..10000 {
        match sc.word().as_deref() {
          Some("dup") => {
            if let (Some(code), Some(name)) = (sc.number(), sc.word()) {
              if (0.0..=255.0).contains(&code) {
                map.insert(code as u8, name.trim_start_matches('/').to_string());
              }
              sc.word(); // put
            }
          }
          Some("readonly" | "def") | None => break,
          Some(_) => {}
        }
      }
      if !map.is_empty() {
        font.encoding = Some(map);
      }
    }
    _ => {}
  }
}
fn parse_encrypted(plain: &[u8], font: &mut Type1Font) -> Res<()> {
  let mut sc = Cursor::new(plain);
  let mut len_iv: i64 = 4;
  while let Some(name) = sc.word() {
    if let Some((op, is_array)) = private_op(&name) {
      if is_array {
        let values = sc.numbers();
        if let Some((&first, rest)) = values.split_first() {
          let deltas = std::iter::once(first)
            .chain(rest.iter().zip(&values).map(|(a, b)| a - b))
            .collect();
          font.private.0.push((op.to_vec(), deltas));
        }
      } else if let Some(v) = sc.number() {
        font.private.0.push((op.to_vec(), vec![v]));
      }
      continue;
    }
    match name.as_str() {
      "/lenIV" => len_iv = sc.number().map(|n| n as i64).unwrap_or(4),
      "/ForceBold" if sc.word().as_deref() == Some("true") => {
        font.private.0.push((vec![12, 14], vec![1.0]));
      }
      "/Subrs" => {
        let count = sc
          .number()
          .ok_or(crate::msg!("type1.subrs_count_unreadable"))? as usize;
        sc.word(); // array
        font.subrs = vec![Vec::new(); count];
        while sc.peek_word().as_deref() == Some("dup") {
          sc.word();
          let idx = sc
            .number()
            .ok_or(crate::msg!("type1.subrs_index_unreadable"))? as usize;
          let cs = sc.read_rd(len_iv)?;
          if idx >= font.subrs.len() {
            font.subrs.resize(idx + 1, Vec::new());
          }
          font.subrs[idx] = cs;
          sc.word(); // NP / |
        }
      }
      "/CharStrings" => {
        sc.word(); // count
        sc.word(); // dict
        while !matches!(sc.peek_word().as_deref(), Some("begin") | None)
          && !sc.peek_word().is_some_and(|w| w.starts_with('/'))
        {
          sc.word();
        }
        if sc.peek_word().as_deref() == Some("begin") {
          sc.word();
        }
        loop {
          match sc.word() {
            Some(name) if name.starts_with('/') => {
              let cs = sc.read_rd(len_iv)?;
              font.charstrings.insert(name[1..].to_string(), cs);
              sc.word(); // ND / |-
            }
            Some(w) if w != "end" => {}
            _ => break,
          }
        }
        break;
      }
      _ => {}
    }
  }
  Ok(())
}
/// Initial stem set. Stems after the path starts (hint replacement) are dropped.
#[derive(Default)]
pub(crate) struct StemHints([Vec<(f64, f64)>; 2]);
impl StemHints {
  pub(crate) fn add(&mut self, horizontal: bool, pos: f64, width: f64, path_started: bool) {
    let list = &mut self.0[usize::from(!horizontal)];
    if !path_started && !list.contains(&(pos, width)) {
      list.push((pos, width));
    }
  }
  pub(crate) fn emit(mut self, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for (kind, op) in [(0usize, 1u8), (1, 3)] {
      let stems = &mut self.0[kind];
      if stems.is_empty() {
        continue;
      }
      stems.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
      let mut prev_end = 0.0;
      for (i, (pos, width)) in stems.iter().enumerate() {
        encode_t2_number(&mut out, if i == 0 { *pos } else { pos - prev_end });
        encode_t2_number(&mut out, *width);
        prev_end = pos + width;
      }
      out.push(op);
    }
    out.extend_from_slice(body);
    if out.last() != Some(&14) {
      out.push(14);
    }
    out
  }
}
struct Type1Target(ObjectId, Option<ObjectId>, String);
fn name_for_unicode(t1: &Type1Font, uni: u32) -> Option<String> {
  t1.charstrings
    .keys()
    .find(|n| crate::glyph_names::agl(n) == Some(vec![uni]))
    .cloned()
}
fn code_to_name(doc: &Document, font: &Dictionary, t1: &Type1Font, code: u8) -> Res<String> {
  let unknown = || crate::msg!("type1.glyph_name_unknown", code);
  let builtin = || match &t1.encoding {
    Some(names) => names.get(&code).cloned(),
    None => Some(crate::glyph_names::standard_name(code).to_string()),
  };
  let resolve_base = |enc: &SimpleEncoding| -> Res<String> {
    match enc {
      SimpleEncoding::Symbolic => builtin().ok_or_else(unknown),
      SimpleEncoding::Standard => Ok(crate::glyph_names::standard_name(code).to_string()),
      SimpleEncoding::MacExpert => Ok(crate::glyph_names::mac_expert_name(code).to_string()),
      SimpleEncoding::Table(f) => f(code)
        .and_then(|uni| name_for_unicode(t1, uni))
        .ok_or_else(unknown),
      SimpleEncoding::Differences(..) => Err(crate::msg!("type1.unsupported_base_encoding")),
    }
  };
  let enc = simple_encoding(doc, font).ok_or(crate::msg!("type1.unsupported_encoding"))?;
  match &enc {
    SimpleEncoding::Differences(base, diffs) => {
      if let Some(name) = diffs.get(&code) {
        return Ok(String::from_utf8_lossy(name).into_owned());
      }
      match base.as_deref() {
        None => builtin().ok_or_else(unknown),
        Some(b) => resolve_base(b),
      }
    }
    other => resolve_base(other),
  }
}
fn convert_group(
  doc: &mut Document,
  fontfile_id: ObjectId,
  targets: &[Type1Target],
  used_codes: &HashMap<ObjectId, BTreeSet<u8>>,
  stats: &mut Stats,
) -> Res<usize> {
  let stream = doc
    .objects
    .get(&fontfile_id)
    .and_then(|o| o.as_stream().ok())
    .ok_or(crate::msg!("type1.fontfile_unreadable"))?;
  let raw_len = stream.content.len();
  let program = stream
    .decompressed_content_with_limit(MAX_STREAM_DECOMPRESSED_BYTES)
    .map_err(|_| crate::msg!("type1.fontfile_decompress_failed"))?;
  let t1 = parse_type1(&program)?;
  // Used code -> glyph name. Even if one name serves several codes, a glyph
  // is placed per code (a constraint of Encoding format 0).
  let mut entries: Vec<(u8, String)> = Vec::new();
  for target in targets {
    let font = doc
      .objects
      .get(&target.0)
      .and_then(dict_of)
      .ok_or(crate::msg!("type1.font_dict_unreadable"))?
      .clone();
    for code in used_codes.get(&target.0).cloned().unwrap_or_default() {
      let name = code_to_name(doc, &font, &t1, code)?;
      if !entries.contains(&(code, name.clone())) {
        entries.push((code, name));
      }
    }
  }
  if entries.is_empty() {
    return Err(crate::msg!("type1.no_used_codes"));
  }
  entries.sort();
  let notdef = interpret_glyph(&t1, ".notdef")?;
  let mut glyphs = vec![(".notdef".into(), None, notdef.0, notdef.2.clone())];
  let mut extra_names: Vec<String> = Vec::new();
  for (code, name) in &entries {
    let g = if name == ".notdef" {
      (notdef.0, notdef.1, notdef.2.clone(), Vec::new())
    } else {
      interpret_glyph(&t1, name)?
    };
    for extra in &g.3 {
      if !extra_names.contains(extra) && !entries.iter().any(|(_, n)| n == extra) {
        extra_names.push(extra.clone());
      }
    }
    glyphs.push((name.clone(), Some(*code), g.0, g.2));
  }
  // seac component glyphs. Codes are assigned from the unused ones.
  let used: BTreeSet<u8> = entries.iter().map(|(c, _)| *c).collect();
  let mut spare = (0u8..=255).filter(|c| !used.contains(c));
  for name in extra_names {
    let g = interpret_glyph(&t1, &name)?;
    glyphs.push((name, spare.next(), g.0, g.2));
  }
  let name = if t1.font_name.is_empty() {
    targets[0]
      .2
      .rsplit('+')
      .next()
      .unwrap_or("Type1")
      .to_string()
  } else {
    t1.font_name.clone()
  };
  let cff = build_cff(&(name, t1.bbox, t1.matrix, t1.private.clone(), glyphs));
  let compressed = flate(&cff);
  if compressed.len() >= raw_len {
    return Err(crate::msg!("type1.not_smaller", raw_len, compressed.len()));
  }
  let mut dict = Dictionary::new();
  dict.set("Subtype", Object::Name(b"Type1C".to_vec()));
  dict.set("Filter", Object::Name(b"FlateDecode".to_vec()));
  let new_id = doc.add_object(Object::Stream(Stream::new(dict, compressed.clone())));
  for target in targets {
    if let Some(desc_id) = target.1
      && let Some(desc) = doc.objects.get_mut(&desc_id).and_then(dict_of_mut)
    {
      desc.remove(b"FontFile");
      desc.set("FontFile3", Object::Reference(new_id));
    }
  }
  stats.font_bytes_saved += raw_len as i64 - compressed.len() as i64;
  Ok(targets.len())
}
pub(crate) fn convert_type1_fonts(
  doc: &mut Document,
  used_codes: &HashMap<ObjectId, BTreeSet<u8>>,
  protected_fonts: &HashSet<ObjectId>,
  stats: &mut Stats,
) -> usize {
  let mut groups: BTreeMap<ObjectId, Vec<Type1Target>> = BTreeMap::new();
  let (mut excluded_files, mut excluded_descs) = (HashSet::new(), HashSet::new());
  for font_id in doc.objects.keys().copied().collect::<Vec<_>>() {
    let Some((fontfile_id, descriptor_id, font)) = (|| {
      let font = doc.objects.get(&font_id).and_then(dict_of)?;
      let desc_obj = font
        .get(b"FontDescriptor")
        .ok()
        .filter(|_| get_name(doc, font, b"Subtype") == Some(b"Type1".as_slice()))?;
      let desc = deref(doc, desc_obj)
        .and_then(|(_, o)| dict_of(o))
        .filter(|d| !d.has(b"FontFile3") && !d.has(b"FontFile2"))?;
      let fid = desc.get(b"FontFile").ok()?.as_reference().ok()?;
      Some((fid, desc_obj.as_reference().ok(), font))
    })() else {
      continue;
    };
    if protected_fonts.contains(&font_id) {
      excluded_files.insert(fontfile_id);
      excluded_descs.extend(descriptor_id);
      continue;
    }
    if !used_codes.get(&font_id).is_some_and(|c| !c.is_empty()) {
      continue;
    }
    let base_font = get_name(doc, font, b"BaseFont")
      .map_or_else(String::new, |n| String::from_utf8_lossy(n).into_owned());
    groups
      .entry(fontfile_id)
      .or_default()
      .push(Type1Target(font_id, descriptor_id, base_font));
  }
  groups.retain(|fid, targets| {
    !excluded_files.contains(fid)
      && targets
        .iter()
        .all(|t| t.1.is_none_or(|did| !excluded_descs.contains(&did)))
  });
  groups
    .iter()
    .filter_map(
      |(fid, targets)| match convert_group(doc, *fid, targets, used_codes, stats) {
        Ok(n) => Some(n),
        Err(reason) => {
          stats.notes.push(crate::msg!(
            "type1.conversion_skipped",
            targets[0].2,
            reason
          ));
          None
        }
      },
    )
    .sum()
}
#[cfg(test)]
mod tests {
  use super::*;
  fn encrypt(data: &[u8], mut r: u16, random: &[u8]) -> Vec<u8> {
    random
      .iter()
      .chain(data)
      .map(|&p| {
        let c = p ^ (r >> 8) as u8;
        r = (c as u16)
          .wrapping_add(r)
          .wrapping_mul(52845)
          .wrapping_add(22719);
        c
      })
      .collect()
  }
  #[test]
  fn decrypt_and_parse_and_interpret() {
    let enc = encrypt(b"hello CharStrings", 55665, &[1, 2, 3, 4]);
    assert_eq!(decrypt(&enc, 55665, 4), b"hello CharStrings");
    // .notdef: 0 500 hsbw endchar / A: 10 600 hsbw 0 20 hstem 100 0 rmoveto 50 hlineto endchar
    let notdef = encrypt(&[139, 248, 136, 13, 14], 4330, &[9, 9, 9, 9]);
    let a = encrypt(
      &[149, 248, 236, 13, 139, 159, 1, 239, 139, 21, 189, 6, 14],
      4330,
      &[9, 9, 9, 9],
    );
    let plain = [
      b"/Private 1 dict dup begin /lenIV 4 def /CharStrings 2 dict dup begin ".as_slice(),
      format!("/.notdef {} RD ", notdef.len()).as_bytes(),
      &notdef,
      b" ND ",
      format!("/A {} RD ", a.len()).as_bytes(),
      &a,
      b" ND end end",
    ]
    .concat();
    let program = [
            b"%!PS-AdobeFont-1.0: Test\n/FontName /Test def\n/Encoding StandardEncoding def\ncurrentfile eexec\n".as_slice(),
            &encrypt(&plain, 55665, &[7, 7, 7, 7]),
        ]
        .concat();
    let font = parse_type1(&program).unwrap();
    assert_eq!(font.font_name, "Test");
    assert_eq!(font.charstrings.len(), 2);
    let g = interpret_glyph(&font, "A").unwrap();
    assert_eq!(g.0, 600.0);
    // hstem (0,20)、rmoveto (110,0)、hlineto 50、endchar
    assert_eq!(g.2, vec![139, 159, 1, 247, 2, 139, 21, 189, 6, 14]);
  }
}
