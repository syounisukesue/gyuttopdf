use crate::analyze_metrics::{ImageMetrics, add_skip};
use crate::*;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

const ANALYZE_IMAGE_BUDGET_BYTES: usize = 128 * 1024 * 1024;

fn page_box(doc: &Document, page_id: ObjectId) -> Option<[f64; 4]> {
  let mut cur = Some(page_id);
  for _ in 0..32 {
    let id = cur?;
    let dict = doc.objects.get(&id).and_then(dict_of)?;
    for key in [b"CropBox".as_slice(), b"MediaBox"] {
      if let Some(b) = get_numbers(doc, dict, key, 4) {
        return Some([
          b[0].min(b[2]),
          b[1].min(b[3]),
          b[0].max(b[2]),
          b[1].max(b[3]),
        ]);
      }
    }
    cur = dict.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
  }
  None
}

pub(crate) fn ctm_visible_ratio(ctm: Matrix, pbox: [f64; 4]) -> f64 {
  let pts = [
    (ctm[4], ctm[5]),
    (ctm[0] + ctm[4], ctm[1] + ctm[5]),
    (ctm[2] + ctm[4], ctm[3] + ctm[5]),
    (ctm[0] + ctm[2] + ctm[4], ctm[1] + ctm[3] + ctm[5]),
  ];
  let ix0 = pts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
  let ix1 = pts.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
  let iy0 = pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
  let iy1 = pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
  let area = (ix1 - ix0) * (iy1 - iy0);
  if area <= 0.0 || !area.is_finite() {
    return 0.0;
  }
  let ow = (ix1.min(pbox[2]) - ix0.max(pbox[0])).max(0.0);
  let oh = (iy1.min(pbox[3]) - iy0.max(pbox[1])).max(0.0);
  ((ow * oh) / area).clamp(0.0, 1.0)
}

fn walk_visibility(
  doc: &Document,
  stream_id: ObjectId,
  resources: Option<&Dictionary>,
  pbox: [f64; 4],
  initial_ctm: Matrix,
  stack: &mut Vec<ObjectId>,
  ratios: &mut HashMap<ObjectId, f64>,
) {
  if stack.len() > 12 || stack.contains(&stream_id) {
    return;
  }
  let Some(ops) = parse_content(doc, stream_id) else {
    return;
  };
  let xobjects = resource_map(doc, resources, b"XObject");
  let mut ctm = initial_ctm;
  let mut saved: Vec<Matrix> = Vec::new();
  stack.push(stream_id);
  for op in &ops {
    match op.operator.as_str() {
      "q" => saved.push(ctm),
      "Q" => ctm = saved.pop().unwrap_or(initial_ctm),
      "cm" => {
        if let Some(m) = operands_matrix(op) {
          ctm = mat_mul(m, ctm);
        }
      }
      "Do" => {
        let Some(id) = op
          .operands
          .first()
          .and_then(|o| o.as_name().ok())
          .and_then(|n| xobjects.get(n))
          .and_then(|v| v.as_reference().ok())
        else {
          continue;
        };
        let Some(stream) = doc.objects.get(&id).and_then(|o| o.as_stream().ok()) else {
          continue;
        };
        match get_name(doc, &stream.dict, b"Subtype") {
          Some(b"Image") => {
            let r = ctm_visible_ratio(ctm, pbox);
            let e = ratios.entry(id).or_insert(0.0);
            *e = e.max(r);
          }
          Some(b"Form") => {
            let fm =
              array_matrix(doc, &stream.dict, b"Matrix").unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            let res = get(doc, &stream.dict, b"Resources")
              .and_then(dict_of)
              .cloned();
            walk_visibility(
              doc,
              id,
              res.as_ref().or(resources),
              pbox,
              mat_mul(fm, ctm),
              stack,
              ratios,
            );
          }
          _ => {}
        }
      }
      _ => {}
    }
  }
  stack.pop();
}

fn classify_smask(doc: &Document, smask_id: ObjectId) -> (bool, bool) {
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
      let all_opaque = raw.iter().all(|&b| b == 255);
      let all_binary = !all_opaque && raw.iter().all(|&b| b == 0 || b == 255);
      (all_opaque, all_binary)
    }
    1 => (raw.iter().all(|&b| b == 255), false),
    _ => (false, false),
  }
}

pub(crate) fn analyze_images(
  doc: &Document,
  skipped: &mut BTreeMap<String, usize>,
) -> ImageMetrics {
  let mut m = ImageMetrics::default();
  let mut vis: HashMap<ObjectId, f64> = HashMap::new();
  for (_, page_id) in doc.get_pages() {
    let Some(pbox) = page_box(doc, page_id) else {
      continue;
    };
    let resources = page_resources(doc, page_id);
    for sid in doc.get_page_contents(page_id) {
      let mut stack = Vec::new();
      walk_visibility(
        doc,
        sid,
        resources.as_ref(),
        pbox,
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        &mut stack,
        &mut vis,
      );
    }
  }
  if !vis.is_empty() {
    m.placed_images = vis.len();
    m.avg_visible_ratio = Some(vis.values().sum::<f64>() / vis.len() as f64);
    m.clipped_images = vis.values().filter(|&&r| r < 0.95).count();
  }

  let mut seen_hashes: HashSet<(u32, u32, u8, u64)> = HashSet::new();
  let mut seen_smasks: HashSet<ObjectId> = HashSet::new();
  let mut total_images = 0usize;
  let mut mem_used = 0usize;
  for obj in doc.objects.values() {
    let Object::Stream(stream) = obj else {
      continue;
    };
    if get_name(doc, &stream.dict, b"Subtype") != Some(b"Image".as_slice()) {
      continue;
    }
    total_images += 1;
    let len = stream.content.len();
    let dict = &stream.dict;
    if let Ok(sm_id) = dict.get(b"SMask").and_then(|o| o.as_reference())
      && seen_smasks.insert(sm_id)
    {
      m.smask_total += 1;
      let (opaque, binary) = classify_smask(doc, sm_id);
      if opaque {
        m.smask_trivial_opaque += 1;
      } else if binary {
        m.smask_trivial_binary += 1;
      }
    }
    let width = get_i64(doc, dict, b"Width").unwrap_or(0) as u32;
    let height = get_i64(doc, dict, b"Height").unwrap_or(0) as u32;
    let pixels = (width as u64).saturating_mul(height as u64);
    if width == 0
      || height == 0
      || width > MAX_IMAGE_DIM
      || height > MAX_IMAGE_DIM
      || pixels > MAX_IMAGE_PIXELS
    {
      add_skip(skipped, "image_over_limit", len);
      continue;
    }
    if dict.has(b"Mask") || dict.has(b"ImageMask") {
      add_skip(skipped, "image_mask", len);
      continue;
    }
    let fs = filter_names(stream);
    if fs.iter().any(|f| {
      matches!(
        f.as_slice(),
        b"JPXDecode" | b"JBIG2Decode" | b"CCITTFaxDecode"
      )
    }) {
      add_skip(skipped, "image_jpx_jbig2_ccitt", len);
      continue;
    }
    let Some(kind) = image_kind(doc, dict) else {
      add_skip(skipped, "image_unsupported_colorspace", len);
      continue;
    };
    let is_dct = fs.last().map(|f| f.as_slice()) == Some(b"DCTDecode");
    let decoded: Option<(Vec<u8>, usize)> = if is_dct {
      match strip_to_dct(stream, &fs) {
        Ok(jpeg) => match jpeg_components(&jpeg) {
          Some(1 | 3) => {
            let est = (pixels as usize).saturating_mul(4);
            if mem_used + est <= ANALYZE_IMAGE_BUDGET_BYTES {
              mem_used += est;
              image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
                .ok()
                .map(|img| match img {
                  image::DynamicImage::ImageLuma8(g) => (g.into_raw(), 1),
                  other => (other.to_rgb8().into_raw(), 3),
                })
            } else {
              None
            }
          }
          _ => {
            add_skip(skipped, "image_cmyk_jpeg", len);
            continue;
          }
        },
        Err(_) => continue,
      }
    } else if decodable(&fs) {
      let bpc = get_i64(doc, dict, b"BitsPerComponent").unwrap_or(8);
      let est = (pixels as usize).saturating_mul(4);
      if mem_used + est <= ANALYZE_IMAGE_BUDGET_BYTES {
        mem_used += est;
        decompress_stream_limited(stream, MAX_STREAM_DECOMPRESSED_BYTES)
          .ok()
          .and_then(|raw| expand_pixels(&raw, width, height, bpc, &kind))
          .map(|px| {
            (
              px,
              if matches!(kind, ImageKind::Gray) {
                1
              } else {
                3
              },
            )
          })
      } else {
        None
      }
    } else {
      add_skip(skipped, "image_unsupported_filter", len);
      continue;
    };
    let Some((px, ch)) = decoded else { continue };
    m.analyzed_images += 1;
    let mut h = DefaultHasher::new();
    px.hash(&mut h);
    if !seen_hashes.insert((width, height, ch as u8, h.finish())) {
      m.duplicate_images += 1;
      m.duplicate_bytes += len;
    }
    if ch == 1 {
      m.gray_images += 1;
    } else if px
      .as_chunks::<3>()
      .0
      .iter()
      .all(|c| c[0] == c[1] && c[1] == c[2])
    {
      m.rgb_effectively_gray += 1;
      m.rgb_effectively_gray_bytes += len;
    }
    let mut colors: HashSet<u32> = HashSet::new();
    let mut over = false;
    for chunk in px.chunks_exact(ch) {
      let key = chunk.iter().fold(0u32, |acc, &b| (acc << 8) | b as u32);
      colors.insert(key);
      if colors.len() > 256 {
        over = true;
        break;
      }
    }
    if !over {
      if colors.len() <= 2 {
        m.colors_le_2 += 1;
      }
      if colors.len() <= 16 {
        m.colors_le_16 += 1;
      }
      m.colors_le_256 += 1;
    }
  }
  if total_images > 0 {
    m.duplicate_ratio = m.duplicate_images as f64 / total_images as f64;
  }
  if m.analyzed_images > 0 {
    m.grayscale_ratio = (m.gray_images + m.rgb_effectively_gray) as f64 / m.analyzed_images as f64;
  }
  m
}
