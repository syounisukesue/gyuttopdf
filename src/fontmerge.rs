use crate::*;

// Keep each Type0 CID unchanged, build one file holding the union of
// glyphs, and point CIDToGIDMap at the new GIDs. Content is untouched.
// Glyph identity is judged by the outline bytes (for composite glyphs,
// with component GIDs rewritten to post-merge numbers) plus advance width and lsb; ToUnicode is not relied on.
// Meant to be called after subset_fonts. Even if called first, glyphs referenced by CIDToGIDMap are kept.

struct Entry {
  descendant: ObjectId,
  descriptor: ObjectId,
  file: ObjectId,
  cid_map: Vec<u16>,
  font: Vec<u8>,
  old_len: usize,
}

type Parsed = (BTreeMap<[u8; 4], Vec<u8>>, Vec<(Vec<u8>, u16, i16)>);

fn strip_subset_tag(name: &[u8]) -> &[u8] {
  // Strip an ABCDEF+Name style prefix
  if name.len() > 7 && name[6] == b'+' && name[..6].iter().all(|c| c.is_ascii_uppercase()) {
    &name[7..]
  } else {
    name
  }
}

pub(crate) fn merge_font_subsets(doc: &mut Document, stats: &mut Stats) -> usize {
  let mut groups: BTreeMap<Vec<u8>, Vec<ObjectId>> = BTreeMap::new();
  for (id, obj) in &doc.objects {
    let Some(d) = dict_of(obj) else { continue };
    if get_name(doc, d, b"Subtype") != Some(b"Type0".as_slice()) {
      continue;
    }
    if let Some(base) = get_name(doc, d, b"BaseFont") {
      groups
        .entry(strip_subset_tag(base).to_vec())
        .or_default()
        .push(*id);
    }
  }
  let mut merged_count = 0;
  for (base, ids) in groups {
    if ids.len() < 2 {
      continue;
    }
    match merge_group(doc, &ids, stats) {
      Ok(n) => merged_count += n,
      Err(reason) => stats.notes.push(crate::msg!(
        "fontmerge.merge_skipped",
        String::from_utf8_lossy(&base),
        reason
      )),
    }
  }
  merged_count
}

fn dict_ref(d: &Dictionary, key: &[u8]) -> Option<ObjectId> {
  d.get(key).ok().and_then(|o| o.as_reference().ok())
}

fn collect_entry(doc: &Document, type0: ObjectId) -> Result<Entry, String> {
  let font = doc
    .objects
    .get(&type0)
    .and_then(dict_of)
    .ok_or(crate::msg!("fontmerge.not_a_dictionary"))?;
  if !matches!(
    get_name(doc, font, b"Encoding"),
    Some(b"Identity-H") | Some(b"Identity-V")
  ) {
    return Err(crate::msg!("fontmerge.encoding_not_identity"));
  }
  let descendants = get(doc, font, b"DescendantFonts")
    .and_then(|o| o.as_array().ok())
    .ok_or(crate::msg!("fontmerge.no_descendant_fonts"))?;
  if descendants.len() != 1 {
    return Err(crate::msg!("fontmerge.descendant_count_not_one"));
  }
  let descendant = descendants[0]
    .as_reference()
    .map_err(|_| crate::msg!("fontmerge.descendant_not_indirect"))?;
  let desc = doc
    .objects
    .get(&descendant)
    .and_then(dict_of)
    .ok_or(crate::msg!("fontmerge.descendant_unreadable"))?;
  if get_name(doc, desc, b"Subtype") != Some(b"CIDFontType2".as_slice()) {
    return Err(crate::msg!("fontmerge.not_cidfonttype2"));
  }
  let descriptor =
    dict_ref(desc, b"FontDescriptor").ok_or(crate::msg!("fontmerge.no_font_descriptor"))?;
  let descriptor_dict = doc
    .objects
    .get(&descriptor)
    .and_then(dict_of)
    .ok_or(crate::msg!("fontmerge.font_descriptor_unreadable"))?;
  let file =
    dict_ref(descriptor_dict, b"FontFile2").ok_or(crate::msg!("fontmerge.no_fontfile2"))?;
  let stream = doc
    .objects
    .get(&file)
    .and_then(|o| o.as_stream().ok())
    .ok_or(crate::msg!("fontmerge.not_a_stream"))?;
  let font_bytes = stream
    .decompressed_content_with_limit(MAX_STREAM_DECOMPRESSED_BYTES)
    .map_err(|_| crate::msg!("fontmerge.decompress_failed"))?;
  let mut old_len = stream.content.len();
  let cid_map = match desc.get(b"CIDToGIDMap") {
    Err(_) => Vec::new(), // Identity (built later from the glyph count)
    Ok(obj) => {
      let (_, resolved) = deref(doc, obj).ok_or(crate::msg!("fontmerge.cidtogidmap_unreadable"))?;
      match resolved {
        Object::Name(n) if n == b"Identity" => Vec::new(),
        Object::Stream(s) => {
          old_len += s.content.len();
          let data = s
            .decompressed_content_with_limit(MAX_STREAM_DECOMPRESSED_BYTES)
            .map_err(|_| crate::msg!("fontmerge.decompress_failed"))?;
          data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u16::from_be_bytes(*p))
            .collect()
        }
        _ => return Err(crate::msg!("fontmerge.cidtogidmap_unknown_format")),
      }
    }
  };
  Ok(Entry {
    descendant,
    descriptor,
    file,
    cid_map,
    font: font_bytes,
    old_len,
  })
}

fn shared_outside(doc: &Document, entries: &[Entry]) -> bool {
  let files: HashSet<ObjectId> = entries.iter().map(|e| e.file).collect();
  let descriptors: HashSet<ObjectId> = entries.iter().map(|e| e.descriptor).collect();
  for (id, obj) in &doc.objects {
    let Some(d) = dict_of(obj) else { continue };
    if dict_ref(d, b"FontFile2").is_some_and(|f| files.contains(&f)) && !descriptors.contains(id) {
      return true;
    }
    if dict_ref(d, b"FontDescriptor").is_some_and(|f| descriptors.contains(&f))
      && !entries.iter().any(|e| e.descendant == *id)
    {
      return true;
    }
  }
  false
}

fn merge_group(doc: &mut Document, ids: &[ObjectId], stats: &mut Stats) -> Result<usize, String> {
  let mut entries: Vec<Entry> = Vec::new();
  for id in ids {
    let entry = collect_entry(doc, *id)?;
    if !entries.iter().any(|e| e.descendant == entry.descendant) {
      entries.push(entry);
    }
  }
  let distinct_files: HashSet<ObjectId> = entries.iter().map(|e| e.file).collect();
  if entries.len() < 2 || distinct_files.len() < 2 {
    return Ok(0);
  }
  if shared_outside(doc, &entries) {
    return Err(crate::msg!("fontmerge.shared_outside_group"));
  }
  let parsed: Vec<Parsed> = entries
    .iter()
    .map(|e| parse_font(&e.font).ok_or(crate::msg!("fontmerge.not_truetype")))
    .collect::<Result<_, _>>()?;
  for (entry, p) in entries.iter_mut().zip(&parsed) {
    if entry.cid_map.is_empty() {
      entry.cid_map = (0..p.1.len().min(0x10000) as u16).collect();
    }
  }
  let (merged_font, new_maps) = build_merged(&parsed, &entries)?;
  let new_len = flate(&merged_font).len() + new_maps.iter().map(|m| flate(m).len()).sum::<usize>();
  let mut counted: HashSet<ObjectId> = HashSet::new();
  let file_len = |doc: &Document, id: ObjectId| {
    doc
      .objects
      .get(&id)
      .and_then(|o| o.as_stream().ok())
      .map_or(0, |s| s.content.len())
  };
  let old_len: usize = entries
    .iter()
    .map(|e| {
      if counted.insert(e.file) {
        e.old_len
      } else {
        e.old_len - file_len(doc, e.file)
      }
    })
    .sum();
  if new_len >= old_len {
    return Err(crate::msg!("fontmerge.not_smaller", old_len, new_len));
  }
  let target_file = entries[0].file;
  let merged_len = merged_font.len();
  if let Some(stream) = doc
    .objects
    .get_mut(&target_file)
    .and_then(|o| o.as_stream_mut().ok())
  {
    stream.set_plain_content(merged_font);
    stream.dict.set("Length1", merged_len as i64);
  }
  for entry in &entries {
    if entry.file != target_file
      && let Some(d) = doc.objects.get_mut(&entry.descriptor).and_then(dict_of_mut)
    {
      d.set("FontFile2", Object::Reference(target_file));
    }
  }
  for (entry, map) in entries.iter().zip(new_maps) {
    let map_id = doc.add_object(Stream::new(Dictionary::new(), map));
    if let Some(d) = doc.objects.get_mut(&entry.descendant).and_then(dict_of_mut) {
      d.set("CIDToGIDMap", Object::Reference(map_id));
    }
  }
  stats.font_bytes_saved += old_len as i64 - new_len as i64;
  Ok(entries.len())
}

fn parse_font(font: &[u8]) -> Option<Parsed> {
  if font.get(0..4) != Some(b"\x00\x01\x00\x00".as_slice())
    && font.get(0..4) != Some(b"true".as_slice())
  {
    return None;
  }
  let num_tables = be16(font, 4)? as usize;
  let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
  for i in 0..num_tables {
    let off = 12 + i * 16;
    let tag: [u8; 4] = font.get(off..off + 4)?.try_into().ok()?;
    let table_off = be32(font, off + 8)? as usize;
    let table_len = be32(font, off + 12)? as usize;
    tables.insert(tag, font.get(table_off..table_off + table_len)?.to_vec());
  }
  let head = tables.get(b"head")?;
  let loca_format = i16::from_be_bytes([*head.get(50)?, *head.get(51)?]);
  let num_glyphs = be16(tables.get(b"maxp")?, 4)? as usize;
  let num_h = be16(tables.get(b"hhea")?, 34)? as usize;
  if num_glyphs == 0 || num_h == 0 || num_h > num_glyphs {
    return None;
  }
  let loca_raw = tables.get(b"loca")?;
  let loca: Vec<usize> = if loca_format == 0 {
    loca_raw
      .as_chunks::<2>()
      .0
      .iter()
      .map(|p| u16::from_be_bytes(*p) as usize * 2)
      .collect()
  } else {
    loca_raw
      .as_chunks::<4>()
      .0
      .iter()
      .map(|p| u32::from_be_bytes(*p) as usize)
      .collect()
  };
  if loca.len() < num_glyphs + 1 {
    return None;
  }
  let glyf = tables.get(b"glyf")?;
  let hmtx = tables.get(b"hmtx")?;
  let mut glyphs = Vec::with_capacity(num_glyphs);
  for gid in 0..num_glyphs {
    let (start, end) = (loca[gid], loca[gid + 1]);
    if end < start || end > glyf.len() {
      return None;
    }
    let data = glyf[start..end].to_vec();
    let adv = be16(hmtx, gid.min(num_h - 1) * 4)?;
    let lsb_off = if gid < num_h {
      gid * 4 + 2
    } else {
      num_h * 4 + (gid - num_h) * 2
    };
    let lsb = i16::from_be_bytes([*hmtx.get(lsb_off)?, *hmtx.get(lsb_off + 1)?]);
    glyphs.push((data, adv, lsb));
  }
  Some((tables, glyphs))
}

struct Merger<'a> {
  parsed: &'a [Parsed],
  glyphs: Vec<(Vec<u8>, u16, i16)>,
  index: HashMap<(Vec<u8>, u16, i16), u16>,
  memo: HashMap<(usize, u16), u16>,
}

impl Merger<'_> {
  fn add(&mut self, font: usize, gid: u16, depth: usize) -> Result<u16, String> {
    if depth > 16 {
      return Err(crate::msg!("fontmerge.composite_too_deep"));
    }
    if let Some(&new) = self.memo.get(&(font, gid)) {
      return Ok(new);
    }
    let (data, adv, lsb) = self
      .parsed
      .get(font)
      .and_then(|p| p.1.get(gid as usize))
      .cloned()
      .ok_or(crate::msg!("fontmerge.gid_out_of_range"))?;
    let normalized = self.normalize(font, &data, depth)?;
    let key = (normalized, adv, lsb);
    let new = match self.index.get(&key) {
      Some(&id) => id,
      None => {
        if self.glyphs.len() >= 0x10000 {
          return Err(crate::msg!("fontmerge.too_many_glyphs"));
        }
        let id = self.glyphs.len() as u16;
        self.glyphs.push(key.clone());
        self.index.insert(key, id);
        id
      }
    };
    self.memo.insert((font, gid), new);
    Ok(new)
  }

  fn normalize(&mut self, font: usize, data: &[u8], depth: usize) -> Result<Vec<u8>, String> {
    if data.len() < 10 {
      return Ok(data.to_vec());
    }
    let contours = i16::from_be_bytes([data[0], data[1]]);
    if contours >= 0 {
      return Ok(data.to_vec());
    }
    let mut out = data.to_vec();
    let mut pos = 10usize;
    loop {
      let flags = be16(&out, pos).ok_or(crate::msg!("fontmerge.composite_broken"))?;
      let component = be16(&out, pos + 2).ok_or(crate::msg!("fontmerge.composite_broken"))?;
      let new = self.add(font, component, depth + 1)?;
      out[pos + 2..pos + 4].copy_from_slice(&new.to_be_bytes());
      pos += 4 + if flags & 1 != 0 { 4 } else { 2 };
      pos += match flags & 0x00c8 {
        0x0008 => 2,
        0x0040 => 4,
        0x0080 => 8,
        _ => 0,
      };
      if flags & 0x0020 == 0 {
        break;
      }
      if pos >= out.len() {
        return Err(crate::msg!("fontmerge.composite_broken"));
      }
    }
    Ok(out)
  }
}

fn build_merged(parsed: &[Parsed], entries: &[Entry]) -> Result<(Vec<u8>, Vec<Vec<u8>>), String> {
  let mut merger = Merger {
    parsed,
    glyphs: Vec::new(),
    index: HashMap::new(),
    memo: HashMap::new(),
  };
  merger.add(0, 0, 0)?;
  let mut new_maps: Vec<Vec<u8>> = Vec::new();
  for (i, entry) in entries.iter().enumerate() {
    let mut map = vec![0u8; entry.cid_map.len() * 2];
    for (cid, &old_gid) in entry.cid_map.iter().enumerate() {
      if old_gid == 0 && cid != 0 {
        continue;
      }
      let new_gid = merger.add(i, old_gid, 0)?;
      map[cid * 2..cid * 2 + 2].copy_from_slice(&new_gid.to_be_bytes());
    }
    new_maps.push(map);
  }
  Ok((assemble_font(parsed, &merger.glyphs)?, new_maps))
}

fn checksum(data: &[u8]) -> u32 {
  let (chunks, rest) = data.as_chunks::<4>();
  let mut last = [0u8; 4];
  last[..rest.len()].copy_from_slice(rest);
  chunks.iter().fold(u32::from_be_bytes(last), |s, c| {
    s.wrapping_add(u32::from_be_bytes(*c))
  })
}

fn assemble_font(parsed: &[Parsed], glyphs: &[(Vec<u8>, u16, i16)]) -> Result<Vec<u8>, String> {
  let first = &parsed[0];
  for tag in [
    b"GPOS", b"GSUB", b"GDEF", b"kern", b"vmtx", b"vhea", b"CFF ",
  ] {
    if parsed.iter().any(|p| p.0.contains_key(tag)) {
      return Err(crate::msg!(
        "fontmerge.table_present",
        String::from_utf8_lossy(tag)
      ));
    }
  }
  let upem = |p: &Parsed| p.0.get(b"head").and_then(|h| be16(h, 18));
  if parsed.iter().any(|p| upem(p) != upem(first)) {
    return Err(crate::msg!("fontmerge.units_per_em_differs"));
  }
  for tag in [b"fpgm", b"prep", b"cvt ", b"gasp", b"OS/2"] {
    if parsed.iter().any(|p| p.0.get(tag) != first.0.get(tag)) {
      return Err(crate::msg!(
        "fontmerge.table_differs",
        String::from_utf8_lossy(tag)
      ));
    }
  }
  let mut tables: BTreeMap<[u8; 4], Vec<u8>> = BTreeMap::new();
  for (tag, data) in &first.0 {
    match tag {
      b"glyf" | b"loca" | b"hmtx" | b"cmap" | b"DSIG" | b"hdmx" | b"VDMX" | b"LTSH" => None,
      b"post" => {
        let mut post = vec![0u8; 32];
        post[..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
        if data.len() >= 32 {
          post[4..32].copy_from_slice(&data[4..32]);
        }
        tables.insert(*tag, post)
      }
      b"name" | b"head" | b"maxp" | b"hhea" => tables.insert(*tag, data.clone()),
      _ => {
        if parsed.iter().any(|p| p.0.get(tag) != Some(data)) {
          return Err(crate::msg!(
            "fontmerge.table_differs",
            String::from_utf8_lossy(tag)
          ));
        }
        tables.insert(*tag, data.clone())
      }
    };
  }
  let mut glyf: Vec<u8> = Vec::new();
  let mut loca: Vec<u8> = Vec::new();
  let mut hmtx: Vec<u8> = Vec::new();
  for (data, adv, lsb) in glyphs {
    loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
    glyf.extend_from_slice(data);
    while !glyf.len().is_multiple_of(4) {
      glyf.push(0);
    }
    hmtx.extend_from_slice(&adv.to_be_bytes());
    hmtx.extend_from_slice(&lsb.to_be_bytes());
  }
  loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
  tables.insert(*b"glyf", glyf);
  tables.insert(*b"loca", loca);
  tables.insert(*b"hmtx", hmtx);
  if let Some(head) = tables.get_mut(b"head")
    && head.len() >= 54
  {
    head[8..12].copy_from_slice(&[0, 0, 0, 0]); // checkSumAdjustment comes later
    head[50..52].copy_from_slice(&1i16.to_be_bytes()); // loca is in long format
  }
  if let Some(maxp) = tables.get_mut(b"maxp")
    && maxp.len() >= 6
  {
    maxp[4..6].copy_from_slice(&(glyphs.len() as u16).to_be_bytes());
  }
  if let Some(hhea) = tables.get_mut(b"hhea")
    && hhea.len() >= 36
  {
    let max_adv = glyphs.iter().map(|g| g.1).max().unwrap_or(0);
    hhea[10..12].copy_from_slice(&max_adv.to_be_bytes());
    hhea[34..36].copy_from_slice(&(glyphs.len() as u16).to_be_bytes());
  }
  let n = tables.len();
  let pow = 1usize << (usize::BITS - n.leading_zeros() - 1);
  let mut out: Vec<u8> = Vec::new();
  out.extend_from_slice(&[0, 1, 0, 0]);
  out.extend_from_slice(&(n as u16).to_be_bytes());
  out.extend_from_slice(&((pow * 16) as u16).to_be_bytes());
  out.extend_from_slice(&((usize::BITS - n.leading_zeros() - 1) as u16).to_be_bytes());
  out.extend_from_slice(&((n * 16 - pow * 16) as u16).to_be_bytes());
  let records = out.len();
  out.resize(records + n * 16, 0);
  let mut head_pos = None;
  for (i, (tag, data)) in tables.iter().enumerate() {
    while !out.len().is_multiple_of(4) {
      out.push(0);
    }
    let offset = out.len();
    if tag == b"head" {
      head_pos = Some(offset);
    }
    out.extend_from_slice(data);
    let rec = records + i * 16;
    out[rec..rec + 4].copy_from_slice(tag);
    out[rec + 4..rec + 8].copy_from_slice(&checksum(data).to_be_bytes());
    out[rec + 8..rec + 12].copy_from_slice(&(offset as u32).to_be_bytes());
    out[rec + 12..rec + 16].copy_from_slice(&(data.len() as u32).to_be_bytes());
  }
  if let Some(pos) = head_pos {
    let adjustment = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
    out[pos + 8..pos + 12].copy_from_slice(&adjustment.to_be_bytes());
  }
  Ok(out)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn glyph(seed: u8) -> Vec<u8> {
    let mut g = vec![0, 1, 0, 0, 0, 0, 0, 10, 0, 10];
    g.extend_from_slice(&[seed; 8]);
    g
  }

  fn make_font(glyphs: &[(Vec<u8>, u16)]) -> Vec<u8> {
    let tables = [
      (*b"head", vec![0u8; 54]),
      (*b"hhea", vec![0u8; 36]),
      (*b"maxp", vec![0u8; 32]),
    ];
    let parsed: Parsed = (
      tables.into_iter().collect(),
      glyphs.iter().map(|(g, a)| (g.clone(), *a, 0)).collect(),
    );
    assemble_font(std::slice::from_ref(&parsed), &parsed.1).unwrap()
  }

  #[test]
  fn subset_tag_stripped() {
    assert_eq!(strip_subset_tag(b"ABCDEF+ArialMT"), b"ArialMT");
    assert_eq!(strip_subset_tag(b"ArialMT"), b"ArialMT");
    assert_eq!(strip_subset_tag(b"abcdef+ArialMT"), b"abcdef+ArialMT");
  }

  #[test]
  fn shared_glyphs_deduplicated() {
    let font_a = make_font(&[(glyph(0), 500), (glyph(1), 600), (glyph(2), 700)]);
    let font_b = make_font(&[(glyph(0), 500), (glyph(1), 600), (glyph(3), 800)]);
    let parsed = vec![parse_font(&font_a).unwrap(), parse_font(&font_b).unwrap()];
    let entry = |cid_map: Vec<u16>| Entry {
      descendant: (0, 0),
      descriptor: (0, 0),
      file: (0, 0),
      cid_map,
      font: Vec::new(),
      old_len: 0,
    };
    let entries = vec![entry(vec![0, 1, 2]), entry(vec![0, 1, 2])];
    let (merged, maps) = build_merged(&parsed, &entries).unwrap();
    let reparsed = parse_font(&merged).unwrap();
    assert_eq!(reparsed.1.len(), 4);
    assert_eq!(maps[0][2..4], maps[1][2..4]);
    assert_ne!(maps[0][4..6], maps[1][4..6]);
  }
}
