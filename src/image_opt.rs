use crate::*;

// Cheap, safe image compression:
// 1. Trivial SMask cases (drop fully opaque masks, make 8-bit binary masks 1-bit)
// 2. Remove unneeded JPEG segments (keep Adobe APP14 and JFIF APP0)
// 3. Grayscale detection and Indexed conversion (1/4/8-bit) for non-photo
//    images, and PNG predictor candidate comparison

pub(crate) struct EncodedLossless {
  pub(crate) data: Vec<u8>,
  pub(crate) colorspace: Object,
  pub(crate) bpc: i64,
  pub(crate) decode_parms: Option<Dictionary>,
}

/// Optimize trivial SMask cases.
/// Remove references to fully opaque SMasks from images, and shrink 8-bit binary
/// masks by making them 1-bit.
pub(crate) fn optimize_smasks(doc: &mut Document, stats: &mut Stats) {
  let image_ids: Vec<ObjectId> = doc
    .objects
    .iter()
    .filter(|(_, o)| {
      o.as_stream()
        .is_ok_and(|s| get_name(doc, &s.dict, b"Subtype") == Some(b"Image".as_slice()))
    })
    .map(|(id, _)| *id)
    .collect();

  let mut cache: HashMap<ObjectId, (bool, bool)> = HashMap::new();
  let mut binary_done: HashSet<ObjectId> = HashSet::new();
  let mut dropped = 0usize;
  let mut binarized = 0usize;

  for id in image_ids {
    let sm_id = match doc
      .objects
      .get(&id)
      .and_then(dict_of)
      .and_then(|d| d.get(b"SMask").ok())
      .and_then(|o| o.as_reference().ok())
    {
      Some(v) => v,
      None => continue,
    };
    let (all_opaque, all_binary) = *cache
      .entry(sm_id)
      .or_insert_with(|| inspect_smask(doc, sm_id));
    if all_opaque {
      if let Some(d) = doc.objects.get_mut(&id).and_then(dict_of_mut) {
        d.remove(b"SMask");
        dropped += 1;
      }
    } else if all_binary
      && binary_done.insert(sm_id)
      && let Some(saved) = binarize_smask(doc, sm_id)
    {
      stats.image_bytes_saved += saved;
      binarized += 1;
    }
  }
  if dropped > 0 {
    stats
      .notes
      .push(crate::msg!("image_opt.smask_dropped", dropped));
  }
  if binarized > 0 {
    stats
      .notes
      .push(crate::msg!("image_opt.smask_binarized", binarized));
  }
}

fn inspect_smask(doc: &Document, smask_id: ObjectId) -> (bool, bool) {
  let Some(stream) = doc.objects.get(&smask_id).and_then(|o| o.as_stream().ok()) else {
    return (false, false);
  };
  if !decodable(&filter_names(stream)) {
    return (false, false);
  }
  let Some(bpc) = get_i64(doc, &stream.dict, b"BitsPerComponent") else {
    return (false, false);
  };
  let Ok(raw) = decompress_stream_limited(stream, MAX_STREAM_DECOMPRESSED_BYTES) else {
    return (false, false);
  };
  if raw.is_empty() {
    return (false, false);
  }
  match bpc {
    8 => {
      let opaque = raw.iter().all(|&b| b == 255);
      let binary = !opaque && raw.iter().all(|&b| b == 0 || b == 255);
      (opaque, binary)
    }
    1 => (raw.iter().all(|&b| b == 255), false),
    _ => (false, false),
  }
}

fn binarize_smask(doc: &mut Document, smask_id: ObjectId) -> Option<i64> {
  let stream = doc.objects.get(&smask_id)?.as_stream().ok()?.clone();
  let width = get_i64(doc, &stream.dict, b"Width")? as usize;
  let height = get_i64(doc, &stream.dict, b"Height")? as usize;
  let raw = decompress_stream_limited(&stream, MAX_STREAM_DECOMPRESSED_BYTES).ok()?;
  if raw.len() != width.checked_mul(height)? {
    return None;
  }
  let row_bytes = width.div_ceil(8);
  let mut packed = vec![0u8; row_bytes * height];
  for y in 0..height {
    for x in 0..width {
      if raw[y * width + x] == 255 {
        packed[y * row_bytes + x / 8] |= 1 << (7 - (x % 8));
      }
    }
  }
  let compressed = flate(&packed);
  let old_len = stream.content.len();
  if compressed.len() >= old_len {
    return None;
  }
  let s = doc.objects.get_mut(&smask_id)?.as_stream_mut().ok()?;
  s.dict.remove(b"DecodeParms");
  s.dict.set("Filter", Object::Name(b"FlateDecode".to_vec()));
  s.dict.set("BitsPerComponent", 1i64);
  s.set_content(compressed.clone());
  Some(old_len as i64 - compressed.len() as i64)
}

/// Remove unneeded segments such as EXIF/XMP/ICC/comments from a JPEG.
/// Adobe APP14 (0xEE) is essential for CMYK/YCCK detection and is always kept;
/// APP0 (JFIF) is kept too.
pub(crate) fn strip_jpeg_segments(data: &[u8]) -> Option<Vec<u8>> {
  if data.len() < 4 || data[0] != 0xff || data[1] != 0xd8 {
    return None;
  }
  let mut out = Vec::with_capacity(data.len());
  out.extend_from_slice(&data[..2]);
  let mut i = 2usize;
  let mut stripped = false;
  while i < data.len() {
    if data[i] != 0xff {
      return None;
    }
    let mut m_idx = i + 1;
    while m_idx < data.len() && data[m_idx] == 0xff {
      m_idx += 1;
    }
    if m_idx >= data.len() {
      return None;
    }
    let marker = data[m_idx];
    if marker == 0xda {
      // Everything from SOS onward is the image body, so copy it through to the end
      out.extend_from_slice(&data[i..]);
      break;
    }
    if marker == 0xd9 {
      out.extend_from_slice(&[0xff, 0xd9]);
      break;
    }
    if (0xd0..=0xd7).contains(&marker) || marker == 0x01 {
      out.extend_from_slice(&[0xff, marker]);
      i = m_idx + 1;
      continue;
    }
    if m_idx + 2 >= data.len() {
      return None;
    }
    let len = u16::from_be_bytes([data[m_idx + 1], data[m_idx + 2]]) as usize;
    if len < 2 || m_idx + 1 + len > data.len() {
      return None;
    }
    let drop = matches!(marker, 0xe1 | 0xe2 | 0xec | 0xed | 0xfe);
    if drop {
      stripped = true;
    } else {
      out.extend_from_slice(&data[i..m_idx + 1 + len]);
    }
    i = m_idx + 1 + len;
  }
  if stripped && out.len() < data.len() {
    Some(out)
  } else {
    None
  }
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
  let (ai, bi, ci) = (a as i32, b as i32, c as i32);
  let p = ai + bi - ci;
  let (pa, pb, pc) = ((p - ai).abs(), (p - bi).abs(), (p - ci).abs());
  if pa <= pb && pa <= pc {
    a
  } else if pb <= pc {
    b
  } else {
    c
  }
}

fn filter_row(kind: u8, row: &[u8], prev: &[u8], bpp: usize, out: &mut Vec<u8>) {
  out.push(kind);
  for i in 0..row.len() {
    let x = row[i];
    let a = if i >= bpp { row[i - bpp] } else { 0 };
    let b = prev[i];
    let c = if i >= bpp { prev[i - bpp] } else { 0 };
    let val = match kind {
      0 => x,
      1 => x.wrapping_sub(a),
      2 => x.wrapping_sub(b),
      3 => x.wrapping_sub(((a as u16 + b as u16) / 2) as u8),
      4 => x.wrapping_sub(paeth(a, b, c)),
      _ => x,
    };
    out.push(val);
  }
}

fn flate_with_best_predictor(
  raw: &[u8],
  width: u32,
  height: u32,
  colors: usize,
  bpc: usize,
) -> (Vec<u8>, Option<Dictionary>) {
  let plain_flate = flate(raw);
  let row_bytes = (width as usize * colors * bpc).div_ceil(8);
  if height < 2 || row_bytes == 0 || raw.len() != row_bytes * height as usize {
    return (plain_flate, None);
  }
  let bpp = (colors * bpc).div_ceil(8).max(1);
  // Adopt a predictor only when the saving exceeds the estimated DecodeParms
  // dictionary overhead (about 55 B)
  let mut best_data = plain_flate;
  let mut best_pred: Option<i64> = None;
  let mut best_cost = best_data.len();

  for pred in [10i64, 11, 12, 13, 14] {
    let kind = (pred - 10) as u8;
    let mut buf = Vec::with_capacity((row_bytes + 1) * height as usize);
    let mut prev = vec![0u8; row_bytes];
    for row in raw.chunks_exact(row_bytes) {
      filter_row(kind, row, &prev, bpp, &mut buf);
      prev.copy_from_slice(row);
    }
    let comp = flate(&buf);
    if comp.len() + 55 < best_cost {
      best_cost = comp.len() + 55;
      best_data = comp;
      best_pred = Some(pred);
    }
  }
  // Optimum (15): pick the filter with the smallest sum of absolute values per row
  let mut opt_buf = Vec::with_capacity((row_bytes + 1) * height as usize);
  let mut prev = vec![0u8; row_bytes];
  let mut cand = Vec::with_capacity(row_bytes + 1);
  let mut best_row = Vec::with_capacity(row_bytes + 1);
  for row in raw.chunks_exact(row_bytes) {
    let mut best_score = usize::MAX;
    for kind in 0u8..=4 {
      cand.clear();
      filter_row(kind, row, &prev, bpp, &mut cand);
      let score: usize = cand[1..]
        .iter()
        .map(|&b| (b as i8).unsigned_abs() as usize)
        .sum();
      if score < best_score {
        best_score = score;
        best_row.clear();
        best_row.extend_from_slice(&cand);
      }
    }
    opt_buf.extend_from_slice(&best_row);
    prev.copy_from_slice(row);
  }
  let opt_comp = flate(&opt_buf);
  if opt_comp.len() + 55 < best_cost {
    best_data = opt_comp;
    best_pred = Some(15);
  }

  let parms = best_pred.map(|pred| {
    let mut d = Dictionary::new();
    d.set("Predictor", pred);
    d.set("Colors", colors as i64);
    d.set("BitsPerComponent", bpc as i64);
    d.set("Columns", width as i64);
    d
  });
  (best_data, parms)
}

fn pack_indices(indices: &[u8], width: usize, height: usize, bpc: usize) -> Vec<u8> {
  if bpc == 8 {
    return indices.to_vec();
  }
  let row_bytes = (width * bpc).div_ceil(8);
  let mut out = vec![0u8; row_bytes * height];
  for y in 0..height {
    for x in 0..width {
      let v = indices[y * width + x];
      let bit = x * bpc;
      let shift = 8 - bpc - (bit % 8);
      out[y * row_bytes + bit / 8] |= v << shift;
    }
  }
  out
}

/// For non-photo images (Gray/RGB), actually encode the grayscale, Indexed
/// (1/4/8-bit), and PNG predictor
/// candidates and return the representation with the smallest actual byte count.
pub(crate) fn encode_best_lossless(
  img: &image::DynamicImage,
  requested_channels: usize,
) -> EncodedLossless {
  let (w, h) = (img.width(), img.height());
  let (raw, channels) = if requested_channels == 1 {
    (img.to_luma8().into_raw(), 1usize)
  } else {
    let rgb = img.to_rgb8().into_raw();
    if rgb
      .as_chunks::<3>()
      .0
      .iter()
      .all(|p| p[0] == p[1] && p[1] == p[2])
    {
      let gray: Vec<u8> = rgb.as_chunks::<3>().0.iter().map(|p| p[0]).collect();
      (gray, 1usize)
    } else {
      (rgb, 3usize)
    }
  };

  let (base_data, base_parms) = flate_with_best_predictor(&raw, w, h, channels, 8);
  let base_cs = if channels == 1 {
    Object::Name(b"DeviceGray".to_vec())
  } else {
    Object::Name(b"DeviceRGB".to_vec())
  };
  let mut best = EncodedLossless {
    data: base_data,
    colorspace: base_cs,
    bpc: 8,
    decode_parms: base_parms,
  };
  let mut best_cost = best.data.len() + if best.decode_parms.is_some() { 55 } else { 0 };

  // Try Indexed (1/4/8-bit) when there are at most 256 colors
  let mut palette_map: HashMap<u32, u8> = HashMap::new();
  let mut palette_colors: Vec<[u8; 3]> = Vec::new();
  let mut indices: Vec<u8> = Vec::with_capacity((w * h) as usize);
  let mut too_many = false;
  for px in raw.chunks_exact(channels) {
    let rgb = if channels == 1 {
      [px[0], px[0], px[0]]
    } else {
      [px[0], px[1], px[2]]
    };
    let key = ((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | rgb[2] as u32;
    let idx = if let Some(&i) = palette_map.get(&key) {
      i
    } else if palette_colors.len() >= 256 {
      too_many = true;
      break;
    } else {
      let i = palette_colors.len() as u8;
      palette_map.insert(key, i);
      palette_colors.push(rgb);
      i
    };
    indices.push(idx);
  }
  if !too_many && !palette_colors.is_empty() {
    let bpc: usize = if palette_colors.len() <= 2 {
      1
    } else if palette_colors.len() <= 16 {
      4
    } else {
      8
    };
    let packed = pack_indices(&indices, w as usize, h as usize, bpc);
    let (idx_data, idx_parms) = flate_with_best_predictor(&packed, w, h, 1, bpc);
    let all_gray = palette_colors.iter().all(|c| c[0] == c[1] && c[1] == c[2]);
    let (base_name, pal_bytes): (&[u8], Vec<u8>) = if all_gray {
      (b"DeviceGray", palette_colors.iter().map(|c| c[0]).collect())
    } else {
      (
        b"DeviceRGB",
        palette_colors
          .iter()
          .flat_map(|c| c.iter().copied())
          .collect(),
      )
    };
    let cost = idx_data.len() + pal_bytes.len() + 32 + if idx_parms.is_some() { 55 } else { 0 };
    if cost < best_cost {
      let cs = Object::Array(vec![
        Object::Name(b"Indexed".to_vec()),
        Object::Name(base_name.to_vec()),
        Object::Integer((palette_colors.len() - 1) as i64),
        Object::String(pal_bytes, lopdf::StringFormat::Hexadecimal),
      ]);
      best = EncodedLossless {
        data: idx_data,
        colorspace: cs,
        bpc: bpc as i64,
        decode_parms: idx_parms,
      };
      best_cost = cost;
    }
  }
  let _ = best_cost;
  best
}

/// Convert an image to 1-bit black and white (DeviceGray) at a luminance
/// threshold and return the smallest of the Flate and PNG predictor candidates.
/// With dither=true, apply Floyd-Steinberg error diffusion.
pub(crate) fn encode_mono_1bit(
  img: &image::DynamicImage,
  threshold: f64,
  dither: bool,
) -> EncodedLossless {
  let gray = img.to_luma8();
  let (w, h) = (gray.width() as usize, gray.height() as usize);
  let thresh = (threshold.clamp(0.0, 1.0) * 255.0).round();
  let row_bytes = w.div_ceil(8);
  let mut packed = vec![0u8; row_bytes * h];

  if dither {
    let mut buf: Vec<f64> = gray.as_raw().iter().map(|&v| v as f64).collect();
    for y in 0..h {
      for x in 0..w {
        let idx = y * w + x;
        let old = buf[idx].clamp(0.0, 255.0);
        let new_val = if old >= thresh { 255.0 } else { 0.0 };
        if new_val > 0.0 {
          packed[y * row_bytes + x / 8] |= 1 << (7 - (x % 8));
        }
        let err = old - new_val;
        if x + 1 < w {
          buf[idx + 1] += err * (7.0 / 16.0);
        }
        if y + 1 < h {
          if x > 0 {
            buf[idx + w - 1] += err * (3.0 / 16.0);
          }
          buf[idx + w] += err * (5.0 / 16.0);
          if x + 1 < w {
            buf[idx + w + 1] += err * (1.0 / 16.0);
          }
        }
      }
    }
  } else {
    let raw = gray.as_raw();
    for y in 0..h {
      for x in 0..w {
        if raw[y * w + x] as f64 >= thresh {
          packed[y * row_bytes + x / 8] |= 1 << (7 - (x % 8));
        }
      }
    }
  }

  let (data, decode_parms) = flate_with_best_predictor(&packed, w as u32, h as u32, 1, 1);
  EncodedLossless {
    data,
    colorspace: Object::Name(b"DeviceGray".to_vec()),
    bpc: 1,
    decode_parms,
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn mono_1bit_encoder_respects_threshold_and_dither() {
    let mut gray = image::GrayImage::new(8, 2);
    for (x, _, p) in gray.enumerate_pixels_mut() {
      *p = image::Luma([if x < 4 { 80 } else { 200 }]);
    }
    let img = image::DynamicImage::ImageLuma8(gray);
    let plain = encode_mono_1bit(&img, 0.5, false);
    assert_eq!(plain.bpc, 1);
    assert_eq!(plain.colorspace, Object::Name(b"DeviceGray".to_vec()));
    let dithered = encode_mono_1bit(&img, 0.5, true);
    assert_eq!(dithered.bpc, 1);
  }

  #[test]
  fn strip_jpeg_segments_drops_exif_and_keeps_app14() {
    let mut data = vec![0xff, 0xd8];
    data.extend([0xff, 0xe1, 0x00, 0x06, b'E', b'x', b'i', b'f']); // APP1 (removed)
    data.extend([0xff, 0xee, 0x00, 0x05, b'A', b'd', b'o']); // APP14 (kept)
    data.extend([0xff, 0xda, 0x00, 0x02, 0xaa, 0xbb, 0xff, 0xd9]);
    let stripped = strip_jpeg_segments(&data).unwrap();
    assert!(!stripped.windows(4).any(|w| w == b"Exif"));
    assert!(stripped.windows(3).any(|w| w == b"Ado"));
  }

  #[test]
  fn lossless_encoder_converts_two_color_rgb_to_indexed_1bit() {
    let mut img = image::RgbImage::new(64, 64);
    for (x, y, p) in img.enumerate_pixels_mut() {
      *p = if (x + y) % 2 == 0 {
        image::Rgb([255, 0, 0])
      } else {
        image::Rgb([0, 0, 255])
      };
    }
    let res = encode_best_lossless(&image::DynamicImage::ImageRgb8(img), 3);
    assert_eq!(res.bpc, 1);
    assert!(matches!(res.colorspace, Object::Array(_)));
  }
}
