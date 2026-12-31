// ---------- 素のCFF (CIDFontType0C) の解析とサブセット化 ----------
//
// Adobe Technical Note #5176 (CFF) と #5177 (Type2 CharString) に従う。
// CID-keyed CFF (Top DICT に ROS があるもの) だけを対象とし、
// 使用グリフと .notdef、到達可能なサブルーチンだけを残して組み立て直す。
// CID 自体は変えないため、ページ側の文字列や ToUnicode、/W はそのまま使える。

pub(crate) type Res<T> = Result<T, String>;

/// DICT の1項目。置き換えない項目は元のバイト列をそのまま保つ。
#[derive(Clone)]
pub(crate) struct DictEntry {
  pub(crate) operands: Vec<Operand>,
  pub(crate) op: Vec<u8>,
}

#[derive(Clone)]
pub(crate) enum Operand {
  Raw(Vec<u8>),
  Int(i32),
}

impl Operand {
  pub(crate) fn value(&self) -> Option<i32> {
    match self {
      Operand::Int(v) => Some(*v),
      Operand::Raw(b) => dict_number(b),
    }
  }
  fn encode(&self, out: &mut Vec<u8>) {
    match self {
      // オフセットは常に5バイト形式にし、配置計算を1回で済ませる
      Operand::Int(v) => {
        out.push(29);
        out.extend_from_slice(&v.to_be_bytes());
      }
      Operand::Raw(b) => out.extend_from_slice(b),
    }
  }
}

fn dict_number(b: &[u8]) -> Option<i32> {
  match b.first()? {
    28 if b.len() == 3 => Some(i16::from_be_bytes([b[1], b[2]]) as i32),
    29 if b.len() == 5 => Some(i32::from_be_bytes([b[1], b[2], b[3], b[4]])),
    32..=246 if b.len() == 1 => Some(b[0] as i32 - 139),
    247..=250 if b.len() == 2 => Some((b[0] as i32 - 247) * 256 + b[1] as i32 + 108),
    251..=254 if b.len() == 2 => Some(-(b[0] as i32 - 251) * 256 - b[1] as i32 - 108),
    _ => None,
  }
}

pub(crate) fn parse_dict(data: &[u8]) -> Res<Vec<DictEntry>> {
  let mut entries = Vec::new();
  let mut operands: Vec<Operand> = Vec::new();
  let mut i = 0;
  while i < data.len() {
    let b = data[i];
    match b {
      28 => {
        operands.push(Operand::Raw(
          data.get(i..i + 3).ok_or("DICTが途中で終わる")?.to_vec(),
        ));
        i += 3;
      }
      29 => {
        operands.push(Operand::Raw(
          data.get(i..i + 5).ok_or("DICTが途中で終わる")?.to_vec(),
        ));
        i += 5;
      }
      30 => {
        // 実数 (BCD)。終端の 0xf を含むニブルまで読み飛ばす
        let start = i;
        i += 1;
        loop {
          let byte = *data.get(i).ok_or("DICTの実数が途中で終わる")?;
          i += 1;
          if byte >> 4 == 0xf || byte & 0xf == 0xf {
            break;
          }
        }
        operands.push(Operand::Raw(data[start..i].to_vec()));
      }
      32..=254 => {
        let len = if b >= 247 { 2 } else { 1 };
        operands.push(Operand::Raw(
          data.get(i..i + len).ok_or("DICTが途中で終わる")?.to_vec(),
        ));
        i += len;
      }
      12 => {
        let op2 = *data.get(i + 1).ok_or("DICTが途中で終わる")?;
        entries.push(DictEntry {
          operands: std::mem::take(&mut operands),
          op: vec![12, op2],
        });
        i += 2;
      }
      0..=21 => {
        entries.push(DictEntry {
          operands: std::mem::take(&mut operands),
          op: vec![b],
        });
        i += 1;
      }
      _ => return Err(format!("DICTに未知のバイト {b} がある")),
    }
  }
  if !operands.is_empty() {
    return Err("DICTの末尾に演算子がない".into());
  }
  Ok(entries)
}

pub(crate) fn encode_dict(entries: &[DictEntry]) -> Vec<u8> {
  let mut out = Vec::new();
  for e in entries {
    for o in &e.operands {
      o.encode(&mut out);
    }
    out.extend_from_slice(&e.op);
  }
  out
}

pub(crate) fn entry<'a>(entries: &'a [DictEntry], op: &[u8]) -> Option<&'a DictEntry> {
  entries.iter().find(|e| e.op == op)
}

pub(crate) fn entry_int(entries: &[DictEntry], op: &[u8]) -> Option<i32> {
  entry(entries, op)?.operands.first()?.value()
}

/// INDEX を読み、項目と次の位置を返す。
pub(crate) fn parse_index(data: &[u8], offset: usize) -> Res<(Vec<Vec<u8>>, usize)> {
  let count = u16_at(data, offset)? as usize;
  if count == 0 {
    return Ok((Vec::new(), offset + 2));
  }
  let off_size = *data.get(offset + 2).ok_or("INDEXが途中で終わる")? as usize;
  if !(1..=4).contains(&off_size) {
    return Err("INDEXのオフセット長が不正".into());
  }
  let mut offsets = Vec::with_capacity(count + 1);
  for k in 0..=count {
    let start = offset + 3 + k * off_size;
    let bytes = data
      .get(start..start + off_size)
      .ok_or("INDEXが途中で終わる")?;
    offsets.push(bytes.iter().fold(0usize, |a, &x| a * 256 + x as usize));
  }
  let base = offset + 3 + (count + 1) * off_size - 1;
  let mut items = Vec::with_capacity(count);
  for k in 0..count {
    let (s, e) = (base + offsets[k], base + offsets[k + 1]);
    if s > e {
      return Err("INDEXのオフセットが逆転している".into());
    }
    items.push(data.get(s..e).ok_or("INDEXが範囲外を指す")?.to_vec());
  }
  Ok((items, base + offsets[count]))
}

pub(crate) fn encode_index<T: AsRef<[u8]>>(items: &[T]) -> Vec<u8> {
  let mut out = Vec::new();
  out.extend_from_slice(&(items.len() as u16).to_be_bytes());
  if items.is_empty() {
    return out;
  }
  let total: usize = items.iter().map(|i| i.as_ref().len()).sum();
  let off_size = if total + 1 < 256 {
    1
  } else if total + 1 < 65536 {
    2
  } else if total + 1 < 1 << 24 {
    3
  } else {
    4
  };
  out.push(off_size as u8);
  let mut pos = 1usize;
  for item in items {
    out.extend_from_slice(&pos.to_be_bytes()[8 - off_size..]);
    pos += item.as_ref().len();
  }
  out.extend_from_slice(&pos.to_be_bytes()[8 - off_size..]);
  for item in items {
    out.extend_from_slice(item.as_ref());
  }
  out
}

fn u16_at(data: &[u8], offset: usize) -> Res<u16> {
  let b = data.get(offset..offset + 2).ok_or("CFFが途中で終わる")?;
  Ok(u16::from_be_bytes([b[0], b[1]]))
}

fn predefined_charset(id: usize, glyphs: usize) -> Res<Vec<u16>> {
  let mut out = vec![0u16];
  match id {
    0 => {
      // ISOAdobe: SID 1..=228
      for sid in 1..=228u16 {
        if out.len() >= glyphs {
          break;
        }
        out.push(sid);
      }
    }
    1 => {
      // Expert charset の連続区間
      let ranges: &[(u16, u16)] = &[
        (1, 1),
        (229, 239),
        (13, 15),
        (99, 99),
        (240, 248),
        (27, 28),
        (249, 250),
        (251, 265),
        (109, 110),
        (266, 378),
      ];
      for &(lo, hi) in ranges {
        for sid in lo..=hi {
          if out.len() >= glyphs {
            break;
          }
          out.push(sid);
        }
      }
    }
    2 => {
      // ExpertSubset charset
      let ranges: &[(u16, u16)] = &[
        (1, 1),
        (231, 232),
        (235, 238),
        (13, 15),
        (99, 99),
        (239, 248),
        (27, 28),
        (249, 251),
        (253, 255),
        (258, 259),
        (262, 264),
        (266, 266),
        (109, 110),
        (267, 270),
        (272, 272),
        (300, 302),
        (305, 305),
        (314, 315),
        (158, 158),
        (155, 155),
        (163, 163),
        (320, 326),
        (150, 150),
        (164, 164),
        (169, 169),
        (327, 346),
      ];
      for &(lo, hi) in ranges {
        for sid in lo..=hi {
          if out.len() >= glyphs {
            break;
          }
          out.push(sid);
        }
      }
    }
    _ => return Err("未知の定義済みcharset".into()),
  }
  if out.len() != glyphs {
    return Err("定義済みcharsetのグリフ数が合わない".into());
  }
  Ok(out)
}

/// charset を GID 順の CID/SID 一覧にする。先頭は .notdef (0)。
pub(crate) fn parse_charset(data: &[u8], offset: usize, glyphs: usize) -> Res<Vec<u16>> {
  if offset < 3 {
    return predefined_charset(offset, glyphs);
  }
  let format = *data.get(offset).ok_or("charsetが範囲外")?;
  let mut cids = vec![0u16];
  match format {
    0 => {
      for k in 1..glyphs {
        cids.push(u16_at(data, offset + 1 + (k - 1) * 2)?);
      }
    }
    1 | 2 => {
      let mut pos = offset + 1;
      while cids.len() < glyphs {
        let first = u16_at(data, pos)? as u32;
        let n_left = if format == 1 {
          let v = *data.get(pos + 2).ok_or("charsetが途中で終わる")? as u32;
          pos += 3;
          v
        } else {
          let v = u16_at(data, pos + 2)? as u32;
          pos += 4;
          v
        };
        for k in 0..=n_left {
          let cid = first + k;
          if cid > 0xffff {
            return Err("charsetのCIDが範囲外".into());
          }
          cids.push(cid as u16);
        }
      }
      cids.truncate(glyphs);
    }
    _ => return Err(format!("charset形式 {format} は対象外")),
  }
  if cids.len() != glyphs {
    return Err("charsetのグリフ数が合わない".into());
  }
  Ok(cids)
}

/// FDSelect を GID 順の FD 番号一覧にする。
fn parse_fdselect(data: &[u8], offset: usize, glyphs: usize) -> Res<Vec<u8>> {
  let format = *data.get(offset).ok_or("FDSelectが範囲外")?;
  match format {
    0 => {
      let bytes = data
        .get(offset + 1..offset + 1 + glyphs)
        .ok_or("FDSelectが途中で終わる")?;
      Ok(bytes.to_vec())
    }
    3 => {
      let ranges = u16_at(data, offset + 1)? as usize;
      let mut result = Vec::with_capacity(glyphs);
      for k in 0..ranges {
        let pos = offset + 3 + k * 3;
        let first = u16_at(data, pos)? as usize;
        let fd = *data.get(pos + 2).ok_or("FDSelectが途中で終わる")?;
        let next = u16_at(data, offset + 3 + (k + 1) * 3)? as usize;
        if first != result.len() || next < first || next > glyphs {
          return Err("FDSelectの範囲が不正".into());
        }
        result.resize(next, fd);
      }
      if result.len() != glyphs {
        return Err("FDSelectのグリフ数が合わない".into());
      }
      Ok(result)
    }
    _ => Err(format!("FDSelect形式 {format} は対象外")),
  }
}

pub(crate) struct CffFont {
  pub(crate) header: Vec<u8>,
  pub(crate) name_index: Vec<u8>,
  pub(crate) string_index: Vec<u8>,
  pub(crate) top: Vec<DictEntry>,
  pub(crate) global_subrs: Vec<Vec<u8>>,
  pub(crate) charstrings: Vec<Vec<u8>>,
  pub(crate) cids: Vec<u16>,
  pub(crate) fd_select: Vec<u8>,
  pub(crate) fd_dicts: Vec<Vec<DictEntry>>,
  pub(crate) private_dicts: Vec<Vec<DictEntry>>,
  pub(crate) local_subrs: Vec<Vec<Vec<u8>>>,
}

pub(crate) fn parse_cff(data: &[u8]) -> Res<CffFont> {
  if data.len() < 4 || data[0] != 1 {
    return Err("CFFのヘッダが読めない".into());
  }
  let header_size = data[2] as usize;
  if header_size < 4 || header_size > data.len() {
    return Err("CFFのヘッダ長が不正".into());
  }
  let (names, pos) = parse_index(data, header_size)?;
  if names.len() != 1 {
    return Err("CFFにフォントが複数入っている".into());
  }
  let name_index = data[header_size..pos].to_vec();
  let (tops, pos) = parse_index(data, pos)?;
  if tops.len() != 1 {
    return Err("CFFのTop DICTが1つでない".into());
  }
  let top = parse_dict(&tops[0])?;
  if entry(&top, &[12, 30]).is_none() {
    return Err("CID-keyedでないCFFは対象外".into());
  }
  if entry(&top, &[18]).is_some() {
    return Err("Top DICTにPrivateがあるCFFは対象外".into());
  }
  let (_, pos) = parse_index(data, pos)?;
  // String INDEX の直後が Global Subr INDEX。位置は String の終端から取る
  let string_start = {
    // Top DICT INDEX の終端を再計算する
    let (_, p) = parse_index(data, header_size)?;
    let (_, p) = parse_index(data, p)?;
    p
  };
  let string_index = data[string_start..pos].to_vec();
  let (global_subrs, _) = parse_index(data, pos)?;

  let charstrings_offset = entry_int(&top, &[17]).ok_or("CharStringsの位置がない")?;
  let (charstrings, _) = parse_index(data, charstrings_offset as usize)?;
  let glyphs = charstrings.len();
  if glyphs == 0 {
    return Err("グリフがないCFF".into());
  }
  let charset_offset = entry_int(&top, &[15]).ok_or("charsetの位置がない")?;
  let cids = parse_charset(data, charset_offset as usize, glyphs)?;

  let fd_array_offset = entry_int(&top, &[12, 36]).ok_or("FDArrayの位置がない")?;
  let (fd_items, _) = parse_index(data, fd_array_offset as usize)?;
  if fd_items.is_empty() || fd_items.len() > 256 {
    return Err("FDArrayの数が不正".into());
  }
  let fd_select = match entry_int(&top, &[12, 37]) {
    Some(offset) => parse_fdselect(data, offset as usize, glyphs)?,
    None if fd_items.len() == 1 => vec![0; glyphs],
    None => return Err("FDSelectの位置がない".into()),
  };
  if fd_select.iter().any(|&fd| fd as usize >= fd_items.len()) {
    return Err("FDSelectが範囲外のFDを指す".into());
  }

  let mut fd_dicts = Vec::new();
  let mut private_dicts = Vec::new();
  let mut local_subrs = Vec::new();
  for item in &fd_items {
    let dict = parse_dict(item)?;
    let private = entry(&dict, &[18]).ok_or("Font DICTにPrivateがない")?;
    let (size, offset) = match private.operands.as_slice() {
      [s, o] => (
        s.value().ok_or("Privateの長さが読めない")?,
        o.value().ok_or("Privateの位置が読めない")?,
      ),
      _ => return Err("Privateの指定が不正".into()),
    };
    let bytes = data
      .get(offset as usize..(offset + size) as usize)
      .ok_or("Private DICTが範囲外")?;
    let private_dict = parse_dict(bytes)?;
    let subrs = match entry_int(&private_dict, &[19]) {
      Some(rel) => {
        let (items, _) = parse_index(data, (offset + rel) as usize)?;
        items
      }
      None => Vec::new(),
    };
    fd_dicts.push(dict);
    private_dicts.push(private_dict);
    local_subrs.push(subrs);
  }

  Ok(CffFont {
    header: data[..header_size].to_vec(),
    name_index,
    string_index,
    top,
    global_subrs,
    charstrings,
    cids,
    fd_select,
    fd_dicts,
    private_dicts,
    local_subrs,
  })
}
