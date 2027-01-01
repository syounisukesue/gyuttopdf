use crate::cffbuild::{Call, encode_t2_int, scan_charstring, subroutine_bias};
use crate::cffread::*;
use crate::*;

// Subsetting of non-CID CFF (FontFile3 /Subtype /Type1C).
// From the Type1C referenced by a simple font (/Subtype /Type1), keep
// only the glyphs for codes used in drawing and the reachable subroutines.

struct NonCidCff {
  header: Vec<u8>,
  name_index: Vec<u8>,
  string_index: Vec<u8>,
  top: Vec<DictEntry>,
  global_subrs: Vec<Vec<u8>>,
  charstrings: Vec<Vec<u8>>,
  sids: Vec<u16>,
  encoding_codes: HashMap<u8, usize>,
  private_dict: Vec<DictEntry>,
  local_subrs: Vec<Vec<u8>>,
}

fn parse_encoding(data: &[u8], offset: usize, glyphs: usize) -> Res<HashMap<u8, usize>> {
  let mut map = HashMap::new();
  if offset < 2 {
    return Err(crate::msg!("cff_noncid.predefined_encoding_skipped"));
  }
  let fmt = *data
    .get(offset)
    .ok_or(crate::msg!("cff_noncid.encoding_out_of_range"))?
    & 0x7f;
  match fmt {
    0 => {
      let n = *data
        .get(offset + 1)
        .ok_or(crate::msg!("cff_noncid.encoding_truncated"))? as usize;
      for k in 0..n {
        let code = *data
          .get(offset + 2 + k)
          .ok_or(crate::msg!("cff_noncid.encoding_truncated"))?;
        if k + 1 < glyphs {
          map.insert(code, k + 1);
        }
      }
    }
    1 => {
      let ranges = *data
        .get(offset + 1)
        .ok_or(crate::msg!("cff_noncid.encoding_truncated"))? as usize;
      let mut gid = 1usize;
      for k in 0..ranges {
        let first = *data
          .get(offset + 2 + k * 2)
          .ok_or(crate::msg!("cff_noncid.encoding_truncated"))?;
        let n_left = *data
          .get(offset + 3 + k * 2)
          .ok_or(crate::msg!("cff_noncid.encoding_truncated"))?;
        for d in 0..=n_left {
          if gid < glyphs {
            map.insert(first.wrapping_add(d), gid);
            gid += 1;
          }
        }
      }
    }
    _ => return Err(crate::msg!("cff_noncid.unknown_encoding_format")),
  }
  Ok(map)
}

fn parse_noncid_cff(data: &[u8]) -> Res<NonCidCff> {
  if data.len() < 4 || data[0] != 1 {
    return Err(crate::msg!("cff_noncid.bad_header"));
  }
  let hsz = data[2] as usize;
  let (names, p1) = parse_index(data, hsz)?;
  if names.len() != 1 {
    return Err(crate::msg!("cff_noncid.multiple_fonts"));
  }
  let (tops, p2) = parse_index(data, p1)?;
  if tops.len() != 1 {
    return Err(crate::msg!("cff_noncid.top_dict_not_one"));
  }
  let top = parse_dict(&tops[0])?;
  if entry(&top, &[12, 30]).is_some() {
    return Err(crate::msg!("cff_noncid.cid_keyed_other_path"));
  }
  let (_, p3) = parse_index(data, p2)?;
  let (global_subrs, _) = parse_index(data, p3)?;
  let cs_off = entry_int(&top, &[17]).ok_or(crate::msg!("cff_noncid.no_charstrings"))? as usize;
  let (charstrings, _) = parse_index(data, cs_off)?;
  let glyphs = charstrings.len();
  let charset_off = entry_int(&top, &[15]).unwrap_or(0) as usize;
  let sids = parse_charset(data, charset_off, glyphs)?;
  let enc_off = entry_int(&top, &[16]).unwrap_or(0) as usize;
  let encoding_codes = parse_encoding(data, enc_off, glyphs)?;
  let priv_entry = entry(&top, &[18]).ok_or(crate::msg!("cff_noncid.no_private"))?;
  let (psize, poff) = match priv_entry.operands.as_slice() {
    [s, o] => (
      s.value()
        .ok_or(crate::msg!("cff_noncid.bad_private_length"))?,
      o.value()
        .ok_or(crate::msg!("cff_noncid.bad_private_offset"))?,
    ),
    _ => return Err(crate::msg!("cff_noncid.bad_private_form")),
  };
  let pbytes = data
    .get(poff as usize..(poff + psize) as usize)
    .ok_or(crate::msg!("cff_noncid.private_out_of_range"))?;
  let private_dict = parse_dict(pbytes)?;
  let local_subrs = match entry_int(&private_dict, &[19]) {
    Some(rel) => parse_index(data, (poff + rel) as usize)?.0,
    None => Vec::new(),
  };
  Ok(NonCidCff {
    header: data[..hsz].to_vec(),
    name_index: data[hsz..p1].to_vec(),
    string_index: data[p2..p3].to_vec(),
    top,
    global_subrs,
    charstrings,
    sids,
    encoding_codes,
    private_dict,
    local_subrs,
  })
}

fn subset_noncid_cff(font: &NonCidCff, used_codes: &BTreeSet<u8>) -> Res<Vec<u8>> {
  let mut kept: BTreeSet<usize> = BTreeSet::from([0]);
  let mut code_map: Vec<(u8, usize)> = Vec::new();
  for &c in used_codes {
    let &gid = font
      .encoding_codes
      .get(&c)
      .ok_or(crate::msg!("cff_noncid.code_not_in_encoding"))?;
    kept.insert(gid);
    code_map.push((c, gid));
  }
  if kept.len() >= font.charstrings.len() {
    return Err(crate::msg!("cff_noncid.no_glyphs_to_remove"));
  }
  let (mut kept_local, mut kept_global) = (BTreeSet::new(), BTreeSet::new());
  let mut queue: Vec<(bool, usize)> = Vec::new();
  let enqueue = |calls: Vec<Call>,
                 is_local_ctx: bool,
                 kept_local: &mut BTreeSet<usize>,
                 kept_global: &mut BTreeSet<usize>,
                 queue: &mut Vec<(bool, usize)>|
   -> Res<()> {
    for c in calls {
      match c {
        Call::Local(idx, _) => {
          if !is_local_ctx {
            return Err(crate::msg!("cff_noncid.global_calls_local"));
          }
          if kept_local.insert(idx) {
            queue.push((true, idx));
          }
        }
        Call::Global(idx, _) => {
          if kept_global.insert(idx) {
            queue.push((false, idx));
          }
        }
      }
    }
    Ok(())
  };
  for &gid in &kept {
    let calls = scan_charstring(
      &font.charstrings[gid],
      font.local_subrs.len(),
      font.global_subrs.len(),
    )?;
    enqueue(calls, true, &mut kept_local, &mut kept_global, &mut queue)?;
  }
  while let Some((is_local, idx)) = queue.pop() {
    let (body, lc) = if is_local {
      (&font.local_subrs[idx], font.local_subrs.len())
    } else {
      (&font.global_subrs[idx], 0)
    };
    let calls = scan_charstring(body, lc, font.global_subrs.len())?;
    enqueue(
      calls,
      is_local,
      &mut kept_local,
      &mut kept_global,
      &mut queue,
    )?;
  }
  let local_map: HashMap<usize, usize> = kept_local
    .iter()
    .enumerate()
    .map(|(n, o)| (*o, n))
    .collect();
  let global_map: HashMap<usize, usize> = kept_global
    .iter()
    .enumerate()
    .map(|(n, o)| (*o, n))
    .collect();
  let rewrite = |body: &[u8], lc: usize| -> Res<Vec<u8>> {
    let calls = scan_charstring(body, lc, font.global_subrs.len())?;
    let (mut out, mut pos) = (Vec::with_capacity(body.len()), 0usize);
    for c in calls {
      let (ni, r, bias) = match c {
        Call::Local(o, r) => (local_map[&o] as i32, r, subroutine_bias(kept_local.len())),
        Call::Global(o, r) => (global_map[&o] as i32, r, subroutine_bias(kept_global.len())),
      };
      out.extend_from_slice(&body[pos..r.start]);
      encode_t2_int(&mut out, ni - bias);
      pos = r.end;
    }
    out.extend_from_slice(&body[pos..]);
    Ok(out)
  };
  let new_global: Vec<Vec<u8>> = kept_global
    .iter()
    .map(|&o| rewrite(&font.global_subrs[o], 0))
    .collect::<Res<_>>()?;
  let new_local: Vec<Vec<u8>> = kept_local
    .iter()
    .map(|&o| rewrite(&font.local_subrs[o], font.local_subrs.len()))
    .collect::<Res<_>>()?;
  let new_cs: Vec<Vec<u8>> = kept
    .iter()
    .map(|&g| rewrite(&font.charstrings[g], font.local_subrs.len()))
    .collect::<Res<_>>()?;

  let gid_to_new: HashMap<usize, usize> = kept.iter().enumerate().map(|(n, g)| (*g, n)).collect();
  let mut charset = vec![0u8];
  for &g in kept.iter().skip(1) {
    charset.extend_from_slice(&font.sids[g].to_be_bytes());
  }
  let mut enc_codes_by_new = vec![0u8; kept.len()];
  for (code, old_gid) in code_map {
    if let Some(&ng) = gid_to_new.get(&old_gid) {
      enc_codes_by_new[ng] = code;
    }
  }
  let mut encoding = vec![0u8, (kept.len() - 1) as u8];
  encoding.extend_from_slice(&enc_codes_by_new[1..]);

  let mut priv_entries: Vec<DictEntry> = font
    .private_dict
    .iter()
    .filter(|e| e.op != [19])
    .cloned()
    .collect();
  if !new_local.is_empty() {
    priv_entries.push(DictEntry {
      operands: vec![Operand::Int(0)],
      op: vec![19],
    });
  }
  let priv_size = encode_dict(&priv_entries).len();
  let global_idx = encode_index(&new_global);
  let cs_idx = encode_index(&new_cs);
  let local_idx = encode_index(&new_local);

  let build_top = |cs_off: i32, enc_off: i32, ch_off: i32, pr_off: i32| {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    for e in &font.top {
      let rep = match e.op.as_slice() {
        [15] => Some(vec![Operand::Int(cs_off)]),
        [16] => Some(vec![Operand::Int(enc_off)]),
        [17] => Some(vec![Operand::Int(ch_off)]),
        [18] => Some(vec![Operand::Int(priv_size as i32), Operand::Int(pr_off)]),
        _ => None,
      };
      seen.insert(e.op.clone());
      entries.push(DictEntry {
        operands: rep.unwrap_or_else(|| e.operands.clone()),
        op: e.op.clone(),
      });
    }
    for (op, ops) in [
      (vec![15], vec![Operand::Int(cs_off)]),
      (vec![16], vec![Operand::Int(enc_off)]),
      (vec![17], vec![Operand::Int(ch_off)]),
      (
        vec![18],
        vec![Operand::Int(priv_size as i32), Operand::Int(pr_off)],
      ),
    ] {
      if !seen.contains(&op) {
        entries.push(DictEntry { operands: ops, op });
      }
    }
    entries
  };
  let top_len = encode_index(&[encode_dict(&build_top(0, 0, 0, 0))]).len();
  let mut pos = font.header.len() + font.name_index.len() + top_len + font.string_index.len();
  pos += global_idx.len();
  let charset_off = pos;
  pos += charset.len();
  let enc_off = pos;
  pos += encoding.len();
  let cs_off = pos;
  pos += cs_idx.len();
  let priv_off = pos;
  if !new_local.is_empty() {
    for e in &mut priv_entries {
      if e.op == [19] {
        e.operands = vec![Operand::Int(priv_size as i32)];
      }
    }
  }
  let mut out = Vec::with_capacity(pos + priv_size + local_idx.len());
  out.extend_from_slice(&font.header);
  out.extend_from_slice(&font.name_index);
  out.extend_from_slice(&encode_index(&[encode_dict(&build_top(
    charset_off as i32,
    enc_off as i32,
    cs_off as i32,
    priv_off as i32,
  ))]));
  out.extend_from_slice(&font.string_index);
  out.extend_from_slice(&global_idx);
  out.extend_from_slice(&charset);
  out.extend_from_slice(&encoding);
  out.extend_from_slice(&cs_idx);
  out.extend_from_slice(&encode_dict(&priv_entries));
  if !new_local.is_empty() {
    out.extend_from_slice(&local_idx);
  }
  let _ = parse_noncid_cff(&out)?;
  Ok(out)
}

pub(crate) fn subset_noncid_cff_fonts(
  doc: &mut Document,
  contexts: &[Context],
  subset_form_fonts: bool,
  stats: &mut Stats,
) -> usize {
  let Ok(form_fonts) = collect_form_fonts(doc) else {
    return 0;
  };
  let mut used: HashMap<ObjectId, BTreeSet<u8>> = HashMap::new();
  let mut last_page = None;
  let mut last_font = None;
  for ctx in contexts {
    if ctx.page != last_page {
      last_font = None;
      last_page = ctx.page;
    }
    let Some(ops) = parse_content(doc, ctx.stream_id) else {
      return 0;
    };
    let fonts = resource_map(doc, ctx.resources.as_ref(), b"Font");
    let mut current = last_font;
    for op in &ops {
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
          if let (Some(fid), Some(b)) = (current, op.operands.iter().find_map(|o| o.as_str().ok()))
          {
            used.entry(fid).or_default().extend(b.iter().copied());
          }
        }
        "TJ" => {
          if let (Some(fid), Some(arr)) =
            (current, op.operands.first().and_then(|o| o.as_array().ok()))
          {
            for item in arr {
              if let Ok(b) = item.as_str() {
                used.entry(fid).or_default().extend(b.iter().copied());
              }
            }
          }
        }
        _ => {}
      }
    }
    last_font = current;
  }
  let mut by_file: BTreeMap<ObjectId, (usize, BTreeSet<u8>)> = BTreeMap::new();
  let mut ineligible: HashSet<ObjectId> = HashSet::new();
  for (&fid, obj) in &doc.objects {
    let Some(dict) = dict_of(obj) else { continue };
    if get_name(doc, dict, b"Subtype") != Some(b"Type1".as_slice()) {
      continue;
    }
    let Some(desc) = get(doc, dict, b"FontDescriptor").and_then(dict_of) else {
      continue;
    };
    let Ok(file_id) = desc.get(b"FontFile3").and_then(|o| o.as_reference()) else {
      continue;
    };
    let Some(stream) = doc.objects.get(&file_id).and_then(|o| o.as_stream().ok()) else {
      continue;
    };
    if get_name(doc, &stream.dict, b"Subtype") != Some(b"Type1C".as_slice()) {
      continue;
    }
    if !subset_form_fonts && form_fonts.contains_key(&fid) {
      ineligible.insert(file_id);
      continue;
    }
    if dict.has(b"Encoding") {
      ineligible.insert(file_id);
      continue;
    }
    let Some(codes) = used.get(&fid).filter(|c| !c.is_empty()) else {
      ineligible.insert(file_id);
      continue;
    };
    let entry = by_file.entry(file_id).or_default();
    entry.0 += 1;
    entry.1.extend(codes.iter().copied());
  }
  let mut done = 0;
  for (file_id, (count, codes)) in by_file {
    if ineligible.contains(&file_id) {
      continue;
    }
    let Some(stream) = doc.objects.get(&file_id).and_then(|o| o.as_stream().ok()) else {
      continue;
    };
    let orig_len = stream.content.len();
    let Ok(plain) = decompress_stream_limited(stream, MAX_STREAM_DECOMPRESSED_BYTES) else {
      continue;
    };
    let Ok(subset) = parse_noncid_cff(&plain).and_then(|f| subset_noncid_cff(&f, &codes)) else {
      continue;
    };
    let new_len = flate(&subset).len();
    if new_len >= orig_len {
      continue;
    }
    if let Some(s) = doc
      .objects
      .get_mut(&file_id)
      .and_then(|o| o.as_stream_mut().ok())
    {
      s.set_plain_content(subset);
      s.dict.remove(b"Length1");
      stats.fonts_subset += count;
      stats.font_bytes_saved += orig_len as i64 - new_len as i64;
      done += count;
    }
  }
  done
}
