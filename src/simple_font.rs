use crate::*;

// ---------- Simple-font CID conversion ----------
//
// In Office-generated PDFs, a CID font and a simple font (TrueType with
// WinAnsi or similar) often share one FontFile2. If the simple font
// remains, subsetting would erase glyphs and drop characters, so the file cannot be touched.
// So convert the simple font to a Type0 (CID) font first, then subset it.
//
// The original 1-byte code is used as the CID. Content stream strings
// become 2-byte, and the code -> GID mapping goes into the descendant font's CIDToGIDMap.
// ToUnicode is also rebuilt for text extraction.

pub(crate) struct CtxOps {
  pub(crate) stream_id: ObjectId,
  pub(crate) resources: Option<Dictionary>,
  pub(crate) ops: Vec<Operation>,
  pub(crate) page: Option<ObjectId>,
}

pub(crate) enum SimpleEncoding {
  /// Code -> Unicode table (WinAnsi / MacRoman / PDFDoc)
  Table(fn(u8) -> Option<u32>),
  /// StandardEncoding (glyph names)
  Standard,
  /// MacExpertEncoding (glyph names)
  MacExpert,
  /// Differences (base + overrides). If the base is None, anything but the overrides is unknown.
  Differences(Option<Box<SimpleEncoding>>, HashMap<u8, Vec<u8>>),
  /// No Encoding (symbolic font)
  Symbolic,
}

pub(crate) fn simple_encoding(doc: &Document, font: &Dictionary) -> Option<SimpleEncoding> {
  let enc = match font.get(b"Encoding") {
    Err(_) => return Some(SimpleEncoding::Symbolic),
    Ok(o) => o,
  };
  let (_, resolved) = deref(doc, enc)?;
  if let Ok(name) = resolved.as_name() {
    return match name {
      b"WinAnsiEncoding" => Some(SimpleEncoding::Table(glyph_names::win_ansi)),
      b"MacRomanEncoding" => Some(SimpleEncoding::Table(glyph_names::mac_roman)),
      b"PDFDocEncoding" => Some(SimpleEncoding::Table(glyph_names::pdf_doc)),
      b"StandardEncoding" => Some(SimpleEncoding::Standard),
      b"MacExpertEncoding" => Some(SimpleEncoding::MacExpert),
      _ => None,
    };
  }
  let dict = dict_of(resolved)?;
  let base = match get_name(doc, dict, b"BaseEncoding") {
    Some(b"WinAnsiEncoding") => Some(Box::new(SimpleEncoding::Table(glyph_names::win_ansi))),
    Some(b"MacRomanEncoding") => Some(Box::new(SimpleEncoding::Table(glyph_names::mac_roman))),
    Some(b"PDFDocEncoding") => Some(Box::new(SimpleEncoding::Table(glyph_names::pdf_doc))),
    Some(b"StandardEncoding") => Some(Box::new(SimpleEncoding::Standard)),
    Some(b"MacExpertEncoding") => Some(Box::new(SimpleEncoding::MacExpert)),
    Some(_) => return None,
    None => None,
  };
  let mut diffs: HashMap<u8, Vec<u8>> = HashMap::new();
  if let Some(arr) = get(doc, dict, b"Differences").and_then(|o| o.as_array().ok()) {
    let mut code: Option<i64> = None;
    for item in arr {
      if let Ok(n) = item.as_i64() {
        code = Some(n);
      } else if let Ok(name) = item.as_name() {
        let c = code?;
        if !(0..=255).contains(&c) {
          return None;
        }
        diffs.insert(c as u8, name.to_vec());
        code = Some(c + 1);
      } else {
        return None;
      }
    }
  }
  Some(SimpleEncoding::Differences(base, diffs))
}

/// Decide (GID, Unicode sequence) for a code. None if it cannot be decided.
pub(crate) fn resolve_code(
  enc: &SimpleEncoding,
  ttf: &TtfInfo,
  code: u8,
) -> Option<(u16, Option<Vec<u32>>)> {
  if code == 0 {
    return Some((0, None));
  }
  match enc {
    SimpleEncoding::Table(table) => {
      let unicode = table(code)?;
      let gid = ttf
        .cmap_unicode
        .get(&unicode)
        .copied()
        .filter(|g| *g != 0)?;
      Some((gid, Some(vec![unicode])))
    }
    SimpleEncoding::Standard => {
      let name = glyph_names::standard_name(code);
      if name == ".notdef" {
        return None;
      }
      resolve_glyph_name(ttf, name.as_bytes())
    }
    SimpleEncoding::MacExpert => {
      let name = glyph_names::mac_expert_name(code);
      if name == ".notdef" {
        return None;
      }
      resolve_glyph_name(ttf, name.as_bytes())
    }
    SimpleEncoding::Differences(base, diffs) => {
      if let Some(name) = diffs.get(&code) {
        resolve_glyph_name(ttf, name)
      } else if let Some(base) = base {
        resolve_code(base, ttf, code)
      } else {
        None
      }
    }
    SimpleEncoding::Symbolic => {
      let gid = ttf
        .cmap_symbolic
        .get(&(code as u32))
        .or_else(|| ttf.cmap_symbolic.get(&(0xF000 + code as u32)))
        .or_else(|| ttf.cmap_unicode.get(&(0xF000 + code as u32)))
        .or_else(|| ttf.cmap_unicode.get(&(code as u32)))
        .copied()
        .filter(|g| *g != 0)?;
      Some((gid, Some(vec![0xF000 + code as u32])))
    }
  }
}

pub(crate) fn resolve_glyph_name(ttf: &TtfInfo, name: &[u8]) -> Option<(u16, Option<Vec<u32>>)> {
  if name == b".notdef" {
    return Some((0, None));
  }
  let name_str = std::str::from_utf8(name).ok()?;
  let unicode = agl_lookup(name_str);
  if let Some(&gid) = ttf.post_names.get(name)
    && gid != 0
  {
    return Some((gid, unicode));
  }
  let unicode = unicode?;
  if unicode.len() == 1
    && let Some(&gid) = ttf.cmap_unicode.get(&unicode[0]).filter(|g| **g != 0)
  {
    return Some((gid, Some(unicode)));
  }
  None
}

pub(crate) fn build_tounicode(map: &BTreeMap<u8, Vec<u32>>) -> Vec<u8> {
  let mut s = String::new();
  s.push_str(
    "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<0000> <00FF>\nendcodespacerange\n",
  );
  let entries: Vec<(&u8, &Vec<u32>)> = map.iter().filter(|(_, u)| !u.is_empty()).collect();
  for chunk in entries.chunks(100) {
    s.push_str(&format!("{} beginbfchar\n", chunk.len()));
    for (code, unicode) in chunk {
      let mut hex = String::new();
      for cp in unicode.iter() {
        if let Some(ch) = char::from_u32(*cp) {
          let mut buf = [0u16; 2];
          for unit in ch.encode_utf16(&mut buf) {
            hex.push_str(&format!("{unit:04X}"));
          }
        }
      }
      s.push_str(&format!("<{code:04X}> <{hex}>\n"));
    }
    s.push_str("endbfchar\n");
  }
  s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
  s.into_bytes()
}

/// Convert used simple fonts to Type0.
/// Returns the set of converted font IDs. Content streams are rewritten too.
pub(crate) fn convert_simple_fonts(
  doc: &mut Document,
  ctx_ops: &mut [CtxOps],
  used_codes: &HashMap<ObjectId, BTreeSet<u8>>,
  protected_fonts: &HashSet<ObjectId>,
  stats: &mut Stats,
) -> HashSet<ObjectId> {
  // If one stream is used with several resource dictionaries and font
  // names resolve differently, strings cannot be rewritten safely, so do not convert.
  {
    let mut by_stream: HashMap<ObjectId, HashMap<Vec<u8>, ObjectId>> = HashMap::new();
    for ctx in ctx_ops.iter() {
      let fonts = resource_map(doc, ctx.resources.as_ref(), b"Font");
      let entry = by_stream.entry(ctx.stream_id).or_default();
      for (name, v) in fonts {
        if let Ok(id) = v.as_reference()
          && let Some(prev) = entry.insert(name, id)
          && prev != id
        {
          stats
            .notes
            .push(crate::msg!("simple_font.resource_name_conflict"));
          return HashSet::new();
        }
      }
    }
  }

  let mut converted: HashSet<ObjectId> = HashSet::new();
  for (font_id, codes) in used_codes {
    if codes.is_empty() || protected_fonts.contains(font_id) {
      continue;
    }
    match convert_one_simple_font(doc, *font_id, codes) {
      Ok(true) => {
        converted.insert(*font_id);
        stats.fonts_converted += 1;
      }
      Ok(false) => {}
      Err(msg) => stats.notes.push(msg),
    }
  }
  if converted.is_empty() {
    return converted;
  }

  // Make content stream strings 2-byte
  let mut new_streams: BTreeMap<ObjectId, Vec<u8>> = BTreeMap::new();
  for ctx in ctx_ops.iter_mut() {
    let fonts = resource_map(doc, ctx.resources.as_ref(), b"Font");
    let mut current: Option<ObjectId> = None;
    let mut changed = false;
    for op in ctx.ops.iter_mut() {
      match op.operator.as_str() {
        "Tf" => {
          current = op
            .operands
            .first()
            .and_then(|o| o.as_name().ok())
            .and_then(|n| fonts.get(n))
            .and_then(|v| v.as_reference().ok());
        }
        "Tj" | "'" | "\"" => {
          if let Some(fid) = current.filter(|f| converted.contains(f)) {
            let _ = fid;
            for operand in op.operands.iter_mut() {
              if let Object::String(bytes, _) = operand {
                *bytes = expand_codes(bytes);
                changed = true;
              }
            }
          }
        }
        "TJ" => {
          if current.map(|f| converted.contains(&f)).unwrap_or(false)
            && let Some(Object::Array(items)) = op.operands.first_mut()
          {
            for item in items.iter_mut() {
              if let Object::String(bytes, _) = item {
                *bytes = expand_codes(bytes);
                changed = true;
              }
            }
          }
        }
        _ => {}
      }
    }
    if changed {
      let content = Content {
        operations: ctx.ops.clone(),
      };
      if let Ok(encoded) = content.encode() {
        new_streams.insert(ctx.stream_id, encoded);
      }
    }
  }
  for (stream_id, encoded) in new_streams {
    // Read back and check that the operator count is preserved
    let reparsed = Content::decode_strict(&encoded).ok().map(|c| c.operations);
    let expected = ctx_ops
      .iter()
      .find(|c| c.stream_id == stream_id)
      .map(|c| c.ops.len());
    if reparsed.map(|o| o.len()) != expected {
      stats
        .notes
        .push(crate::msg!("simple_font.stream_not_rewritable"));
      continue;
    }
    if let Some(stream) = doc
      .objects
      .get_mut(&stream_id)
      .and_then(|o| o.as_stream_mut().ok())
    {
      stream.set_plain_content(encoded);
    }
  }
  converted
}

pub(crate) fn expand_codes(bytes: &[u8]) -> Vec<u8> {
  let mut out = Vec::with_capacity(bytes.len() * 2);
  for &b in bytes {
    out.push(0);
    out.push(b);
  }
  out
}

/// Ok(true): converted. Ok(false): out of scope. Err: reason conversion was skipped.
pub(crate) fn convert_one_simple_font(
  doc: &mut Document,
  font_id: ObjectId,
  codes: &BTreeSet<u8>,
) -> Result<bool, String> {
  let font = doc
    .objects
    .get(&font_id)
    .and_then(dict_of)
    .cloned()
    .ok_or(crate::msg!("simple_font.font_dict_unreadable"))?;
  if get_name(doc, &font, b"Subtype") != Some(b"TrueType".as_slice()) {
    return Ok(false);
  }
  let descriptor_id = font
    .get(b"FontDescriptor")
    .ok()
    .and_then(|o| o.as_reference().ok());
  let descriptor = get(doc, &font, b"FontDescriptor")
    .and_then(dict_of)
    .cloned();
  let Some(descriptor) = descriptor else {
    return Ok(false);
  };
  let Some(font_file_id) = descriptor
    .get(b"FontFile2")
    .ok()
    .and_then(|o| o.as_reference().ok())
  else {
    return Ok(false); // a non-embedded font would not shrink by conversion
  };
  let Some(encoding) = simple_encoding(doc, &font) else {
    return Err(crate::msg!("simple_font.unknown_encoding_skipped"));
  };
  let Some(original_tounicode) = parse_tounicode(doc, &font) else {
    return Err(crate::msg!("simple_font.tounicode_unreadable_skipped"));
  };
  let font_bytes = doc
    .objects
    .get(&font_file_id)
    .and_then(|o| o.as_stream().ok())
    .and_then(|s| {
      s.decompressed_content_with_limit(MAX_STREAM_DECOMPRESSED_BYTES)
        .ok()
    })
    .ok_or(crate::msg!("simple_font.fontfile2_unreadable"))?;
  let ttf = parse_ttf(&font_bytes).ok_or(crate::msg!("simple_font.font_file_unreadable"))?;

  let mut cid_to_gid: BTreeMap<u8, u16> = BTreeMap::new();
  let mut tounicode: BTreeMap<u8, Vec<u32>> = BTreeMap::new();
  for &code in codes {
    let Some((gid, unicode)) = resolve_code(&encoding, &ttf, code) else {
      return Err(crate::msg!("simple_font.glyph_unidentified_skipped", code));
    };
    cid_to_gid.insert(code, gid);
    let unicode = original_tounicode
      .as_ref()
      .and_then(|m| m.get(&code).cloned())
      .or(unicode);
    if let Some(u) = unicode {
      tounicode.insert(code, u);
    }
  }

  // Widths: look up from Widths / FirstChar, else MissingWidth.
  let first_char = get_i64(doc, &font, b"FirstChar").unwrap_or(0);
  let widths: Vec<f64> = get(doc, &font, b"Widths")
    .and_then(|o| o.as_array().ok())
    .map(|a| a.iter().filter_map(|o| o.as_float_f64().ok()).collect())
    .unwrap_or_default();
  let missing_width = get(doc, &descriptor, b"MissingWidth")
    .and_then(|o| o.as_float_f64().ok())
    .unwrap_or(1000.0);
  let width_of = |code: u8| -> f64 {
    let idx = code as i64 - first_char;
    if idx >= 0
      && let Some(w) = widths.get(idx as usize)
    {
      return *w;
    }
    missing_width
  };

  // Build the descendant font (CIDFontType2)
  let base_font = font
    .get(b"BaseFont")
    .cloned()
    .unwrap_or_else(|_| Object::Name(b"Unknown".to_vec()));
  let descriptor_ref = match descriptor_id {
    Some(id) => Object::Reference(id),
    None => {
      let id = doc.add_object(Object::Dictionary(descriptor.clone()));
      Object::Reference(id)
    }
  };
  let max_code = codes.iter().max().copied().unwrap_or(0) as usize;
  let mut map = vec![0u8; (max_code + 1) * 2];
  for (code, gid) in &cid_to_gid {
    map[*code as usize * 2] = (gid >> 8) as u8;
    map[*code as usize * 2 + 1] = (gid & 0xff) as u8;
  }
  let map_id = doc.add_object(Stream::new(Dictionary::new(), map));

  let mut w_array: Vec<Object> = Vec::new();
  let mut run: Vec<(u8, f64)> = Vec::new();
  let flush = |run: &mut Vec<(u8, f64)>, w_array: &mut Vec<Object>| {
    if run.is_empty() {
      return;
    }
    w_array.push(Object::Integer(run[0].0 as i64));
    w_array.push(Object::Array(
      run.iter().map(|(_, w)| Object::Real(*w)).collect(),
    ));
    run.clear();
  };
  for &code in codes {
    if let Some(&(prev, _)) = run.last()
      && code != prev + 1
    {
      flush(&mut run, &mut w_array);
    }
    run.push((code, width_of(code)));
  }
  flush(&mut run, &mut w_array);

  let mut cid_system_info = Dictionary::new();
  cid_system_info.set("Registry", Object::string_literal("Adobe"));
  cid_system_info.set("Ordering", Object::string_literal("Identity"));
  cid_system_info.set("Supplement", 0i64);

  let mut descendant = Dictionary::new();
  descendant.set("Type", Object::Name(b"Font".to_vec()));
  descendant.set("Subtype", Object::Name(b"CIDFontType2".to_vec()));
  descendant.set("BaseFont", base_font.clone());
  descendant.set("CIDSystemInfo", Object::Dictionary(cid_system_info));
  descendant.set("FontDescriptor", descriptor_ref);
  descendant.set("DW", Object::Real(missing_width));
  descendant.set("W", Object::Array(w_array));
  descendant.set("CIDToGIDMap", Object::Reference(map_id));
  let descendant_id = doc.add_object(Object::Dictionary(descendant));

  let tounicode_id = if tounicode.is_empty() {
    None
  } else {
    Some(doc.add_object(Stream::new(Dictionary::new(), build_tounicode(&tounicode))))
  };

  // Rewrite the original font dictionary as Type0
  let Some(font_dict) = doc.objects.get_mut(&font_id).and_then(dict_of_mut) else {
    return Err(crate::msg!("simple_font.font_dict_not_rewritable"));
  };
  for key in [
    b"Encoding".as_slice(),
    b"FirstChar",
    b"LastChar",
    b"Widths",
    b"FontDescriptor",
    b"Name",
    b"ToUnicode",
  ] {
    font_dict.remove(key);
  }
  font_dict.set("Subtype", Object::Name(b"Type0".to_vec()));
  font_dict.set("BaseFont", base_font);
  font_dict.set("Encoding", Object::Name(b"Identity-H".to_vec()));
  font_dict.set(
    "DescendantFonts",
    Object::Array(vec![Object::Reference(descendant_id)]),
  );
  if let Some(id) = tounicode_id {
    font_dict.set("ToUnicode", Object::Reference(id));
  }
  Ok(true)
}
