use crate::*;

// ---------- Font subsetting ----------

pub(crate) struct FontJob {
  pub(crate) descendant_id: ObjectId,
  pub(crate) descriptor_id: Option<ObjectId>,
  pub(crate) font_file_id: ObjectId,
  /// CID -> GID (None for Identity)
  pub(crate) cid_to_gid: Option<Vec<u16>>,
  pub(crate) used_cids: BTreeSet<u16>,
}

pub(crate) fn subset_fonts(
  doc: &mut Document,
  contexts: &[Context],
  opts: &Opts,
  stats: &mut Stats,
) {
  promote_direct_font_dicts(doc);
  // Text drawn later by form input is handled by keeping the ASCII range
  // and existing input values for the font named in DA. The rest is skipped.
  let form_fonts = match collect_form_fonts(doc) {
    Ok(v) => v,
    Err(msg) => {
      stats.notes.push(msg);
      return;
    }
  };

  // Parse the content and collect the codes used per font
  let mut ctx_ops: Vec<CtxOps> = Vec::new();
  let mut fallback_used: HashMap<ObjectId, Vec<Vec<u8>>> = HashMap::new();
  let mut has_fallback = false;
  let mut last_page: Option<ObjectId> = None;
  let mut last_font: Option<ObjectId> = None;
  for ctx in contexts {
    if ctx.page != last_page {
      last_font = None;
      last_page = ctx.page;
    }
    let Some(ops) = parse_content(doc, ctx.stream_id) else {
      // A stream that fails strict parsing falls back to a scan that only
      // picks up strings. It cannot be rewritten, so simple-font conversion is skipped.
      let (ok, font) = fallback_collect(doc, ctx, &mut fallback_used, last_font);
      last_font = font;
      if !ok {
        stats.notes.push(crate::msg!(
          "fonts.unreadable_content_stream",
          ctx.stream_id.0,
          ctx.stream_id.1
        ));
        return;
      }
      has_fallback = true;
      continue;
    };
    // Carry the font state into the next stream (for split content arrays)
    {
      let fonts = resource_map(doc, ctx.resources.as_ref(), b"Font");
      for op in &ops {
        if op.operator == "Tf"
          && let Some(name) = op.operands.first().and_then(|o| o.as_name().ok())
          && let Some(id) = fonts.get(name).and_then(|v| v.as_reference().ok())
        {
          last_font = Some(id);
        }
      }
    }
    ctx_ops.push(CtxOps {
      stream_id: ctx.stream_id,
      resources: ctx.resources.clone(),
      ops,
      page: ctx.page,
    });
  }
  let mut used_codes: HashMap<ObjectId, BTreeSet<u8>> = HashMap::new();
  let mut last_page: Option<ObjectId> = None;
  let mut last_font: Option<ObjectId> = None;
  for ctx in &ctx_ops {
    if ctx.page != last_page {
      last_font = None;
      last_page = ctx.page;
    }
    let fonts = resource_map(doc, ctx.resources.as_ref(), b"Font");
    let mut current: Option<ObjectId> = last_font;
    for op in &ctx.ops {
      match op.operator.as_str() {
        "Tf" => {
          let name = op.operands.first().and_then(|o| o.as_name().ok());
          current = name
            .and_then(|n| fonts.get(n))
            .and_then(|v| v.as_reference().ok());
          if let Some(n) = name {
            if !fonts.contains_key(n) {
              // A font name missing from the resource dictionary may be resolved
              // through inherited resources. The used glyphs cannot be pinned down.
              stats
                .notes
                .push(crate::msg!("fonts.font_name_not_in_resources"));
              return;
            }
            if current.is_none() {
              stats.notes.push(crate::msg!("fonts.direct_dict_font"));
              return;
            }
          }
        }
        "Tj" | "'" | "\"" => {
          if let (Some(fid), Some(bytes)) =
            (current, op.operands.iter().find_map(|o| o.as_str().ok()))
          {
            used_codes
              .entry(fid)
              .or_default()
              .extend(bytes.iter().copied());
          }
        }
        "TJ" => {
          if let (Some(fid), Some(arr)) =
            (current, op.operands.first().and_then(|o| o.as_array().ok()))
          {
            for item in arr {
              if let Ok(bytes) = item.as_str() {
                used_codes
                  .entry(fid)
                  .or_default()
                  .extend(bytes.iter().copied());
              }
            }
          }
        }
        _ => {}
      }
    }
    last_font = current;
  }
  let protected_form_fonts: HashSet<ObjectId> = if opts.subset_form_fonts {
    for (font_id, codes) in &form_fonts {
      used_codes
        .entry(*font_id)
        .or_default()
        .extend(codes.iter().copied());
    }
    HashSet::new()
  } else {
    form_fonts.keys().copied().collect()
  };
  if !form_fonts.is_empty() {
    if opts.subset_form_fonts {
      stats.notes.push(crate::msg!("fonts.form_fonts_ascii_only"));
    } else {
      stats.notes.push(crate::msg!(
        "fonts.form_fonts_excluded",
        protected_form_fonts.len()
      ));
    }
  }

  // Convert simple fonts to Type0 (strings become 2-byte)
  if has_fallback {
    stats
      .notes
      .push(crate::msg!("fonts.simple_font_skipped_unparseable"));
  } else {
    stats.type1_converted = convert_type1_fonts(doc, &used_codes, &protected_form_fonts, stats);
    convert_simple_fonts(doc, &mut ctx_ops, &used_codes, &protected_form_fonts, stats);
  }

  // Collect used CIDs. The key is the Type0 font dictionary object ID.
  let mut used: HashMap<ObjectId, BTreeSet<u16>> = HashMap::new();
  for ctx in &ctx_ops {
    let fonts = resource_map(doc, ctx.resources.as_ref(), b"Font");
    let mut current: Option<ObjectId> = None;
    for op in &ctx.ops {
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
            collect_cids(&mut used, fid, bytes);
          }
        }
        "TJ" => {
          if let (Some(fid), Some(arr)) =
            (current, op.operands.first().and_then(|o| o.as_array().ok()))
          {
            for item in arr {
              if let Ok(bytes) = item.as_str() {
                collect_cids(&mut used, fid, bytes);
              }
            }
          }
        }
        _ => {}
      }
    }
  }

  for (font_id, strings) in &fallback_used {
    for bytes in strings {
      collect_cids(&mut used, *font_id, bytes);
    }
  }

  // Examine every Type0 font in the document and turn only eligible ones into jobs.
  // If even one font sharing a FontFile2 is ineligible, leave that file alone.
  let mut jobs: Vec<FontJob> = Vec::new();
  let mut ineligible_files: HashSet<ObjectId> = HashSet::new();
  let type0_ids: Vec<ObjectId> = doc
    .objects
    .iter()
    .filter(|(_, o)| {
      dict_of(o)
        .map(|d| get_name(doc, d, b"Subtype") == Some(b"Type0".as_slice()))
        .unwrap_or(false)
    })
    .map(|(id, _)| *id)
    .collect();

  for fid in type0_ids {
    if protected_form_fonts.contains(&fid) {
      if let Some(file_id) = type0_font_file2(doc, fid) {
        ineligible_files.insert(file_id);
      }
      continue;
    }
    match font_job(doc, fid, used.get(&fid)) {
      Ok(Some(job)) => jobs.push(job),
      Ok(None) => {}
      Err(Some(file_id)) => {
        ineligible_files.insert(file_id);
      }
      Err(None) => {}
    }
  }
  // Also leave it alone when the FontFile2 is shared with a font outside the scope (such as a simple font).
  // Otherwise glyphs would vanish for the sharing font and characters would drop out.
  {
    let job_files: HashSet<ObjectId> = jobs.iter().map(|j| j.font_file_id).collect();
    let job_descriptors: HashSet<ObjectId> = jobs.iter().filter_map(|j| j.descriptor_id).collect();
    fn walk(
      obj: &Object,
      owner: Option<ObjectId>,
      job_files: &HashSet<ObjectId>,
      job_descriptors: &HashSet<ObjectId>,
      ineligible: &mut HashSet<ObjectId>,
      depth: usize,
    ) {
      if depth > 8 {
        return;
      }
      match obj {
        Object::Dictionary(d) | Object::Stream(lopdf::Stream { dict: d, .. }) => {
          for key in [b"FontFile".as_slice(), b"FontFile2", b"FontFile3"] {
            if let Ok(file_id) = d.get(key).and_then(|o| o.as_reference())
              && job_files.contains(&file_id)
              && !owner
                .map(|id| job_descriptors.contains(&id))
                .unwrap_or(false)
            {
              ineligible.insert(file_id);
            }
          }
          for (_, v) in d.iter() {
            walk(v, None, job_files, job_descriptors, ineligible, depth + 1);
          }
        }
        Object::Array(a) => {
          for v in a {
            walk(v, None, job_files, job_descriptors, ineligible, depth + 1);
          }
        }
        _ => {}
      }
    }
    for (id, obj) in &doc.objects {
      walk(
        obj,
        Some(*id),
        &job_files,
        &job_descriptors,
        &mut ineligible_files,
        0,
      );
    }
  }
  jobs.retain(|j| !ineligible_files.contains(&j.font_file_id));

  // Group by FontFile2 and subset once with the union of GIDs
  let mut by_file: BTreeMap<ObjectId, Vec<FontJob>> = BTreeMap::new();
  for job in jobs {
    by_file.entry(job.font_file_id).or_default().push(job);
  }

  for (file_id, file_jobs) in by_file {
    // When several Type0 fonts share a descendant font, overwriting the
    // CIDToGIDMap later would erase glyphs used by the earlier ones.
    // Merge the used CIDs per descendant font before processing.
    let mut merged: BTreeMap<ObjectId, FontJob> = BTreeMap::new();
    for job in file_jobs {
      match merged.get_mut(&job.descendant_id) {
        Some(existing) => existing.used_cids.extend(job.used_cids),
        None => {
          merged.insert(job.descendant_id, job);
        }
      }
    }
    let file_jobs: Vec<FontJob> = merged.into_values().collect();
    let Some(font_bytes) = doc
      .objects
      .get(&file_id)
      .and_then(|o| o.as_stream().ok())
      .and_then(|s| {
        s.decompressed_content_with_limit(MAX_STREAM_DECOMPRESSED_BYTES)
          .ok()
      })
    else {
      continue;
    };
    let original_stream_len = doc
      .objects
      .get(&file_id)
      .and_then(|o| o.as_stream().ok())
      .map(|s| s.content.len())
      .unwrap_or(0);

    let mut gids: BTreeSet<u16> = BTreeSet::new();
    gids.insert(0); // .notdef
    for job in &file_jobs {
      for cid in &job.used_cids {
        gids.insert(cid_to_gid(job, *cid));
      }
    }
    let gid_list: Vec<u16> = gids.iter().copied().collect();
    let remapper = subsetter::GlyphRemapper::new_from_glyphs_sorted(&gid_list);
    let Ok(mut subset) = subsetter::subset(&font_bytes, 0, &remapper) else {
      stats.notes.push(crate::msg!("fonts.subset_failed_kept"));
      continue;
    };

    if opts.strip_hinting
      && let Some(stripped) = strip_hinting(&subset)
      && stripped.len() < subset.len()
    {
      subset = stripped;
    }

    // Build each font's new CIDToGIDMap (page-side CIDs stay unchanged)
    let mut new_maps: Vec<(ObjectId, Vec<u8>)> = Vec::new();
    let mut maps_len = 0usize;
    for job in &file_jobs {
      let max_cid = job.used_cids.iter().max().copied().unwrap_or(0) as usize;
      let mut map = vec![0u8; (max_cid + 1) * 2];
      for cid in &job.used_cids {
        let old_gid = cid_to_gid(job, *cid);
        if let Some(new_gid) = remapper.get(old_gid) {
          map[*cid as usize * 2] = (new_gid >> 8) as u8;
          map[*cid as usize * 2 + 1] = (new_gid & 0xff) as u8;
        }
      }
      maps_len += flate(&map).len();
      new_maps.push((job.descendant_id, map));
    }

    let new_total = flate(&subset).len() + maps_len;
    if new_total >= original_stream_len {
      continue;
    }

    let subset_len = subset.len();
    if let Some(stream) = doc
      .objects
      .get_mut(&file_id)
      .and_then(|o| o.as_stream_mut().ok())
    {
      stream.set_plain_content(subset);
      stream.dict.set("Length1", subset_len as i64);
    }
    for (descendant_id, map) in new_maps {
      let map_id = doc.add_object(Stream::new(Dictionary::new(), map));
      if let Some(d) = doc.objects.get_mut(&descendant_id).and_then(dict_of_mut) {
        d.set("CIDToGIDMap", Object::Reference(map_id));
      }
      stats.fonts_subset += 1;
    }
    stats.font_bytes_saved += original_stream_len as i64 - new_total as i64;
  }
}

pub(crate) fn collect_cids(
  used: &mut HashMap<ObjectId, BTreeSet<u16>>,
  font_id: ObjectId,
  bytes: &[u8],
) {
  // Two bytes at a time, assuming Identity-H/V. Encoding is checked on
  // the target font side, so this only counts. An odd trailing byte is ignored.
  let set = used.entry(font_id).or_default();
  for pair in bytes.as_chunks::<2>().0 {
    set.insert(u16::from_be_bytes([pair[0], pair[1]]));
  }
}

pub(crate) fn cid_to_gid(job: &FontJob, cid: u16) -> u16 {
  match &job.cid_to_gid {
    None => cid,
    Some(map) => map.get(cid as usize).copied().unwrap_or(0),
  }
}

fn type0_font_file2(doc: &Document, font_id: ObjectId) -> Option<ObjectId> {
  let font = doc.objects.get(&font_id).and_then(dict_of)?;
  let descendants = get(doc, font, b"DescendantFonts")?.as_array().ok()?;
  let descendant_id = descendants.first()?.as_reference().ok()?;
  let descendant = doc.objects.get(&descendant_id).and_then(dict_of)?;
  let descriptor = get(doc, descendant, b"FontDescriptor").and_then(dict_of)?;
  descriptor.get(b"FontFile2").ok()?.as_reference().ok()
}

/// Ok(Some(job)): eligible. Ok(None): out of scope, no problem.
/// Err(Some(file_id)): do not touch this FontFile or other fonts sharing it.
/// Err(None): out of scope.
pub(crate) fn font_job(
  doc: &Document,
  font_id: ObjectId,
  used_cids: Option<&BTreeSet<u16>>,
) -> Result<Option<FontJob>, Option<ObjectId>> {
  let font = doc.objects.get(&font_id).and_then(dict_of).ok_or(None)?;
  // Encoding is Identity-H/V only (code = CID is guaranteed)
  let encoding_ok = matches!(
    get_name(doc, font, b"Encoding"),
    Some(b"Identity-H") | Some(b"Identity-V")
  );
  let descendants = get(doc, font, b"DescendantFonts")
    .and_then(|o| o.as_array().ok())
    .ok_or(None)?;
  if descendants.len() != 1 {
    return Err(None);
  }
  let descendant_id = descendants[0].as_reference().map_err(|_| None)?;
  let descendant = doc
    .objects
    .get(&descendant_id)
    .and_then(dict_of)
    .ok_or(None)?;
  if get_name(doc, descendant, b"Subtype") != Some(b"CIDFontType2".as_slice()) {
    // CIDFontType0 (CFF) and Type1 fonts are out of scope here
    return Err(None);
  }
  let descriptor_id = descendant
    .get(b"FontDescriptor")
    .ok()
    .and_then(|o| o.as_reference().ok());
  let descriptor = get(doc, descendant, b"FontDescriptor")
    .and_then(dict_of)
    .ok_or(None)?;
  let font_file_id = descriptor
    .get(b"FontFile2")
    .ok()
    .and_then(|o| o.as_reference().ok())
    .ok_or(None)?;
  if !encoding_ok {
    return Err(Some(font_file_id));
  }
  let Some(used) = used_cids.filter(|u| !u.is_empty()) else {
    // An unused font. Do not touch this file, or glyphs could vanish
    // for another font sharing it.
    return Err(Some(font_file_id));
  };
  let cid_to_gid = match descendant.get(b"CIDToGIDMap") {
    Err(_) => None, // default is Identity
    Ok(obj) => {
      let (_, resolved) = deref(doc, obj).ok_or(Some(font_file_id))?;
      match resolved {
        Object::Name(n) if n == b"Identity" => None,
        Object::Stream(s) => {
          let data = s
            .decompressed_content_with_limit(MAX_STREAM_DECOMPRESSED_BYTES)
            .map_err(|_| Some(font_file_id))?;
          Some(
            data
              .as_chunks::<2>()
              .0
              .iter()
              .map(|p| u16::from_be_bytes([p[0], p[1]]))
              .collect(),
          )
        }
        _ => return Err(Some(font_file_id)),
      }
    }
  };
  let mut used_cids = used.clone();
  used_cids.insert(0);
  Ok(Some(FontJob {
    descendant_id,
    descriptor_id,
    font_file_id,
    cid_to_gid,
    used_cids,
  }))
}
