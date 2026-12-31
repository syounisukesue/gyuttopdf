use crate::analyze_metrics::{FontDetail, add_skip};
use crate::*;

pub(crate) fn sfnt_tables(plain: &[u8]) -> BTreeMap<String, usize> {
  let mut out = BTreeMap::new();
  let base = match plain.get(0..4) {
    Some(b"\x00\x01\x00\x00" | b"true" | b"OTTO") => 0usize,
    Some(b"ttcf") => match be32(plain, 12) {
      Some(off) => off as usize,
      None => return out,
    },
    _ => return out,
  };
  let Some(num) = be16(plain, base + 4).map(|v| v as usize) else {
    return out;
  };
  if num > 128 {
    return out;
  }
  for i in 0..num {
    let off = base + 12 + i * 16;
    if let (Some(tag), Some(len)) = (plain.get(off..off + 4), be32(plain, off + 12)) {
      let name = String::from_utf8_lossy(tag).trim().to_string();
      out.insert(name, len as usize);
    }
  }
  out
}

fn font_stream_id(
  doc: &Document,
  font: &Dictionary,
  subtype: &[u8],
) -> Option<(ObjectId, &'static [u8])> {
  let desc = if subtype == b"Type0" {
    let arr = get(doc, font, b"DescendantFonts")?.as_array().ok()?;
    let d_id = arr.first()?.as_reference().ok()?;
    let desc_font = doc.objects.get(&d_id).and_then(dict_of)?;
    get(doc, desc_font, b"FontDescriptor").and_then(dict_of)?
  } else {
    get(doc, font, b"FontDescriptor").and_then(dict_of)?
  };
  for key in [b"FontFile2".as_slice(), b"FontFile3", b"FontFile"] {
    if let Ok(id) = desc.get(key).and_then(|o| o.as_reference()) {
      let label = match key {
        b"FontFile2" => b"FontFile2".as_slice(),
        b"FontFile3" => b"FontFile3".as_slice(),
        _ => b"FontFile".as_slice(),
      };
      return Some((id, label));
    }
  }
  None
}

pub(crate) fn analyze_fonts(
  doc: &Document,
  contexts: &[Context],
  form_fonts: &HashSet<ObjectId>,
  skipped: &mut BTreeMap<String, usize>,
) -> Vec<FontDetail> {
  let mut used_type0: HashMap<ObjectId, BTreeSet<u16>> = HashMap::new();
  let mut used_simple: HashMap<ObjectId, BTreeSet<u16>> = HashMap::new();
  let mut last_page: Option<ObjectId> = None;
  let mut last_font: Option<ObjectId> = None;
  for ctx in contexts {
    if ctx.page != last_page {
      last_font = None;
      last_page = ctx.page;
    }
    let Some(ops) = parse_content(doc, ctx.stream_id) else {
      continue;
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
          if let (Some(fid), Some(bytes)) =
            (current, op.operands.iter().find_map(|o| o.as_str().ok()))
          {
            collect_cids(&mut used_type0, fid, bytes);
            used_simple
              .entry(fid)
              .or_default()
              .extend(bytes.iter().map(|&b| b as u16));
          }
        }
        "TJ" => {
          if let (Some(fid), Some(arr)) =
            (current, op.operands.first().and_then(|o| o.as_array().ok()))
          {
            for item in arr {
              if let Ok(bytes) = item.as_str() {
                collect_cids(&mut used_type0, fid, bytes);
                used_simple
                  .entry(fid)
                  .or_default()
                  .extend(bytes.iter().map(|&b| b as u16));
              }
            }
          }
        }
        _ => {}
      }
    }
    last_font = current;
  }

  let mut details = Vec::new();
  for (&fid, obj) in &doc.objects {
    let Some(dict) = dict_of(obj) else { continue };
    let Some(sub) = get_name(doc, dict, b"Subtype") else {
      continue;
    };
    if !matches!(
      sub,
      b"Type0" | b"TrueType" | b"Type1" | b"MMType1" | b"Type3"
    ) {
      continue;
    }
    let Some((file_id, file_key)) = font_stream_id(doc, dict, sub) else {
      continue;
    };
    let Some(stream) = doc.objects.get(&file_id).and_then(|o| o.as_stream().ok()) else {
      continue;
    };
    let stream_bytes = stream.content.len();
    let is_form = form_fonts.contains(&fid);
    if is_form {
      add_skip(skipped, "font_form_protected", stream_bytes);
    } else if sub == b"Type0" {
      if !matches!(
        get_name(doc, dict, b"Encoding"),
        Some(b"Identity-H" | b"Identity-V")
      ) {
        add_skip(skipped, "font_non_identity_type0", stream_bytes);
      } else if file_key == b"FontFile3"
        && get_name(doc, &stream.dict, b"Subtype") != Some(b"CIDFontType0C".as_slice())
      {
        add_skip(skipped, "font_cff_non_cid", stream_bytes);
      }
    } else if matches!(sub, b"TrueType" | b"Type1") && simple_encoding(doc, dict).is_none() {
      add_skip(skipped, "font_simple_unsupported_encoding", stream_bytes);
    }
    let plain = decompress_stream_limited(stream, MAX_STREAM_DECOMPRESSED_BYTES).ok();
    let tables = plain.as_deref().map(sfnt_tables).unwrap_or_default();
    let used = if sub == b"Type0" {
      used_type0.get(&fid)
    } else {
      used_simple.get(&fid)
    };
    details.push(FontDetail {
      object_id: format!("{} {}", fid.0, fid.1),
      base_font: get_name(doc, dict, b"BaseFont").map_or_else(
        || "Unknown".into(),
        |n| String::from_utf8_lossy(n).into_owned(),
      ),
      subtype: String::from_utf8_lossy(sub).into_owned(),
      stream_bytes,
      plain_bytes: plain.map(|p| p.len()),
      used_cids: used.map_or(0, BTreeSet::len),
      max_cid: used.and_then(|s| s.iter().next_back().copied()),
      is_form_font: is_form,
      tables,
    });
  }
  details.sort_by(|a, b| {
    b.stream_bytes
      .cmp(&a.stream_bytes)
      .then_with(|| a.object_id.cmp(&b.object_id))
  });
  details
}
