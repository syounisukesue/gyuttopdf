use crate::*;

// ---------- フォントのサブセット化 ----------

pub(crate) struct FontJob {
  pub(crate) descendant_id: ObjectId,
  pub(crate) descriptor_id: Option<ObjectId>,
  pub(crate) font_file_id: ObjectId,
  /// CID → GID (Identity なら None)
  pub(crate) cid_to_gid: Option<Vec<u16>>,
  pub(crate) used_cids: BTreeSet<u16>,
}

// Microsoft Print To PDF などは DescendantFonts と FontDescriptor を
// 直接辞書で書く。後段は間接オブジェクト前提なので、ここで昇格させる。
fn promote_direct_font_dicts(doc: &mut Document) {
  let font_ids: Vec<ObjectId> = doc
    .objects
    .iter()
    .filter(|(_, o)| {
      dict_of(o).is_some_and(|d| get_name(doc, d, b"Subtype") == Some(b"Type0".as_slice()))
    })
    .map(|(id, _)| *id)
    .collect();
  for font_id in font_ids {
    let direct = match doc.objects.get(&font_id).and_then(dict_of) {
      Some(font) => match get(doc, font, b"DescendantFonts").and_then(|o| o.as_array().ok()) {
        Some(arr) if arr.len() == 1 => match &arr[0] {
          Object::Dictionary(d) => Some(d.clone()),
          _ => None,
        },
        _ => None,
      },
      None => None,
    };
    if let Some(descendant) = direct {
      let descendant_id = doc.add_object(Object::Dictionary(descendant));
      if let Some(font) = doc.objects.get_mut(&font_id).and_then(dict_of_mut) {
        font.set("DescendantFonts", vec![Object::Reference(descendant_id)]);
      }
    }
  }
  // FontDescriptor が直接辞書のフォント (子孫・単純フォント共通)
  let holder_ids: Vec<ObjectId> = doc
    .objects
    .iter()
    .filter(|(_, o)| {
      dict_of(o).is_some_and(|d| matches!(d.get(b"FontDescriptor"), Ok(Object::Dictionary(_))))
    })
    .map(|(id, _)| *id)
    .collect();
  for holder_id in holder_ids {
    let direct = match doc.objects.get(&holder_id).and_then(dict_of) {
      Some(d) => match d.get(b"FontDescriptor") {
        Ok(Object::Dictionary(desc)) => Some(desc.clone()),
        _ => None,
      },
      None => None,
    };
    if let Some(descriptor) = direct {
      let descriptor_id = doc.add_object(Object::Dictionary(descriptor));
      if let Some(d) = doc.objects.get_mut(&holder_id).and_then(dict_of_mut) {
        d.set("FontDescriptor", Object::Reference(descriptor_id));
      }
    }
  }
}
pub(crate) fn subset_fonts(
  doc: &mut Document,
  contexts: &[Context],
  opts: &Opts,
  stats: &mut Stats,
) {
  promote_direct_font_dicts(doc);
  // フォーム入力で後から文字を描く経路は、DAで指定されたフォントに
  // ASCII範囲と既存の入力値を残すことで扱う。それ以外は見送る。
  let form_fonts = match collect_form_fonts(doc) {
    Ok(v) => v,
    Err(msg) => {
      stats.notes.push(msg);
      return;
    }
  };

  // コンテンツを解析し、フォントごとの使用コードを集める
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
      // 厳密解析に失敗するストリームは、文字列だけ拾う走査で代替する。
      // 書き換えはできないので単純フォント変換は見送る。
      let (ok, font) = fallback_collect(doc, ctx, &mut fallback_used, last_font);
      last_font = font;
      if !ok {
        stats.notes.push(format!(
          "読めないコンテンツストリーム ({} {}) があるためフォントのサブセット化を見送った",
          ctx.stream_id.0, ctx.stream_id.1
        ));
        return;
      }
      has_fallback = true;
      continue;
    };
    // 次のストリームへフォント状態を引き継ぐ (コンテンツ配列の分割対策)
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
              // 資源辞書に無いフォント名は、継承された資源で
              // 解決される可能性がある。使用グリフを確定できない。
              stats
                .notes
                .push("資源辞書に無いフォント名があるためサブセット化を見送った".into());
              return;
            }
            if current.is_none() {
              stats
                .notes
                .push("直接辞書のフォントがあるためサブセット化を見送った".into());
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
  for (font_id, codes) in &form_fonts {
    used_codes
      .entry(*font_id)
      .or_default()
      .extend(codes.iter().copied());
  }
  if !form_fonts.is_empty() {
    stats.notes.push(
      "フォーム用フォントはASCII範囲と既存の入力値だけ残した (日本語入力は欠ける場合がある)".into(),
    );
  }

  // 単純フォントを Type0 へ変換する (文字列は2バイト化される)
  if has_fallback {
    stats
      .notes
      .push("解析できないストリームがあるため単純フォント変換を見送った".into());
  } else {
    stats.type1_converted = convert_type1_fonts(doc, &used_codes, stats);
    convert_simple_fonts(doc, &mut ctx_ops, &used_codes, stats);
  }

  // 使用CIDの収集。キーは Type0 フォント辞書のオブジェクトID。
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

  // 文書内の全Type0フォントを調べ、適格なものだけジョブ化する。
  // 同じ FontFile2 を共有するフォントが1つでも不適格なら、そのファイルは触らない。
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
    match font_job(doc, fid, used.get(&fid)) {
      Ok(Some(job)) => jobs.push(job),
      Ok(None) => {}
      Err(Some(file_id)) => {
        ineligible_files.insert(file_id);
      }
      Err(None) => {}
    }
  }
  // 対象外のフォント (単純フォント等) と FontFile2 を共有している場合も触らない。
  // 共有先のグリフが消えて文字が欠けるため。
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

  // FontFile2 ごとにまとめ、GIDの和集合で1回だけサブセット化する
  let mut by_file: BTreeMap<ObjectId, Vec<FontJob>> = BTreeMap::new();
  for job in jobs {
    by_file.entry(job.font_file_id).or_default().push(job);
  }

  for (file_id, file_jobs) in by_file {
    // 同じ子孫フォントを共有する Type0 フォントが複数あると、
    // CIDToGIDMap を後から上書きして先の使用グリフが消える。
    // 子孫フォントごとに使用CIDを統合してから処理する。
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
      .and_then(|s| s.decompressed_content().ok())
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
      stats
        .notes
        .push("サブセット化に失敗したフォントをそのまま残した".into());
      continue;
    };

    if opts.strip_hinting
      && let Some(stripped) = strip_hinting(&subset)
      && stripped.len() < subset.len()
    {
      subset = stripped;
    }

    // 各フォントの新しい CIDToGIDMap を作る (ページ側のCIDは変えない)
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
  // Identity-H/V 前提で2バイトずつ。対象フォント側で Encoding を確認するので、
  // ここでは数えるだけ。奇数バイトの末尾は無視する。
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

/// Ok(Some(job)): 適格。Ok(None): 対象外で問題なし。
/// Err(Some(file_id)): そのFontFileを共有する他フォントも含めて触るな。
/// Err(None): 対象外。
pub(crate) fn font_job(
  doc: &Document,
  font_id: ObjectId,
  used_cids: Option<&BTreeSet<u16>>,
) -> Result<Option<FontJob>, Option<ObjectId>> {
  let font = doc.objects.get(&font_id).and_then(dict_of).ok_or(None)?;
  // Encoding は Identity-H/V のみ (コード=CIDが保証される)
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
    // CIDFontType0 (CFF) や Type1 系は今回対象外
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
    // 使われていないフォント。共有ファイルの他フォントの都合で
    // グリフが消えると困るので、このファイルは触らない。
    return Err(Some(font_file_id));
  };
  let cid_to_gid = match descendant.get(b"CIDToGIDMap") {
    Err(_) => None, // 既定は Identity
    Ok(obj) => {
      let (_, resolved) = deref(doc, obj).ok_or(Some(font_file_id))?;
      match resolved {
        Object::Name(n) if n == b"Identity" => None,
        Object::Stream(s) => {
          let data = s.decompressed_content().map_err(|_| Some(font_file_id))?;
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
