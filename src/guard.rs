use crate::*;

// Safety checks for the input PDF, limits for huge or corrupt PDFs, and
// self-verification of the output. lopdf decrypts with an empty user
// password automatically and drops /Encrypt from the trailer, so encryption
// is detected on the raw bytes before loading.

pub(crate) const MAX_STREAM_DECOMPRESSED_BYTES: usize = 64 * 1024 * 1024;
pub(crate) const MAX_RECURSION_DEPTH: usize = 64;
pub(crate) const MAX_IMAGE_DIM: u32 = 32_768;
pub(crate) const MAX_IMAGE_PIXELS: u64 = 64_000_000;
pub(crate) const MAX_IMAGE_MEMORY_BYTES: usize = 256 * 1024 * 1024;
pub(crate) const MAX_TOTAL_IMAGE_MEMORY_BYTES: usize = 1024 * 1024 * 1024;
/// Limit on the cumulative decompressed bytes for the whole document. Some
/// passes read the same stream several times, so this is far above the
/// per-stream limit.
pub(crate) const MAX_TOTAL_DECOMPRESSED_BYTES: usize = 2 * 1024 * 1024 * 1024;

static TOTAL_DECOMPRESSED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub(crate) fn reset_decompressed_total() {
  TOTAL_DECOMPRESSED.store(0, std::sync::atomic::Ordering::Relaxed);
}

fn account_decompressed(n: usize) -> Result<(), String> {
  let total = TOTAL_DECOMPRESSED.fetch_add(n, std::sync::atomic::Ordering::Relaxed) + n;
  if total > MAX_TOTAL_DECOMPRESSED_BYTES {
    return Err(crate::msg!("guard.total_limit", MAX_TOTAL_DECOMPRESSED_BYTES));
  }
  Ok(())
}

fn load_limited(bytes: &[u8], password: Option<&str>) -> Result<Document, lopdf::Error> {
  let options = lopdf::LoadOptions {
    password: password.map(str::to_string),
    max_decompressed_size: Some(MAX_STREAM_DECOMPRESSED_BYTES),
    ..Default::default()
  };
  Document::load_mem_with_options(bytes, options)
}

fn is_pdf_delim_or_ws(b: u8) -> bool {
  b.is_ascii_whitespace() || b"()<>[]{}/%".contains(&b)
}

fn find_endstream(haystack: &[u8]) -> Option<usize> {
  let kw = b"endstream";
  let mut offset = 0;
  while let Some(pos) = haystack[offset..].windows(kw.len()).position(|w| w == kw) {
    let idx = offset + pos;
    if haystack
      .get(idx + kw.len())
      .copied()
      .is_none_or(is_pdf_delim_or_ws)
    {
      return Some(idx);
    }
    offset = idx + 1;
  }
  None
}

fn starts_with_obj_ref(s: &[u8]) -> bool {
  let d1 = s.iter().take_while(|b| b.is_ascii_digit()).count();
  if d1 == 0 {
    return false;
  }
  let s = &s[d1..];
  let w1 = s.iter().take_while(|b| b.is_ascii_whitespace()).count();
  if w1 == 0 {
    return false;
  }
  let s = &s[w1..];
  let d2 = s.iter().take_while(|b| b.is_ascii_digit()).count();
  if d2 == 0 {
    return false;
  }
  let s = &s[d2..];
  let w2 = s.iter().take_while(|b| b.is_ascii_whitespace()).count();
  if w2 == 0 {
    return false;
  }
  let s = &s[w2..];
  s.first() == Some(&b'R') && s.get(1).copied().is_none_or(is_pdf_delim_or_ws)
}

/// Scan for PDF keys outside stream bodies, comments, and string literals.
fn scan_outside_streams(bytes: &[u8], mut check: impl FnMut(&[u8]) -> bool) -> bool {
  let mut i = 0;
  let mut paren_depth = 0usize;
  while i < bytes.len() {
    let b = bytes[i];
    if paren_depth > 0 {
      if b == b'\\' {
        i = (i + 2).min(bytes.len());
        continue;
      }
      if b == b'(' {
        paren_depth += 1;
      } else if b == b')' {
        paren_depth -= 1;
      }
      i += 1;
      continue;
    }
    if b == b'%' {
      while i < bytes.len() && !matches!(bytes[i], b'\r' | b'\n') {
        i += 1;
      }
      continue;
    }
    if b == b'(' {
      paren_depth = 1;
      i += 1;
      continue;
    }
    if bytes[i..].starts_with(b"stream") && (i == 0 || is_pdf_delim_or_ws(bytes[i - 1])) {
      let body_start = if bytes[i + 6..].starts_with(b"\r\n") {
        Some(i + 8)
      } else if bytes[i + 6..].starts_with(b"\n") {
        Some(i + 7)
      } else {
        None
      };
      if let Some(start) = body_start
        && let Some(end_rel) = find_endstream(&bytes[start..])
      {
        i = start + end_rel + b"endstream".len();
        continue;
      }
    }
    if check(&bytes[i..]) {
      return true;
    }
    i += 1;
  }
  false
}

/// Whether the input bytes carry an /Encrypt dictionary entry.
pub(crate) fn input_is_encrypted(bytes: &[u8]) -> bool {
  scan_outside_streams(bytes, |tail| {
    if !tail.starts_with(b"/Encrypt") {
      return false;
    }
    let rest = &tail[b"/Encrypt".len()..];
    if !rest
      .first()
      .is_some_and(|c| c.is_ascii_whitespace() || *c == b'<')
    {
      return false;
    }
    let trimmed = rest
      .iter()
      .position(|c| !c.is_ascii_whitespace())
      .map_or(&[][..], |p| &rest[p..]);
    trimmed.starts_with(b"<<") || starts_with_obj_ref(trimmed)
  })
}

pub(crate) fn input_has_signature_bytes(bytes: &[u8]) -> bool {
  scan_outside_streams(bytes, |tail| {
    tail.starts_with(b"/ByteRange")
      && tail
        .get(b"/ByteRange".len())
        .copied()
        .is_some_and(is_pdf_delim_or_ws)
  })
}

/// Load a PDF. For an encrypted PDF, try the empty user password or
/// --password; on success, also return a warning that encryption and
/// permission restrictions are dropped.
pub(crate) fn load_pdf_checking_encryption(
  bytes: &[u8],
  password: Option<&str>,
) -> Result<(Document, Option<String>), String> {
  reset_decompressed_total();
  let encrypted = input_is_encrypted(bytes);
  if !encrypted {
    let doc = load_limited(bytes, None).map_err(|e| crate::msg!("guard.cannot_read_pdf", e))?;
    return Ok((doc, None));
  }
  let doc = match password {
    Some(pw) => load_limited(bytes, Some(pw))
      .map_err(|e| crate::msg!("guard.cannot_decrypt", e))?,
    None => load_limited(bytes, None).map_err(|_| {
      crate::msg!("guard.password_required")
    })?,
  };
  if doc.is_encrypted() {
    return Err(crate::msg!("guard.decrypt_incomplete"));
  }
  let warn = if password.is_some() {
    crate::msg!("guard.decrypted_with_password")
  } else {
    crate::msg!("guard.decrypted_empty_password")
  };
  Ok((doc, Some(warn)))
}

// ---------- Stream decompression size limits ----------

struct LimitedWriter {
  buf: Vec<u8>,
  limit: usize,
  exceeded: bool,
}

impl Write for LimitedWriter {
  fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
    if self.buf.len().saturating_add(data.len()) > self.limit {
      self.exceeded = true;
      return Err(std::io::Error::other(crate::msg!("guard.decompressed_limit")));
    }
    self.buf.extend_from_slice(data);
    Ok(data.len())
  }

  fn flush(&mut self) -> std::io::Result<()> {
    Ok(())
  }
}

/// Decompress a Brotli stream within a byte limit.
pub(crate) fn decompress_brotli_limited(data: &[u8], max_bytes: usize) -> Result<Vec<u8>, String> {
  let mut writer = LimitedWriter {
    buf: Vec::new(),
    limit: max_bytes,
    exceeded: false,
  };
  let mut cursor = data;
  match brotli::BrotliDecompress(&mut cursor, &mut writer) {
    Ok(()) => {
      account_decompressed(writer.buf.len())?;
      Ok(writer.buf)
    }
    Err(_) if writer.exceeded => Err(crate::msg!("guard.decompressed_limit_bytes", max_bytes)),
    Err(e) => Err(crate::msg!("guard.brotli_failed", e)),
  }
}

/// Decompress a PDF stream within a byte limit. lopdf applies the limit at
/// each filter stage and after the Predictor. The document-wide cumulative
/// decompressed total is also counted here.
pub(crate) fn decompress_stream_limited(
  stream: &Stream,
  max_bytes: usize,
) -> Result<Vec<u8>, String> {
  let plain = stream
    .decompressed_content_with_limit(max_bytes)
    .map_err(|e| crate::msg!("guard.stream_decompress_failed", e))?;
  account_decompressed(plain.len())?;
  Ok(plain)
}

// ---------- Output self-verification ----------

pub(crate) struct InputSnapshot {
  pub(crate) page_count: usize,
  pub(crate) page_texts: Vec<Option<String>>,
  pub(crate) dangling_refs: usize,
  pub(crate) has_signature: bool,
  pub(crate) annot_counts: BTreeMap<Vec<u8>, usize>,
  pub(crate) form_fields: Vec<(String, String)>,
  pub(crate) image_refs: usize,
  pub(crate) outline_dests: usize,
  pub(crate) has_parent_tree: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct VerifyOptions {
  pub(crate) flattened: bool,
  pub(crate) strip_annotations: bool,
  pub(crate) strip_structure: bool,
}

fn annot_counts(doc: &Document) -> BTreeMap<Vec<u8>, usize> {
  let mut counts = BTreeMap::new();
  for (_, page_id) in doc.get_pages() {
    let Some(page) = doc.objects.get(&page_id).and_then(dict_of) else {
      continue;
    };
    let Some(annots) = get(doc, page, b"Annots").and_then(|o| o.as_array().ok()) else {
      continue;
    };
    for item in annots {
      if let Some(d) = deref(doc, item).and_then(|(_, o)| dict_of(o)) {
        let subtype = get_name(doc, d, b"Subtype").unwrap_or(b"").to_vec();
        *counts.entry(subtype).or_insert(0) += 1;
      }
    }
  }
  counts
}

fn form_fields(doc: &Document) -> Vec<(String, String)> {
  fn walk(
    doc: &Document,
    obj: &Object,
    prefix: &str,
    out: &mut Vec<(String, String)>,
    depth: usize,
  ) {
    if depth > MAX_RECURSION_DEPTH {
      return;
    }
    let Some((_, resolved)) = deref(doc, obj) else {
      return;
    };
    let Some(d) = dict_of(resolved) else { return };
    let name = get(doc, d, b"T")
      .and_then(|o| o.as_str().ok())
      .map(|b| String::from_utf8_lossy(b).into_owned());
    let full = match (&name, prefix.is_empty()) {
      (Some(n), true) => n.clone(),
      (Some(n), false) => format!("{prefix}.{n}"),
      _ => prefix.to_string(),
    };
    if name.is_some() {
      let value = match get(doc, d, b"V") {
        Some(Object::String(b, _)) => String::from_utf8_lossy(b).into_owned(),
        Some(Object::Name(n)) => String::from_utf8_lossy(n).into_owned(),
        Some(other) => format!("{other:?}"),
        None => String::new(),
      };
      out.push((full.clone(), value));
    }
    if let Some(kids) = get(doc, d, b"Kids").and_then(|o| o.as_array().ok()) {
      for kid in kids {
        walk(doc, kid, &full, out, depth + 1);
      }
    }
  }
  let mut out = Vec::new();
  if let Ok(catalog) = doc.catalog()
    && let Some(acro) = get(doc, catalog, b"AcroForm").and_then(dict_of)
    && let Some(fields) = get(doc, acro, b"Fields").and_then(|o| o.as_array().ok())
  {
    for f in fields {
      walk(doc, f, "", &mut out, 0);
    }
  }
  out.sort();
  out
}

// Count image draw calls. Counting resource entries would drop legitimately
// when unused images are pruned, shared resources merged, or identical
// objects deduplicated, causing false alarms. Counting Do operators that
// name an image is unaffected by how resources are organized. Whether a
// name is an image is judged from the XObject entries of the whole
// document. Resources sharing a name across kinds are overcounted, but the
// same yardstick applies to input and output. Inline images also count.
fn image_refs(doc: &Document) -> usize {
  let mut image_names: HashSet<Vec<u8>> = HashSet::new();
  for obj in doc.objects.values() {
    let Some(d) = dict_of(obj) else { continue };
    let Some(res) = get(doc, d, b"Resources").and_then(dict_of) else {
      continue;
    };
    let Some(xobj) = get(doc, res, b"XObject").and_then(dict_of) else {
      continue;
    };
    for (name, v) in xobj.iter() {
      if let Some((_, resolved)) = deref(doc, v)
        && let Ok(stream) = resolved.as_stream()
        && stream.dict.get(b"Subtype").ok().and_then(|n| n.as_name().ok())
          == Some(b"Image".as_slice())
      {
        image_names.insert(name.clone());
      }
    }
  }
  // Besides page, Form, pattern, and Type3 content streams, also cover
  // annotation appearance streams, which have no Subtype.
  let mut stream_ids: Vec<ObjectId> = collect_contexts(doc)
    .iter()
    .map(|c| c.stream_id)
    .collect();
  for (_, page_id) in doc.get_pages() {
    let Some(page) = doc.objects.get(&page_id).and_then(dict_of) else {
      continue;
    };
    let Some(annots) = get(doc, page, b"Annots").and_then(|o| o.as_array().ok()) else {
      continue;
    };
    for annot in annots {
      let Some(annot_dict) = deref(doc, annot).and_then(|(_, o)| dict_of(o)) else {
        continue;
      };
      let Some(ap) = get(doc, annot_dict, b"AP").and_then(dict_of) else {
        continue;
      };
      let mut stack: Vec<&Object> = ap.iter().map(|(_, v)| v).collect();
      while let Some(obj) = stack.pop() {
        match deref(doc, obj) {
          Some((Some(id), Object::Stream(_))) => stream_ids.push(id),
          Some((_, Object::Dictionary(d))) => stack.extend(d.iter().map(|(_, v)| v)),
          _ => {}
        }
      }
    }
  }
  stream_ids.sort_unstable();
  stream_ids.dedup();
  let mut count = 0;
  for sid in stream_ids {
    let Some(ops) = parse_content(doc, sid) else {
      continue;
    };
    for op in &ops {
      match op.operator.as_str() {
        "Do" => {
          if let Some(name) = op.operands.first().and_then(|o| o.as_name().ok())
            && image_names.contains(name)
          {
            count += 1;
          }
        }
        "BI" => count += 1,
        _ => {}
      }
    }
  }
  count
}

fn outline_dests(doc: &Document) -> usize {
  doc
    .objects
    .values()
    .filter_map(dict_of)
    .filter(|d| d.has(b"Dest") || d.has(b"A"))
    .filter(|d| d.has(b"Title") && d.has(b"Parent"))
    .count()
}

fn has_parent_tree(doc: &Document) -> bool {
  doc.objects.values().filter_map(dict_of).any(|d| {
    d.get(b"Type").ok().and_then(|o| o.as_name().ok()) == Some(b"StructTreeRoot".as_slice())
      && d.has(b"ParentTree")
  })
}

fn normalize_text(s: &str) -> String {
  // Shortening drawing commands changes TJ spacing adjustments, which moves
  // where extractors insert spaces. Presence or absence of spaces is not
  // lost text, so compare with whitespace removed.
  s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn collect_dangling_in_obj(
  doc: &Document,
  obj: &Object,
  dangling: &mut HashSet<ObjectId>,
  depth: usize,
) {
  if depth > MAX_RECURSION_DEPTH {
    return;
  }
  match obj {
    Object::Reference(id) => {
      if !doc.objects.contains_key(id) {
        dangling.insert(*id);
      }
    }
    Object::Array(arr) => {
      for item in arr {
        collect_dangling_in_obj(doc, item, dangling, depth + 1);
      }
    }
    Object::Dictionary(d) => {
      for (_, v) in d.iter() {
        collect_dangling_in_obj(doc, v, dangling, depth + 1);
      }
    }
    Object::Stream(s) => {
      for (_, v) in s.dict.iter() {
        collect_dangling_in_obj(doc, v, dangling, depth + 1);
      }
    }
    _ => {}
  }
}

fn count_dangling_refs(doc: &Document) -> usize {
  let mut dangling = HashSet::new();
  for (_, v) in doc.trailer.iter() {
    collect_dangling_in_obj(doc, v, &mut dangling, 0);
  }
  for obj in doc.objects.values() {
    collect_dangling_in_obj(doc, obj, &mut dangling, 0);
  }
  dangling.len()
}

/// Take the snapshot of the pre-conversion document used as the verification baseline.
pub(crate) fn capture_snapshot(doc: &Document) -> InputSnapshot {
  let pages = doc.get_pages();
  let page_texts = pages
    .keys()
    .map(|&p| doc.extract_text(&[p]).ok().map(|t| normalize_text(&t)))
    .collect();
  InputSnapshot {
    page_count: pages.len(),
    page_texts,
    dangling_refs: count_dangling_refs(doc),
    has_signature: has_signature(doc),
    annot_counts: annot_counts(doc),
    form_fields: form_fields(doc),
    image_refs: image_refs(doc),
    outline_dests: outline_dests(doc),
    has_parent_tree: has_parent_tree(doc),
  }
}

fn verify_core_structure(doc: &Document, expected_pages: usize) -> Result<(), String> {
  let catalog = doc
    .catalog()
    .map_err(|_| crate::msg!("guard.output_catalog_unreadable"))?;
  let pages_id = catalog
    .get(b"Pages")
    .and_then(|o| o.as_reference())
    .map_err(|_| crate::msg!("guard.output_pages_ref_broken"))?;
  if !doc.objects.contains_key(&pages_id) {
    return Err(crate::msg!("guard.output_pages_missing"));
  }
  let pages = doc.get_pages();
  if pages.len() != expected_pages {
    return Err(crate::msg!(
      "guard.page_count_mismatch",
      expected_pages,
      pages.len()
    ));
  }
  for (&page_num, &page_id) in &pages {
    let Some(page_dict) = doc.objects.get(&page_id).and_then(dict_of) else {
      return Err(crate::msg!("guard.page_dict_missing", page_num));
    };
    if let Ok(contents) = page_dict.get(b"Contents") {
      match contents {
        Object::Reference(id) => {
          let Some(obj) = doc.objects.get(id) else {
            return Err(crate::msg!("guard.page_contents_ref_broken", page_num));
          };
          match obj {
            Object::Stream(_) => {}
            Object::Array(arr) => {
              for item in arr {
                if let Ok(cid) = item.as_reference()
                  && !doc.objects.get(&cid).is_some_and(|o| o.as_stream().is_ok())
                {
                  return Err(crate::msg!("guard.page_contents_array_ref_broken", page_num));
                }
              }
            }
            _ => return Err(crate::msg!("guard.page_contents_bad_type", page_num)),
          }
        }
        Object::Array(arr) => {
          for item in arr {
            if let Ok(cid) = item.as_reference()
              && !doc.objects.get(&cid).is_some_and(|o| o.as_stream().is_ok())
            {
              return Err(crate::msg!("guard.page_contents_array_ref_broken", page_num));
            }
          }
        }
        _ => {}
      }
    }
  }
  Ok(())
}

/// Reload the saved bytes and check page count, reference integrity, and text extraction.
pub(crate) fn verify_output(
  before: &InputSnapshot,
  out_bytes: &[u8],
  vopts: VerifyOptions,
) -> Result<(), String> {
  let flattened = vopts.flattened;
  let out_doc =
    load_limited(out_bytes, None).map_err(|e| crate::msg!("guard.output_reload_failed", e))?;
  verify_core_structure(&out_doc, before.page_count)?;
  let out_dangling = count_dangling_refs(&out_doc);
  if out_dangling > before.dangling_refs {
    return Err(crate::msg!(
      "guard.dangling_refs_increased",
      before.dangling_refs,
      out_dangling
    ));
  }
  // Structural invariants. Things an option legitimately reduces are excluded.
  if !flattened && !vopts.strip_annotations {
    let out_annots = annot_counts(&out_doc);
    if out_annots != before.annot_counts {
      return Err(crate::msg!("guard.annot_counts_mismatch"));
    }
    if form_fields(&out_doc) != before.form_fields {
      return Err(crate::msg!("guard.form_fields_mismatch"));
    }
  }
  // Stripping annotations legitimately reduces appearance image draws.
  if !vopts.strip_annotations && image_refs(&out_doc) < before.image_refs {
    return Err(crate::msg!("guard.image_draws_decreased"));
  }
  if outline_dests(&out_doc) < before.outline_dests {
    return Err(crate::msg!("guard.outline_dests_decreased"));
  }
  if before.has_parent_tree && !vopts.strip_structure && !has_parent_tree(&out_doc) {
    return Err(crate::msg!("guard.parent_tree_lost"));
  }
  let out_pages: Vec<u32> = out_doc.get_pages().keys().copied().collect();
  for (idx, (&page_num, expected)) in out_pages.iter().zip(before.page_texts.iter()).enumerate() {
    let Some(in_text) = expected else { continue };
    if in_text.is_empty() {
      continue;
    }
    let out_text = out_doc
      .extract_text(&[page_num])
      .map(|t| normalize_text(&t))
      .map_err(|e| crate::msg!("guard.page_text_extract_failed", idx + 1, e))?;
    if flattened {
      if out_text.len() < in_text.len() {
        return Err(crate::msg!(
          "guard.page_text_shrunk",
          idx + 1,
          in_text.len(),
          out_text.len()
        ));
      }
    } else if out_text != *in_text {
      return Err(crate::msg!("guard.page_text_mismatch", idx + 1));
    }
  }
  Ok(())
}

/// Minimal self-verification of Ghostscript redistillation output (reload, page count, structure).
pub(crate) fn verify_gs_output(before: &InputSnapshot, out_bytes: &[u8]) -> Result<(), String> {
  let out_doc =
    load_limited(out_bytes, None).map_err(|e| crate::msg!("guard.gs_output_reload_failed", e))?;
  verify_core_structure(&out_doc, before.page_count)
}

#[cfg(test)]
mod tests {
  use super::*;
  use lopdf::dictionary;

  fn text_pdf(text: &str) -> (Document, Vec<u8>) {
    let mut doc = Document::with_version("1.7");
    let font_id = doc.add_object(dictionary! {
      "Type" => "Font",
      "Subtype" => "Type1",
      "BaseFont" => "Helvetica",
    });
    let content = format!("BT /F1 12 Tf ({text}) Tj ET");
    let content_id = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
    let page_id = doc.add_object(dictionary! {
      "Type" => "Page",
      "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
      "Contents" => content_id,
      "Resources" => dictionary! { "Font" => dictionary! { "F1" => font_id } },
    });
    let pages_id = doc.add_object(dictionary! {
      "Type" => "Pages",
      "Kids" => vec![Object::Reference(page_id)],
      "Count" => 1,
    });
    let catalog_id = doc.add_object(dictionary! {
      "Type" => "Catalog",
      "Pages" => pages_id,
    });
    doc.trailer.set("Root", Object::Reference(catalog_id));
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    (doc, bytes)
  }

  #[test]
  fn image_refs_counts_draw_calls_not_resource_entries() {
    // One resource entry drawn by two Do operators counts as two draws; unused entries do not count.
    let mut doc = Document::with_version("1.7");
    let img = |doc: &mut Document| doc.add_object(Stream::new(
      dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1,
        "BitsPerComponent" => 8, "ColorSpace" => "DeviceGray" }, vec![0]));
    let im1 = img(&mut doc); let im2 = img(&mut doc);
    let content = doc.add_object(Stream::new(Dictionary::new(),
      b"q /Im1 Do Q q /Im1 Do Q".to_vec()));
    let page = doc.add_object(dictionary! { "Type" => "Page",
      "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
      "Contents" => content,
      "Resources" => dictionary! { "XObject" => dictionary! { "Im1" => im1, "Im2" => im2 } } });
    let pages = doc.add_object(dictionary! { "Type" => "Pages",
      "Kids" => vec![Object::Reference(page)], "Count" => 1 });
    let cat = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", Object::Reference(cat));
    assert_eq!(image_refs(&doc), 2);
  }

  #[test]
  fn detects_encrypt_outside_crlf_and_lf_streams_only() {
    let crlf_stream = b"%PDF-1.7\r\n1 0 obj\r\n<< /Length 22 >>\r\nstream\r\n/Encrypt 9 0 R\r\nendstream\r\nendobj\r\ntrailer\r\n<< /Root 1 0 R /Encrypted 2 0 R >>\r\n%%EOF";
    assert!(!input_is_encrypted(crlf_stream));
    let after_endstream = b"%PDF-1.7\n1 0 obj\n<< /Length 4 >>\nstream\ntest\nendstream\nendobj\ntrailer\n<< /Root 1 0 R /Encrypt 9 0 R >>\n%%EOF";
    assert!(input_is_encrypted(after_endstream));
    let inline_encrypt = b"%PDF-1.7\ntrailer\n<</Root 1 0 R/Encrypt<</Filter/Standard>>>>\n%%EOF";
    assert!(input_is_encrypted(inline_encrypt));
    let in_comment_or_str =
      b"%PDF-1.7\n%/Encrypt 9 0 R\n1 0 obj << /Title (/Encrypt 9 0 R) /Encrypt null >> endobj";
    assert!(!input_is_encrypted(in_comment_or_str));
  }

  #[test]
  fn stream_and_brotli_limits_reject_oversized_payload() {
    let payload = vec![b'A'; 4096];
    let flated = flate(&payload);
    let mut s = Stream::new(dictionary! { "Filter" => "FlateDecode" }, flated);
    assert!(decompress_stream_limited(&s, 1024).is_err());
    assert_eq!(decompress_stream_limited(&s, 8192).unwrap().len(), 4096);
    s.set_plain_content(payload.clone());
    assert!(decompress_stream_limited(&s, 1024).is_err());

    // The limit applies at each stage of a multi-filter chain.
    let double = flate(&flate(&payload));
    let multi = Stream::new(
      dictionary! { "Filter" => vec![Object::Name(b"FlateDecode".to_vec()), Object::Name(b"FlateDecode".to_vec())] },
      double,
    );
    assert!(decompress_stream_limited(&multi, 1024).is_err());
    assert_eq!(decompress_stream_limited(&multi, 8192).unwrap().len(), 4096);
    // The limit also applies with a DecodeParms Predictor.
    let mut rows = Vec::new();
    for _ in 0..64 {
      rows.push(0u8);
      rows.extend_from_slice(&[b'B'; 64]);
    }
    let pred = Stream::new(
      dictionary! {
        "Filter" => "FlateDecode",
        "DecodeParms" => dictionary! { "Predictor" => 12, "Columns" => 64 },
      },
      flate(&rows),
    );
    assert!(decompress_stream_limited(&pred, 1024).is_err());
    assert_eq!(decompress_stream_limited(&pred, 8192).unwrap().len(), 4096);

    let br = brotli_compress(&payload);
    assert!(decompress_brotli_limited(&br, 1024).is_err());
    assert_eq!(decompress_brotli_limited(&br, 8192).unwrap().len(), 4096);
  }

  #[test]
  fn verify_output_accepts_identical_and_rejects_mismatch() {
    let (doc_a, bytes_a) = text_pdf("Hello World");
    let snap = capture_snapshot(&doc_a);
    assert!(verify_output(&snap, &bytes_a, VerifyOptions::default()).is_ok());

    let (_, bytes_b) = text_pdf("Changed Text");
    assert!(verify_output(&snap, &bytes_b, VerifyOptions::default()).is_err());

    let (mut doc_broken, _) = text_pdf("Hello World");
    doc_broken
      .catalog_mut()
      .unwrap()
      .set("BrokenRef", Object::Reference((9999, 0)));
    let mut broken_bytes = Vec::new();
    doc_broken.save_to(&mut broken_bytes).unwrap();
    assert!(verify_output(&snap, &broken_bytes, VerifyOptions::default()).is_err());
  }
}
