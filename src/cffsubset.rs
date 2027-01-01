use crate::cffbuild::subset_cff;
use crate::cffread::parse_cff;
use crate::*;

// ---------- Subsetting of CIDFontType0 (CFF) fonts ----------
//
// Targets Type0 / Identity-H and -V / CIDFontType0 / FontFile3 (CIDFontType0C).
// Used CIDs are collected from the content, and fonts sharing one FontFile3
// are processed once with the union of used CIDs. If an ineligible font
// shares the file, that file is left alone.

struct CffJob {
  type0_id: ObjectId,
  file_id: ObjectId,
  used_cids: BTreeSet<u16>,
}

type CollectedCids = (HashMap<ObjectId, BTreeSet<u16>>, HashSet<ObjectId>);

/// Collect used CIDs per Type0 font.
/// None when they cannot be pinned down (skip everything).
fn collect_used_cids(
  doc: &Document,
  contexts: &[Context],
  subset_form_fonts: bool,
  stats: &mut Stats,
) -> Option<CollectedCids> {
  let mut used: HashMap<ObjectId, BTreeSet<u16>> = HashMap::new();
  let mut fallback_used: HashMap<ObjectId, Vec<Vec<u8>>> = HashMap::new();
  let mut last_page: Option<ObjectId> = None;
  let mut last_font: Option<ObjectId> = None;
  for ctx in contexts {
    if ctx.page != last_page {
      last_font = None;
      last_page = ctx.page;
    }
    let Some(ops) = parse_content(doc, ctx.stream_id) else {
      let (ok, font) = fallback_collect(doc, ctx, &mut fallback_used, last_font);
      last_font = font;
      if !ok {
        stats
          .notes
          .push(crate::msg!("cffsubset.unreadable_stream_skipped"));
        return None;
      }
      continue;
    };
    let fonts = resource_map(doc, ctx.resources.as_ref(), b"Font");
    let mut current: Option<ObjectId> = last_font;
    for op in &ops {
      match op.operator.as_str() {
        "Tf" => {
          let name = op.operands.first().and_then(|o| o.as_name().ok());
          current = name
            .and_then(|n| fonts.get(n))
            .and_then(|v| v.as_reference().ok());
          if let Some(n) = name {
            if !fonts.contains_key(n) {
              stats
                .notes
                .push(crate::msg!("cffsubset.font_name_not_in_resources"));
              return None;
            }
            if current.is_none() {
              stats.notes.push(crate::msg!("cffsubset.direct_dict_font"));
              return None;
            }
          }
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
    last_font = current;
  }
  for (font_id, strings) in &fallback_used {
    for bytes in strings {
      collect_cids(&mut used, *font_id, bytes);
    }
  }
  let mut protected = HashSet::new();
  match collect_form_fonts(doc) {
    Ok(form_fonts) => {
      if subset_form_fonts {
        for (font_id, codes) in &form_fonts {
          let entry = used.entry(*font_id).or_default();
          entry.extend(0x20..=0x7e);
          let bytes: Vec<u8> = codes.iter().copied().collect();
          collect_cids(&mut used, *font_id, &bytes);
        }
      } else {
        protected.extend(form_fonts.keys().copied());
      }
    }
    Err(msg) => {
      stats.notes.push(msg);
      return None;
    }
  }
  Some((used, protected))
}

fn type0_font_file3(doc: &Document, font_id: ObjectId) -> Option<ObjectId> {
  let font = doc.objects.get(&font_id).and_then(dict_of)?;
  let descendants = get(doc, font, b"DescendantFonts")?.as_array().ok()?;
  let descendant_id = descendants.first()?.as_reference().ok()?;
  let descendant = doc.objects.get(&descendant_id).and_then(dict_of)?;
  let descriptor = get(doc, descendant, b"FontDescriptor").and_then(dict_of)?;
  descriptor.get(b"FontFile3").ok()?.as_reference().ok()
}

/// For a target font, return the FontFile3 ID.
/// Err(Some(file_id)) means do not touch other fonts sharing that file either.
fn cff_job(
  doc: &Document,
  font_id: ObjectId,
  used_cids: Option<&BTreeSet<u16>>,
) -> Result<Option<CffJob>, Option<ObjectId>> {
  let font = doc.objects.get(&font_id).and_then(dict_of).ok_or(None)?;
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
  if get_name(doc, descendant, b"Subtype") != Some(b"CIDFontType0".as_slice()) {
    return Err(None);
  }
  let descriptor = get(doc, descendant, b"FontDescriptor")
    .and_then(dict_of)
    .ok_or(None)?;
  let file_id = descriptor
    .get(b"FontFile3")
    .ok()
    .and_then(|o| o.as_reference().ok())
    .ok_or(None)?;
  let stream = doc.objects.get(&file_id).and_then(|o| o.as_stream().ok());
  let subtype_ok = stream.map(|s| s.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()))
    == Some(Some(b"CIDFontType0C".as_slice()));
  if !encoding_ok || !subtype_ok {
    return Err(Some(file_id));
  }
  let Some(used) = used_cids.filter(|u| !u.is_empty()) else {
    // An unused font. Glyphs in the shared file must not vanish
    return Err(Some(file_id));
  };
  let mut used_cids = used.clone();
  used_cids.insert(0);
  Ok(Some(CffJob {
    type0_id: font_id,
    file_id,
    used_cids,
  }))
}

pub(crate) fn subset_cff_fonts(
  doc: &mut Document,
  contexts: &[Context],
  subset_form_fonts: bool,
  stats: &mut Stats,
) -> usize {
  let Some((used, protected_form_fonts)) =
    collect_used_cids(doc, contexts, subset_form_fonts, stats)
  else {
    return 0;
  };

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

  let mut jobs: Vec<CffJob> = Vec::new();
  let mut ineligible_files: HashSet<ObjectId> = HashSet::new();
  for fid in type0_ids {
    if protected_form_fonts.contains(&fid) {
      if let Some(file_id) = type0_font_file3(doc, fid) {
        ineligible_files.insert(file_id);
      }
      continue;
    }
    match cff_job(doc, fid, used.get(&fid)) {
      Ok(Some(job)) => jobs.push(job),
      Ok(None) => {}
      Err(Some(file_id)) => {
        ineligible_files.insert(file_id);
      }
      Err(None) => {}
    }
  }
  // If the same FontFile3 is referenced from a dictionary outside the scope, leave it alone
  {
    let job_files: HashSet<ObjectId> = jobs.iter().map(|j| j.file_id).collect();
    let mut referenced: HashMap<ObjectId, usize> = HashMap::new();
    fn walk(
      obj: &Object,
      job_files: &HashSet<ObjectId>,
      counts: &mut HashMap<ObjectId, usize>,
      depth: usize,
    ) {
      if depth > 8 {
        return;
      }
      match obj {
        Object::Dictionary(d) | Object::Stream(Stream { dict: d, .. }) => {
          if let Ok(file_id) = d.get(b"FontFile3").and_then(|o| o.as_reference())
            && job_files.contains(&file_id)
          {
            *counts.entry(file_id).or_default() += 1;
          }
          for (_, v) in d.iter() {
            walk(v, job_files, counts, depth + 1);
          }
        }
        Object::Array(a) => {
          for v in a {
            walk(v, job_files, counts, depth + 1);
          }
        }
        _ => {}
      }
    }
    for obj in doc.objects.values() {
      walk(obj, &job_files, &mut referenced, 0);
    }
    // A file whose reference count does not match the jobs is used elsewhere too
    let mut job_refs: HashMap<ObjectId, usize> = HashMap::new();
    for job in &jobs {
      *job_refs.entry(job.file_id).or_default() += 1;
    }
    for (file_id, count) in referenced {
      if job_refs.get(&file_id).copied().unwrap_or(0) < count {
        ineligible_files.insert(file_id);
      }
    }
  }
  jobs.retain(|j| !ineligible_files.contains(&j.file_id));

  // Merge used CIDs per FontFile3 and process once
  let mut by_file: BTreeMap<ObjectId, (Vec<ObjectId>, BTreeSet<u16>)> = BTreeMap::new();
  for job in jobs {
    let entry = by_file.entry(job.file_id).or_default();
    entry.0.push(job.type0_id);
    entry.1.extend(job.used_cids);
  }

  let mut done = 0;
  for (file_id, (type0_ids, used_cids)) in by_file {
    let Some(stream) = doc.objects.get(&file_id).and_then(|o| o.as_stream().ok()) else {
      continue;
    };
    let original_stream_len = stream.content.len();
    let Some(font_bytes) = stream
      .decompressed_content_with_limit(MAX_STREAM_DECOMPRESSED_BYTES)
      .ok()
    else {
      stats.notes.push(crate::msg!("cffsubset.unreadable_kept"));
      continue;
    };
    let subset = match parse_cff(&font_bytes).and_then(|font| subset_cff(&font, &used_cids)) {
      Ok(v) => v,
      Err(msg) => {
        stats
          .notes
          .push(crate::msg!("cffsubset.subset_skipped", msg));
        continue;
      }
    };
    let new_len = flate(&subset).len();
    if new_len >= original_stream_len {
      continue;
    }
    if let Some(stream) = doc
      .objects
      .get_mut(&file_id)
      .and_then(|o| o.as_stream_mut().ok())
    {
      stream.set_plain_content(subset);
      stream.dict.remove(b"Length1");
    }
    stats.fonts_subset += type0_ids.len();
    stats.font_bytes_saved += original_stream_len as i64 - new_len as i64;
    done += type0_ids.len();
  }
  done
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn empty_document() {
    let mut doc = Document::new();
    let mut stats = Stats::default();
    assert_eq!(subset_cff_fonts(&mut doc, &[], false, &mut stats), 0);
  }
}
