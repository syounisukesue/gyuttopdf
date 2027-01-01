use crate::*;

pub(crate) enum ImageKind {
  Gray,
  Rgb,
  Cmyk,
  Lab([f64; 3], [f64; 4]),
  /// Palette (RGB sequence) and base channel count
  Indexed(Vec<u8>, usize),
}

/// Decide the image kind from ColorSpace.
/// ICCBased is decided by Alternate and component count; CalRGB/CalGray are taken as-is.
/// The ICC profile itself is dropped in favor of a Device space (assuming sRGB).
pub(crate) fn image_kind(doc: &Document, dict: &Dictionary) -> Option<ImageKind> {
  let cs = get(doc, dict, b"ColorSpace")?;
  kind_of_colorspace(doc, cs)
}

pub(crate) fn kind_of_colorspace(doc: &Document, cs: &Object) -> Option<ImageKind> {
  if let Ok(name) = cs.as_name() {
    return match name {
      b"DeviceGray" => Some(ImageKind::Gray),
      b"DeviceRGB" => Some(ImageKind::Rgb),
      b"DeviceCMYK" => Some(ImageKind::Cmyk),
      _ => None,
    };
  }
  let arr = cs.as_array().ok()?;
  let head = arr.first()?.as_name().ok()?;
  match head {
    b"ICCBased" => {
      let (_, profile) = deref(doc, arr.get(1)?)?;
      let profile_dict = dict_of(profile)?;
      match get_i64(doc, profile_dict, b"N") {
        Some(1) => Some(ImageKind::Gray),
        Some(3) => Some(ImageKind::Rgb),
        Some(4) => Some(ImageKind::Cmyk),
        _ => None,
      }
    }
    b"CalGray" => Some(ImageKind::Gray),
    b"CalRGB" => Some(ImageKind::Rgb),
    b"Lab" => {
      let (_, p) = deref(doc, arr.get(1)?)?;
      let pd = dict_of(p)?;
      let wp = get_numbers(doc, pd, b"WhitePoint", 3)?;
      let range =
        get_numbers(doc, pd, b"Range", 4).unwrap_or_else(|| vec![-100.0, 100.0, -100.0, 100.0]);
      Some(ImageKind::Lab(
        [wp[0], wp[1], wp[2]],
        [range[0], range[1], range[2], range[3]],
      ))
    }
    b"Indexed" | b"I" => {
      let base = kind_of_colorspace(doc, arr.get(1)?)?;
      let base_channels = match base {
        ImageKind::Gray => 1,
        ImageKind::Rgb => 3,
        ImageKind::Cmyk => 4,
        ImageKind::Lab(..) | ImageKind::Indexed(..) => return None,
      };
      let palette_obj = arr.get(3)?;
      let (_, resolved) = deref(doc, palette_obj)?;
      let palette: Vec<u8> = match resolved {
        Object::String(bytes, _) => bytes.clone(),
        Object::Stream(s) => decompress_stream_limited(s, 1024 * 1024).ok()?,
        _ => return None,
      };
      Some(ImageKind::Indexed(palette, base_channels))
    }
    b"DeviceGray" if arr.len() == 1 => Some(ImageKind::Gray),
    b"DeviceRGB" if arr.len() == 1 => Some(ImageKind::Rgb),
    b"DeviceCMYK" if arr.len() == 1 => Some(ImageKind::Cmyk),
    _ => None,
  }
}

/// Expand raw pixels to 8-bit Gray / RGB.
pub(crate) fn expand_pixels(
  raw: &[u8],
  width: u32,
  height: u32,
  bpc: i64,
  kind: &ImageKind,
) -> Option<Vec<u8>> {
  let pixels = width as usize * height as usize;
  let src_channels = match kind {
    ImageKind::Gray => 1,
    ImageKind::Rgb | ImageKind::Lab(..) => 3,
    ImageKind::Cmyk => 4,
    ImageKind::Indexed(..) => 1,
  };
  // Align component values to 8-bit (mind per-row padding)
  let row_components = width as usize * src_channels;
  let row_bits = row_components * bpc as usize;
  let row_bytes = row_bits.div_ceil(8);
  if raw.len() < row_bytes * height as usize {
    return None;
  }
  let mut components: Vec<u8> = Vec::with_capacity(pixels * src_channels);
  for row in 0..height as usize {
    let row_data = &raw[row * row_bytes..(row + 1) * row_bytes];
    match bpc {
      8 => components.extend_from_slice(&row_data[..row_components]),
      16 => {
        for i in 0..row_components {
          components.push(row_data[i * 2]);
        }
      }
      1 | 2 | 4 => {
        let mask = (1u16 << bpc) - 1;
        let scale = 255 / mask;
        for i in 0..row_components {
          let bit = i * bpc as usize;
          let byte = row_data[bit / 8];
          let shift = 8 - bpc as usize - (bit % 8);
          let value = (byte >> shift) & (mask as u8);
          // Do not scale Indexed indices
          if matches!(kind, ImageKind::Indexed(..)) {
            components.push(value);
          } else {
            components.push(value * scale as u8);
          }
        }
      }
      _ => return None,
    }
  }
  match kind {
    ImageKind::Gray | ImageKind::Rgb => Some(components),
    ImageKind::Lab(wp, range) => {
      let mut rgb = Vec::with_capacity(pixels * 3);
      for px in components.as_chunks::<3>().0 {
        let l = px[0] as f64 * (100.0 / 255.0);
        let a = range[0] + (px[1] as f64 / 255.0) * (range[1] - range[0]);
        let b = range[2] + (px[2] as f64 / 255.0) * (range[3] - range[2]);
        rgb.extend_from_slice(&crate::color_extra::lab_to_srgb_u8(l, a, b, *wp));
      }
      Some(rgb)
    }
    ImageKind::Cmyk => {
      let mut rgb = Vec::with_capacity(pixels * 3);
      for cmyk in components.as_chunks::<4>().0 {
        let (c, m, y, k) = (
          cmyk[0] as u16,
          cmyk[1] as u16,
          cmyk[2] as u16,
          cmyk[3] as u16,
        );
        rgb.push(255 - (c + k).min(255) as u8);
        rgb.push(255 - (m + k).min(255) as u8);
        rgb.push(255 - (y + k).min(255) as u8);
      }
      Some(rgb)
    }
    ImageKind::Indexed(palette, base_channels) => {
      let mut rgb = Vec::with_capacity(pixels * 3);
      for &index in &components {
        let base = index as usize * base_channels;
        let entry = palette.get(base..base + base_channels)?;
        match base_channels {
          1 => rgb.extend_from_slice(&[entry[0], entry[0], entry[0]]),
          3 => rgb.extend_from_slice(entry),
          4 => {
            let (c, m, y, k) = (
              entry[0] as u16,
              entry[1] as u16,
              entry[2] as u16,
              entry[3] as u16,
            );
            rgb.push(255 - (c + k).min(255) as u8);
            rgb.push(255 - (m + k).min(255) as u8);
            rgb.push(255 - (y + k).min(255) as u8);
          }
          _ => return None,
        }
      }
      Some(rgb)
    }
  }
}

/// When the last filter is DCTDecode, decode only the filters before it and
/// extract the JPEG body.
pub(crate) fn strip_to_dct(stream: &Stream, filters: &[Vec<u8>]) -> Result<Vec<u8>, String> {
  let pre = &filters[..filters.len() - 1];
  if pre.is_empty() {
    return Ok(stream.content.clone());
  }
  if !decodable(pre) {
    return Err(crate::msg!("image_pixels.jpeg_pre_filter_kept"));
  }
  let mut clone = stream.clone();
  if pre.len() == 1 {
    clone.dict.set("Filter", Object::Name(pre[0].clone()));
  } else {
    clone.dict.set(
      "Filter",
      Object::Array(pre.iter().map(|f| Object::Name(f.clone())).collect()),
    );
  }
  if let Some(Object::Array(params)) = clone.dict.get(b"DecodeParms").ok().cloned() {
    clone.dict.set(
      "DecodeParms",
      Object::Array(params.into_iter().take(pre.len()).collect()),
    );
  }
  decompress_stream_limited(&clone, MAX_STREAM_DECOMPRESSED_BYTES)
    .map_err(|e| crate::msg!("image_pixels.double_wrapped_jpeg", e))
}

/// Read the component count from the JPEG SOF marker.
pub(crate) fn jpeg_components(data: &[u8]) -> Option<u8> {
  if data.len() < 4 || data[0] != 0xff || data[1] != 0xd8 {
    return None;
  }
  let mut i = 2;
  while i + 4 <= data.len() {
    if data[i] != 0xff {
      return None;
    }
    let marker = data[i + 1];
    if marker == 0xda {
      return None; // reaching SOS means there is no SOF
    }
    // RSTn and TEM have no length
    if (0xd0..=0xd7).contains(&marker) || marker == 0x01 {
      i += 2;
      continue;
    }
    let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
    if len < 2 || i + 2 + len > data.len() {
      return None;
    }
    // SOF0-15 (excluding DHT/JPG/DAC)
    if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
      // The component count follows precision (1), height (2), and width (2)
      return data.get(i + 2 + 2 + 5).copied();
    }
    i += 2 + len;
  }
  None
}

/// Return the transform value (0=CMYK, 1=YCbCr, 2=YCCK) of the Adobe APP14 (0xEE) marker.
pub(crate) fn jpeg_adobe_transform(data: &[u8]) -> Option<u8> {
  if data.len() < 4 || data[0] != 0xff || data[1] != 0xd8 {
    return None;
  }
  let mut i = 2;
  while i + 4 <= data.len() {
    if data[i] != 0xff {
      return None;
    }
    let marker = data[i + 1];
    if marker == 0xda {
      return None;
    }
    if (0xd0..=0xd7).contains(&marker) || marker == 0x01 {
      i += 2;
      continue;
    }
    let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
    if len < 2 || i + 2 + len > data.len() {
      return None;
    }
    if marker == 0xee && len >= 14 && data.get(i + 4..i + 9) == Some(b"Adobe".as_slice()) {
      return data.get(i + 15).copied();
    }
    i += 2 + len;
  }
  None
}

pub(crate) fn looks_like_photo(raw: &[u8], channels: usize) -> bool {
  let pixels = raw.len() / channels;
  if pixels == 0 {
    return false;
  }
  let step = (pixels / 100_000).max(1);
  let mut colors: HashSet<u32> = HashSet::new();
  let mut sampled = 0usize;
  let mut i = 0;
  while i < pixels {
    let p = &raw[i * channels..(i + 1) * channels];
    let key = p.iter().fold(0u32, |acc, &b| (acc << 8) | b as u32);
    colors.insert(key);
    sampled += 1;
    if colors.len() > 20_000 {
      return true;
    }
    i += step;
  }
  colors.len() * 4 > sampled
}

pub(crate) fn resized_smask(
  doc: &Document,
  smask_id: ObjectId,
  base_w: u32,
  base_h: u32,
  target_w: u32,
  target_h: u32,
) -> Option<(ObjectId, Vec<u8>, u32, u32)> {
  let stream = doc.objects.get(&smask_id)?.as_stream().ok()?.clone();
  if get_i64(doc, &stream.dict, b"BitsPerComponent") != Some(8) {
    return None;
  }
  if !decodable(&filter_names(&stream)) {
    return None;
  }
  let mw = get_i64(doc, &stream.dict, b"Width")? as u32;
  let mh = get_i64(doc, &stream.dict, b"Height")? as u32;
  if mw == 0
    || mh == 0
    || mw > MAX_IMAGE_DIM
    || mh > MAX_IMAGE_DIM
    || (mw as u64).saturating_mul(mh as u64) > MAX_IMAGE_PIXELS
  {
    return None;
  }
  let raw = decompress_stream_limited(&stream, MAX_STREAM_DECOMPRESSED_BYTES).ok()?;
  if raw.len() != mw as usize * mh as usize {
    return None;
  }
  let new_w = ((mw as f64 * target_w as f64 / base_w as f64).round() as u32).max(1);
  let new_h = ((mh as f64 * target_h as f64 / base_h as f64).round() as u32).max(1);
  let img = image::GrayImage::from_raw(mw, mh, raw)?;
  let resized =
    image::imageops::resize(&img, new_w, new_h, image::imageops::FilterType::CatmullRom);
  Some((smask_id, resized.into_raw(), new_w, new_h))
}

pub(crate) fn encode_jpeg(
  img: &image::DynamicImage,
  channels: usize,
  quality: u8,
  sampling: Sampling,
) -> Result<Vec<u8>, String> {
  let mut buf: Vec<u8> = Vec::new();
  let mut encoder = jpeg_encoder::Encoder::new(&mut buf, quality);
  encoder.set_sampling_factor(match sampling {
    Sampling::S444 => jpeg_encoder::SamplingFactor::R_4_4_4,
    Sampling::S422 => jpeg_encoder::SamplingFactor::R_4_2_2,
    Sampling::S420 => jpeg_encoder::SamplingFactor::R_4_2_0,
  });
  // Optimize the Huffman tables (a small gain, as in mozjpeg)
  encoder.set_optimized_huffman_tables(true);
  if channels == 1 {
    let gray = img.to_luma8();
    encoder
      .encode(
        gray.as_raw(),
        gray.width() as u16,
        gray.height() as u16,
        jpeg_encoder::ColorType::Luma,
      )
      .map_err(|e| crate::msg!("image_pixels.jpeg_encode_failed", e))?;
  } else {
    let rgb = img.to_rgb8();
    encoder
      .encode(
        rgb.as_raw(),
        rgb.width() as u16,
        rgb.height() as u16,
        jpeg_encoder::ColorType::Rgb,
      )
      .map_err(|e| crate::msg!("image_pixels.jpeg_encode_failed", e))?;
  }
  Ok(buf)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn cmyk_jpeg_transform_0_and_2_decode_to_known_red() {
    let bytes = include_bytes!("../tests/fixtures/cmyk-jpeg.pdf");
    let doc = Document::load_mem(bytes).unwrap();
    let mut transforms = Vec::new();
    for obj in doc.objects.values() {
      let Ok(stream) = obj.as_stream() else { continue };
      if filter_names(stream).iter().any(|f| f == b"DCTDecode") {
        transforms.push(jpeg_adobe_transform(&stream.content));
        let img = image::load_from_memory_with_format(&stream.content, image::ImageFormat::Jpeg)
          .unwrap()
          .to_rgb8();
        let p = img.get_pixel(4, 4);
        // The known answer is red. Getting the inversion wrong makes it cyan
        assert!(p[0] > 200 && p[1] < 80 && p[2] < 80, "pixel {p:?}");
      }
    }
    transforms.sort();
    assert_eq!(transforms, [Some(0), Some(2)]);
  }
}
