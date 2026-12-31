use crate::*;

// ---------- 画像の再エンコード ----------

pub(crate) fn reencode_images(
  doc: &mut Document,
  display: &HashMap<ObjectId, (f64, f64)>,
  opts: &Opts,
  stats: &mut Stats,
) {
  crate::image_opt::optimize_smasks(doc, stats);
  // パターン内で使われる画像は表示サイズが確定しないので縮小しない
  let mut no_downscale: HashSet<ObjectId> = HashSet::new();
  for obj in doc.objects.values() {
    let Object::Stream(s) = obj else { continue };
    if get_name(doc, &s.dict, b"Type") == Some(b"Pattern".as_slice())
      && let Some(res) = get(doc, &s.dict, b"Resources").and_then(dict_of)
    {
      for (_, v) in resource_map(doc, Some(res), b"XObject") {
        if let Ok(id) = v.as_reference() {
          no_downscale.insert(id);
        }
      }
    }
  }

  let image_ids: Vec<ObjectId> = doc
    .objects
    .iter()
    .filter(|(_, o)| {
      o.as_stream()
        .map(|s| get_name(doc, &s.dict, b"Subtype") == Some(b"Image".as_slice()))
        .unwrap_or(false)
    })
    .map(|(id, _)| *id)
    .collect();

  let mut budget = ImageBudget::default();
  for id in image_ids {
    match reencode_one_image(doc, id, display, &no_downscale, opts, &mut budget) {
      Ok(Some((saved, downscaled))) => {
        stats.images_reencoded += 1;
        if downscaled {
          stats.images_downscaled += 1;
        }
        stats.image_bytes_saved += saved;
      }
      Ok(None) => {}
      Err(msg) => stats.notes.push(msg),
    }
  }
  if budget.skipped_pixels > 0 {
    stats.notes.push(format!(
      "画素数上限を超える画像{}件の再エンコードを見送った",
      budget.skipped_pixels
    ));
  }
  if budget.skipped_memory > 0 {
    stats.notes.push(format!(
      "画像メモリ上限を超える画像{}件の再エンコードを見送った",
      budget.skipped_memory
    ));
  }
  if budget.skipped_stream > 0 {
    stats.notes.push(format!(
      "展開サイズ上限を超える画像{}件の再エンコードを見送った",
      budget.skipped_stream
    ));
  }
  if budget.skipped_mono_smask > 0 {
    stats.notes.push(format!(
      "SMask がある画像{}件は透過保持のため2値化の対象から外した",
      budget.skipped_mono_smask
    ));
  }
}

#[derive(Default)]
struct ImageBudget {
  used_bytes: usize,
  skipped_pixels: usize,
  skipped_memory: usize,
  skipped_stream: usize,
  skipped_mono_smask: usize,
}

/// Ok(Some((削減bytes, 縮小したか))) / Ok(None): 対象外か縮まない
fn reencode_one_image(
  doc: &mut Document,
  id: ObjectId,
  display: &HashMap<ObjectId, (f64, f64)>,
  no_downscale: &HashSet<ObjectId>,
  opts: &Opts,
  budget: &mut ImageBudget,
) -> Result<Option<(i64, bool)>, String> {
  let stream = doc
    .objects
    .get(&id)
    .and_then(|o| o.as_stream().ok())
    .ok_or("画像ストリームが読めない")?
    .clone();
  let dict = &stream.dict;
  let width = get_i64(doc, dict, b"Width").ok_or("Widthなし")? as u32;
  let height = get_i64(doc, dict, b"Height").ok_or("Heightなし")? as u32;
  if width == 0 || height == 0 {
    return Ok(None);
  }
  let pixels = (width as u64).saturating_mul(height as u64);
  if width > MAX_IMAGE_DIM || height > MAX_IMAGE_DIM || pixels > MAX_IMAGE_PIXELS {
    budget.skipped_pixels += 1;
    return Ok(None);
  }
  // 展開＋リサイズ作業分の概算メモリ (4 bytes/px × 2 バッファ) で上限を守る
  let est_mem = (pixels as usize).saturating_mul(8);
  if est_mem > MAX_IMAGE_MEMORY_BYTES
    || budget.used_bytes.saturating_add(est_mem) > MAX_TOTAL_IMAGE_MEMORY_BYTES
  {
    budget.skipped_memory += 1;
    return Ok(None);
  }
  let bpc = get_i64(doc, dict, b"BitsPerComponent").unwrap_or(8);
  if !matches!(bpc, 1 | 2 | 4 | 8 | 16) {
    return Ok(None);
  }
  if dict.has(b"Mask") || dict.has(b"ImageMask") {
    return Ok(None); // 色キー透過はJPEG化で壊れる
  }
  if opts.color == Some(ColorTarget::Mono) && dict.has(b"SMask") {
    budget.skipped_mono_smask += 1;
    return Ok(None); // 透過の意味が変わるため SMask 付き画像は2値化対象から外す
  }
  if let Some(decode) = get(doc, dict, b"Decode").and_then(|o| o.as_array().ok()) {
    let vals: Vec<f64> = decode
      .iter()
      .filter_map(|o| o.as_float_f64().ok())
      .collect();
    let is_default = vals
      .as_chunks::<2>()
      .0
      .iter()
      .all(|p| p[0] == 0.0 && p[1] == 1.0);
    if !is_default {
      return Ok(None);
    }
  }
  let Some(kind) = image_kind(doc, dict) else {
    return Ok(None);
  };
  // 変換後のチャンネル数 (CMYK と Indexed は RGB 化する)
  let channels: usize = match opts.color {
    Some(ColorTarget::Gray | ColorTarget::Mono) => 1,
    Some(ColorTarget::Cmyk) => 4,
    _ => match kind {
      ImageKind::Gray => 1,
      _ => 3,
    },
  };
  // 色変換が必要な画像は、縮小できなくても再符号化する
  let needs_convert = match opts.color {
    Some(ColorTarget::Gray) => !matches!(kind, ImageKind::Gray),
    Some(ColorTarget::Mono) => !(matches!(kind, ImageKind::Gray) && bpc == 1),
    Some(ColorTarget::Cmyk) => !matches!(kind, ImageKind::Cmyk),
    Some(ColorTarget::Rgb) => matches!(kind, ImageKind::Cmyk),
    None => false,
  };

  let filters = filter_names(&stream);
  let original_len = stream.content.len();

  budget.used_bytes = budget.used_bytes.saturating_add(est_mem);
  let mut source_jpeg: Option<Vec<u8>> = None;
  let mut photo = true;
  let img: image::DynamicImage = if filters.last().map(|f| f.as_slice()) == Some(b"DCTDecode") {
    // PowerPoint等の [FlateDecode DCTDecode] 二重ラップを剥がす
    let jpeg = strip_to_dct(&stream, &filters)?;
    let comps = jpeg_components(&jpeg);
    let cmyk_app14 = comps == Some(4) && matches!(jpeg_adobe_transform(&jpeg), Some(0 | 2));
    if !matches!(comps, Some(1 | 3)) && !cmyk_app14 {
      if let Some(stripped) = crate::image_opt::strip_jpeg_segments(&jpeg)
        && stripped.len() < original_len
        && let Some(s) = doc
          .objects
          .get_mut(&id)
          .and_then(|o| o.as_stream_mut().ok())
      {
        s.dict.remove(b"DecodeParms");
        s.dict.set("Filter", Object::Name(b"DCTDecode".to_vec()));
        s.set_content(stripped.clone());
        return Ok(Some((original_len as i64 - stripped.len() as i64, false)));
      }
      return Ok(None);
    }
    let decoded = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
      .map_err(|e| format!("JPEGを読めない画像を残した: {e}"))?;
    source_jpeg = Some(jpeg);
    decoded
  } else if decodable(&filters) {
    let raw = match decompress_stream_limited(&stream, MAX_STREAM_DECOMPRESSED_BYTES) {
      Ok(v) => v,
      Err(e) if e.contains("上限") => {
        budget.skipped_stream += 1;
        return Ok(None);
      }
      Err(e) => return Err(format!("画像ストリームを解けない: {e}")),
    };
    let Some(rgb_or_gray) = expand_pixels(&raw, width, height, bpc, &kind) else {
      return Ok(None);
    };
    // 色数の少ない画像 (アイコン・罫線・図表) はJPEG化で劣化するので、
    // 縮小できる場合だけ Flate で再符号化する
    let src_channels = match kind {
      ImageKind::Gray => 1,
      _ => 3,
    };
    photo = looks_like_photo(&rgb_or_gray, src_channels);
    if src_channels == 3 {
      image::DynamicImage::ImageRgb8(
        image::RgbImage::from_raw(width, height, rgb_or_gray).ok_or("画素数が合わない")?,
      )
    } else {
      image::DynamicImage::ImageLuma8(
        image::GrayImage::from_raw(width, height, rgb_or_gray).ok_or("画素数が合わない")?,
      )
    }
  } else {
    return Ok(None); // JPXDecode / JBIG2 / CCITT 等
  };
  if img.width() != width || img.height() != height {
    return Ok(None);
  }
  let img = if matches!(opts.color, Some(ColorTarget::Gray | ColorTarget::Mono)) {
    img.grayscale()
  } else {
    img
  };

  // 表示サイズから目標ピクセル数を決める
  let (mut target_w, mut target_h) = (width, height);
  if opts.dpi > 0.0
    && !no_downscale.contains(&id)
    && let Some(&(w_pt, h_pt)) = display.get(&id)
    && w_pt > 1.0
    && h_pt > 1.0
  {
    let tw = w_pt / 72.0 * opts.dpi;
    let th = h_pt / 72.0 * opts.dpi;
    let scale = (tw / width as f64).min(th / height as f64);
    if scale < 0.85 {
      target_w = ((width as f64 * scale).ceil() as u32).max(1);
      target_h = ((height as f64 * scale).ceil() as u32).max(1);
    }
  }

  // SMask がある場合、縮小するならマスクも同じ倍率で縮小できる場合だけ行う
  let smask_id = dict.get(b"SMask").ok().and_then(|o| o.as_reference().ok());
  let mut smask_new: Option<(ObjectId, Vec<u8>, u32, u32)> = None;
  if (target_w != width || target_h != height)
    && let Some(sid) = smask_id
  {
    match resized_smask(doc, sid, width, height, target_w, target_h) {
      Some(v) => smask_new = Some(v),
      None => {
        target_w = width;
        target_h = height;
      }
    }
  }
  let downscaled = target_w != width || target_h != height;

  let resized = if downscaled {
    img.resize_exact(target_w, target_h, image::imageops::FilterType::CatmullRom)
  } else {
    img
  };
  // 写真はJPEG、図表はグレー化・Indexed・PNG predictor の最小候補、CMYK は Flate 生画素
  let (encoded, filter_name, cs_obj, bpc_out, decode_parms): (
    Vec<u8>,
    &[u8],
    Object,
    i64,
    Option<Dictionary>,
  ) = if opts.color == Some(ColorTarget::Mono) {
    let mono = crate::image_opt::encode_mono_1bit(&resized, opts.mono_threshold, opts.mono_dither);
    (
      mono.data,
      b"FlateDecode",
      mono.colorspace,
      mono.bpc,
      mono.decode_parms,
    )
  } else if photo && channels != 4 {
    let jpeg = encode_jpeg(&resized, channels, opts.quality, opts.sampling)?;
    let cs = if channels == 1 {
      Object::Name(b"DeviceGray".to_vec())
    } else {
      Object::Name(b"DeviceRGB".to_vec())
    };
    (jpeg, b"DCTDecode", cs, 8, None)
  } else if channels == 4 {
    let raw: Vec<u8> = resized
      .to_rgb8()
      .pixels()
      .flat_map(|p| {
        let (r, g, b) = (p[0], p[1], p[2]);
        let k = 255 - r.max(g).max(b);
        if k == 255 {
          [0, 0, 0, 255]
        } else {
          [
            ((255 - r - k) as u32 * 255 / (255 - k) as u32) as u8,
            ((255 - g - k) as u32 * 255 / (255 - k) as u32) as u8,
            ((255 - b - k) as u32 * 255 / (255 - k) as u32) as u8,
            k,
          ]
        }
      })
      .collect();
    (
      flate(&raw),
      b"FlateDecode",
      Object::Name(b"DeviceCMYK".to_vec()),
      8,
      None,
    )
  } else {
    let best = crate::image_opt::encode_best_lossless(&resized, channels);
    (
      best.data,
      b"FlateDecode",
      best.colorspace,
      best.bpc,
      best.decode_parms,
    )
  };
  if encoded.len() >= original_len && !needs_convert {
    if !downscaled
      && let Some(orig_jpeg) = source_jpeg
      && let Some(stripped) = crate::image_opt::strip_jpeg_segments(&orig_jpeg)
      && stripped.len() < original_len
      && let Some(s) = doc
        .objects
        .get_mut(&id)
        .and_then(|o| o.as_stream_mut().ok())
    {
      s.dict.remove(b"DecodeParms");
      s.dict.set("Filter", Object::Name(b"DCTDecode".to_vec()));
      s.set_content(stripped.clone());
      return Ok(Some((original_len as i64 - stripped.len() as i64, false)));
    }
    return Ok(None);
  }
  if let Some((sid, raw, mw, mh)) = smask_new.filter(|_| downscaled)
    && let Some(s) = doc
      .objects
      .get_mut(&sid)
      .and_then(|o| o.as_stream_mut().ok())
  {
    s.set_plain_content(raw);
    s.dict.set("Width", mw as i64);
    s.dict.set("Height", mh as i64);
  }
  let stream = doc
    .objects
    .get_mut(&id)
    .and_then(|o| o.as_stream_mut().ok())
    .ok_or("画像ストリームが消えた")?;
  if let Some(parms) = decode_parms {
    stream.dict.set("DecodeParms", Object::Dictionary(parms));
  } else {
    stream.dict.remove(b"DecodeParms");
  }
  stream.dict.remove(b"Decode");
  stream
    .dict
    .set("Filter", Object::Name(filter_name.to_vec()));
  stream.dict.set("ColorSpace", cs_obj);
  stream.dict.set("BitsPerComponent", bpc_out);
  stream.dict.set("Width", target_w as i64);
  stream.dict.set("Height", target_h as i64);
  stream.set_content(encoded.clone());
  Ok(Some((
    original_len as i64 - encoded.len() as i64,
    downscaled,
  )))
}
