use crate::*;

// TrueType hinting removal.
//
// Japanese Windows fonts (Yu Gothic, MS Gothic, and the like) carry
// large per-glyph instructions that still take space after subsetting.
// They exist for grid fitting at low resolutions and barely matter for
// printing or high-resolution display. Dropping them can make small text
// look thinner and grayer, so this runs only when explicitly requested.

const DROP_TABLES: &[&[u8; 4]] = &[
  b"fpgm", b"prep", b"cvt ", b"gasp", b"VDMX", b"hdmx", b"LTSH",
];

fn table_checksum(data: &[u8]) -> u32 {
  let mut sum: u32 = 0;
  let (chunks, rest) = data.as_chunks::<4>();
  for chunk in chunks {
    sum = sum.wrapping_add(u32::from_be_bytes(*chunk));
  }
  if !rest.is_empty() {
    let mut last = [0u8; 4];
    last[..rest.len()].copy_from_slice(rest);
    sum = sum.wrapping_add(u32::from_be_bytes(last));
  }
  sum
}

/// Build a glyf table with glyph instructions removed.
fn strip_glyph_instructions(glyf: &[u8], loca: &[u32]) -> Option<Vec<u8>> {
  let mut out: Vec<u8> = Vec::with_capacity(glyf.len());
  let mut new_loca: Vec<u32> = Vec::with_capacity(loca.len());
  for pair in loca.windows(2) {
    new_loca.push(out.len() as u32);
    let (start, end) = (pair[0] as usize, pair[1] as usize);
    if start >= end {
      continue; // empty glyph
    }
    let glyph = glyf.get(start..end)?;
    let stripped = strip_one_glyph(glyph)?;
    out.extend_from_slice(&stripped);
    while !out.len().is_multiple_of(4) {
      out.push(0);
    }
  }
  new_loca.push(out.len() as u32);
  // The caller rewrites loca, so instead of returning it alongside glyf
  // or fetching it through a separate function, it is appended after out
  // and returned concatenated (the caller splits it off).
  let loca_bytes: Vec<u8> = new_loca.iter().flat_map(|v| v.to_be_bytes()).collect();
  out.extend_from_slice(&loca_bytes);
  Some(out)
}

fn strip_one_glyph(glyph: &[u8]) -> Option<Vec<u8>> {
  if glyph.len() < 10 {
    return Some(glyph.to_vec());
  }
  let contours = i16::from_be_bytes([glyph[0], glyph[1]]);
  if contours >= 0 {
    // Simple glyph: instruction length and instructions follow the end-point array
    let ins_len_off = 10 + contours as usize * 2;
    let ins_len = be16(glyph, ins_len_off)? as usize;
    if ins_len == 0 {
      return Some(glyph.to_vec());
    }
    let mut out = Vec::with_capacity(glyph.len() - ins_len);
    out.extend_from_slice(&glyph[..ins_len_off]);
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(glyph.get(ins_len_off + 2 + ins_len..)?);
    Some(out)
  } else {
    // Composite glyph: walk the components and drop instructions if present
    let mut pos = 10;
    let mut has_instructions = false;
    loop {
      let flags = be16(glyph, pos)?;
      pos += 4; // flags + glyphIndex
      pos += if flags & 0x0001 != 0 { 4 } else { 2 }; // arguments
      if flags & 0x0008 != 0 {
        pos += 2; // scale
      } else if flags & 0x0040 != 0 {
        pos += 4; // x/y scale
      } else if flags & 0x0080 != 0 {
        pos += 8; // 2x2
      }
      if flags & 0x0100 != 0 {
        has_instructions = true;
      }
      if flags & 0x0020 == 0 {
        break;
      }
    }
    if !has_instructions {
      return Some(glyph.to_vec());
    }
    let ins_len = be16(glyph, pos)? as usize;
    let mut out = Vec::with_capacity(glyph.len() - ins_len - 2);
    out.extend_from_slice(&glyph[..pos]);
    out.extend_from_slice(glyph.get(pos + 2 + ins_len..)?);
    Some(out)
  }
}

/// Build a font with hinting-related tables and glyph instructions dropped.
/// None for anything but TrueType (glyf).
pub(crate) fn strip_hinting(font: &[u8]) -> Option<Vec<u8>> {
  if font.get(0..4) != Some(b"\x00\x01\x00\x00".as_slice())
    && font.get(0..4) != Some(b"true".as_slice())
  {
    return None;
  }
  let num_tables = be16(font, 4)? as usize;
  let mut tables: Vec<([u8; 4], Vec<u8>)> = Vec::new();
  let mut loca_format = 0i16;
  let mut glyf_data: Option<Vec<u8>> = None;
  let mut loca_data: Option<Vec<u8>> = None;
  for i in 0..num_tables {
    let off = 12 + i * 16;
    let tag: [u8; 4] = font.get(off..off + 4)?.try_into().ok()?;
    let table_off = be32(font, off + 8)? as usize;
    let table_len = be32(font, off + 12)? as usize;
    let data = font.get(table_off..table_off + table_len)?.to_vec();
    if &tag == b"head" {
      loca_format = i16::from_be_bytes([*data.get(50)?, *data.get(51)?]);
    }
    match &tag {
      b"glyf" => glyf_data = Some(data),
      b"loca" => loca_data = Some(data),
      _ if DROP_TABLES.contains(&&tag) => {}
      _ => tables.push((tag, data)),
    }
  }
  let glyf = glyf_data?;
  let loca_raw = loca_data?;
  let loca: Vec<u32> = if loca_format == 0 {
    loca_raw
      .as_chunks::<2>()
      .0
      .iter()
      .map(|p| u16::from_be_bytes([p[0], p[1]]) as u32 * 2)
      .collect()
  } else {
    loca_raw
      .as_chunks::<4>()
      .0
      .iter()
      .map(|p| u32::from_be_bytes([p[0], p[1], p[2], p[3]]))
      .collect()
  };
  let combined = strip_glyph_instructions(&glyf, &loca)?;
  let loca_len = loca.len() * 4;
  let (new_glyf, new_loca) = combined.split_at(combined.len() - loca_len);
  tables.push((*b"glyf", new_glyf.to_vec()));
  tables.push((*b"loca", new_loca.to_vec()));
  // Set head indexToLocFormat to long (1); checkSumAdjustment is filled in later
  for (tag, data) in tables.iter_mut() {
    if tag == b"head" && data.len() >= 54 {
      data[50] = 0;
      data[51] = 1;
      data[8..12].copy_from_slice(&[0, 0, 0, 0]);
    }
    if tag == b"maxp" && data.len() >= 32 {
      // maxZones=1, maxSizeOfInstructions=0
      data[26..28].copy_from_slice(&1u16.to_be_bytes());
      data[30..32].copy_from_slice(&0u16.to_be_bytes());
    }
  }
  tables.sort_by_key(|(tag, _)| *tag);

  // Assemble the offset table and table records
  let n = tables.len();
  let search_range = 16 * (1usize << (usize::BITS - n.leading_zeros() - 1));
  let entry_selector = (usize::BITS - n.leading_zeros() - 1) as u16;
  let range_shift = n * 16 - search_range;
  let mut out: Vec<u8> = Vec::new();
  out.extend_from_slice(&font[0..4]);
  out.extend_from_slice(&(n as u16).to_be_bytes());
  out.extend_from_slice(&(search_range as u16).to_be_bytes());
  out.extend_from_slice(&entry_selector.to_be_bytes());
  out.extend_from_slice(&(range_shift as u16).to_be_bytes());
  let records_off = out.len();
  out.resize(records_off + n * 16, 0);
  let mut offsets: Vec<usize> = Vec::new();
  for (tag, data) in &tables {
    while !out.len().is_multiple_of(4) {
      out.push(0);
    }
    offsets.push(out.len());
    out.extend_from_slice(data);
    let _ = tag;
  }
  for (i, ((tag, data), offset)) in tables.iter().zip(&offsets).enumerate() {
    let rec = records_off + i * 16;
    out[rec..rec + 4].copy_from_slice(tag);
    out[rec + 4..rec + 8].copy_from_slice(&table_checksum(data).to_be_bytes());
    out[rec + 8..rec + 12].copy_from_slice(&(*offset as u32).to_be_bytes());
    out[rec + 12..rec + 16].copy_from_slice(&(data.len() as u32).to_be_bytes());
  }
  // head checkSumAdjustment: the value that makes the whole-font checksum 0xB1B0AFBA
  let total = table_checksum(&out);
  let adjustment = 0xB1B0_AFBAu32.wrapping_sub(total);
  for (i, (tag, _)) in tables.iter().enumerate() {
    if tag == b"head" {
      let pos = offsets[i] + 8;
      out[pos..pos + 4].copy_from_slice(&adjustment.to_be_bytes());
    }
  }
  Some(out)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn checksum_pads_to_four() {
    assert_eq!(table_checksum(&[0, 0, 0, 1]), 1);
    assert_eq!(table_checksum(&[0, 0, 0, 1, 0]), 1);
  }
}
