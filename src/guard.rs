use crate::*;
use std::io::Read;

// 入力PDFの安全検査・巨大/破損PDF向け上限・出力の自己検証。
// lopdf は空ユーザーパスワードで自動復号して trailer から /Encrypt を消すため、
// 暗号化判定は読み込み前の生バイト列で行う。

pub(crate) const MAX_STREAM_DECOMPRESSED_BYTES: usize = 64 * 1024 * 1024;
pub(crate) const MAX_RECURSION_DEPTH: usize = 64;
pub(crate) const MAX_IMAGE_DIM: u32 = 32_768;
pub(crate) const MAX_IMAGE_PIXELS: u64 = 64_000_000;
pub(crate) const MAX_IMAGE_MEMORY_BYTES: usize = 256 * 1024 * 1024;
pub(crate) const MAX_TOTAL_IMAGE_MEMORY_BYTES: usize = 1024 * 1024 * 1024;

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

/// ストリーム本体・コメント・文字列リテラルを除いた領域で PDF キーを走査する。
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

/// 入力バイト列に /Encrypt 辞書指定があるか。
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

/// PDF を読み込む。暗号化PDFの場合は空ユーザーパスワードまたは --password で復号を試み、
/// 成功時は「暗号化と権限制限が外れる」旨の警告文字列を添えて返す。
pub(crate) fn load_pdf_checking_encryption(
  bytes: &[u8],
  password: Option<&str>,
) -> Result<(Document, Option<String>), String> {
  let encrypted = input_is_encrypted(bytes);
  if !encrypted {
    let doc = Document::load_mem(bytes).map_err(|e| format!("PDFを読めない: {e}"))?;
    return Ok((doc, None));
  }
  let doc = match password {
    #[allow(deprecated)]
    Some(pw) => Document::load_mem_with_password(bytes, pw)
      .map_err(|e| format!("暗号化PDFを復号できない (パスワード誤りまたは未対応方式): {e}"))?,
    None => Document::load_mem(bytes).map_err(|_| {
      "暗号化PDFはパスワードが必要 (--password で指定するか復号してから渡す)".to_string()
    })?,
  };
  if doc.is_encrypted() {
    return Err("暗号化PDFの復号が完了しなかった (--password を確認するか復号してから渡す)".into());
  }
  let warn = if password.is_some() {
    "暗号化PDFを指定パスワードで復号して処理した (出力では暗号化と権限制限が外れる)".to_string()
  } else {
    "空ユーザーパスワードの暗号化PDFを復号して処理した (出力では暗号化と権限制限が外れる)"
      .to_string()
  };
  Ok((doc, Some(warn)))
}

// ---------- ストリーム展開サイズ上限 ----------

struct LimitedWriter {
  buf: Vec<u8>,
  limit: usize,
  exceeded: bool,
}

impl Write for LimitedWriter {
  fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
    if self.buf.len().saturating_add(data.len()) > self.limit {
      self.exceeded = true;
      return Err(std::io::Error::other("展開サイズ上限を超過"));
    }
    self.buf.extend_from_slice(data);
    Ok(data.len())
  }

  fn flush(&mut self) -> std::io::Result<()> {
    Ok(())
  }
}

/// Brotli ストリームを上限バイト数以内で展開する。
pub(crate) fn decompress_brotli_limited(data: &[u8], max_bytes: usize) -> Result<Vec<u8>, String> {
  let mut writer = LimitedWriter {
    buf: Vec::new(),
    limit: max_bytes,
    exceeded: false,
  };
  let mut cursor = data;
  match brotli::BrotliDecompress(&mut cursor, &mut writer) {
    Ok(()) => Ok(writer.buf),
    Err(_) if writer.exceeded => Err(format!("展開サイズ上限 ({max_bytes} bytes) を超過")),
    Err(e) => Err(format!("Brotli展開に失敗: {e}")),
  }
}

/// PDF ストリームを上限バイト数以内で展開する。
/// 単段 FlateDecode (DecodeParms なし) は展開途中で打ち切って OOM を防ぐ。
pub(crate) fn decompress_stream_limited(
  stream: &Stream,
  max_bytes: usize,
) -> Result<Vec<u8>, String> {
  let filters = filter_names(stream);
  if filters.is_empty() {
    if stream.content.len() > max_bytes {
      return Err(format!("展開サイズ上限 ({max_bytes} bytes) を超過"));
    }
    return Ok(stream.content.clone());
  }
  if filters.len() == 1 && filters[0] == b"FlateDecode" && !stream.dict.has(b"DecodeParms") {
    let dec = flate2::read::ZlibDecoder::new(&stream.content[..]);
    let mut out = Vec::new();
    let mut limited = dec.take(max_bytes as u64 + 1);
    limited
      .read_to_end(&mut out)
      .map_err(|e| format!("Flate展開に失敗: {e}"))?;
    if out.len() > max_bytes {
      return Err(format!("展開サイズ上限 ({max_bytes} bytes) を超過"));
    }
    return Ok(out);
  }
  if stream.content.len() > max_bytes {
    return Err(format!("展開サイズ上限 ({max_bytes} bytes) を超過"));
  }
  let plain = stream
    .decompressed_content()
    .map_err(|e| format!("ストリーム展開に失敗: {e}"))?;
  if plain.len() > max_bytes {
    return Err(format!("展開サイズ上限 ({max_bytes} bytes) を超過"));
  }
  Ok(plain)
}

// ---------- 出力の自己検証 ----------

pub(crate) struct InputSnapshot {
  pub(crate) page_count: usize,
  pub(crate) page_texts: Vec<Option<String>>,
  pub(crate) dangling_refs: usize,
  pub(crate) has_signature: bool,
}

fn normalize_text(s: &str) -> String {
  // 描画コマンド短縮で TJ の間隔調整が変わると、抽出器が空白を入れる位置も変わる。
  // 空白の有無はテキストの欠落ではないため、空白を除いて比べる。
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

/// 変換前の文書から検証基準となるスナップショットを採取する。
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
  }
}

fn verify_core_structure(doc: &Document, expected_pages: usize) -> Result<(), String> {
  let catalog = doc
    .catalog()
    .map_err(|_| "出力PDFのCatalogが読めない".to_string())?;
  let pages_id = catalog
    .get(b"Pages")
    .and_then(|o| o.as_reference())
    .map_err(|_| "出力PDFのPages参照が壊れている".to_string())?;
  if !doc.objects.contains_key(&pages_id) {
    return Err("出力PDFのPagesオブジェクトが存在しない".into());
  }
  let pages = doc.get_pages();
  if pages.len() != expected_pages {
    return Err(format!(
      "ページ数が一致しない (入力 {} -> 出力 {})",
      expected_pages,
      pages.len()
    ));
  }
  for (&page_num, &page_id) in &pages {
    let Some(page_dict) = doc.objects.get(&page_id).and_then(dict_of) else {
      return Err(format!("ページ{page_num}の辞書が存在しない"));
    };
    if let Ok(contents) = page_dict.get(b"Contents") {
      match contents {
        Object::Reference(id) => {
          let Some(obj) = doc.objects.get(id) else {
            return Err(format!("ページ{page_num}のContents参照が切れている"));
          };
          match obj {
            Object::Stream(_) => {}
            Object::Array(arr) => {
              for item in arr {
                if let Ok(cid) = item.as_reference()
                  && !doc.objects.get(&cid).is_some_and(|o| o.as_stream().is_ok())
                {
                  return Err(format!("ページ{page_num}のContents配列参照が切れている"));
                }
              }
            }
            _ => return Err(format!("ページ{page_num}のContents型が不正")),
          }
        }
        Object::Array(arr) => {
          for item in arr {
            if let Ok(cid) = item.as_reference()
              && !doc.objects.get(&cid).is_some_and(|o| o.as_stream().is_ok())
            {
              return Err(format!("ページ{page_num}のContents配列参照が切れている"));
            }
          }
        }
        _ => {}
      }
    }
  }
  Ok(())
}

/// 保存後のバイト列を再読込し、ページ数・参照整合・テキスト抽出を照合する。
pub(crate) fn verify_output(
  before: &InputSnapshot,
  out_bytes: &[u8],
  flattened: bool,
  uses_brotli: bool,
) -> Result<(), String> {
  let out_doc =
    Document::load_mem(out_bytes).map_err(|e| format!("出力PDFを再読込できない: {e}"))?;
  verify_core_structure(&out_doc, before.page_count)?;
  let out_dangling = count_dangling_refs(&out_doc);
  if out_dangling > before.dangling_refs {
    return Err(format!(
      "切れたオブジェクト参照が増えた (入力 {} -> 出力 {})",
      before.dangling_refs, out_dangling
    ));
  }
  if uses_brotli {
    return Ok(());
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
      .map_err(|e| format!("ページ{}のテキスト抽出に失敗: {e}", idx + 1))?;
    if flattened {
      if out_text.len() < in_text.len() {
        return Err(format!(
          "ページ{}の抽出テキストが減った ({} -> {} bytes)",
          idx + 1,
          in_text.len(),
          out_text.len()
        ));
      }
    } else if out_text != *in_text {
      return Err(format!("ページ{}の抽出テキストが一致しない", idx + 1));
    }
  }
  Ok(())
}

/// Ghostscript 再蒸留結果の最小自己検証 (再読込・ページ数・構造整合)。
pub(crate) fn verify_gs_output(before: &InputSnapshot, out_bytes: &[u8]) -> Result<(), String> {
  let out_doc =
    Document::load_mem(out_bytes).map_err(|e| format!("gs出力PDFを再読込できない: {e}"))?;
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

    let br = brotli_compress(&payload);
    assert!(decompress_brotli_limited(&br, 1024).is_err());
    assert_eq!(decompress_brotli_limited(&br, 8192).unwrap().len(), 4096);
  }

  #[test]
  fn verify_output_accepts_identical_and_rejects_mismatch() {
    let (doc_a, bytes_a) = text_pdf("Hello World");
    let snap = capture_snapshot(&doc_a);
    assert!(verify_output(&snap, &bytes_a, false, false).is_ok());

    let (_, bytes_b) = text_pdf("Changed Text");
    assert!(verify_output(&snap, &bytes_b, false, false).is_err());

    let (mut doc_broken, _) = text_pdf("Hello World");
    doc_broken
      .catalog_mut()
      .unwrap()
      .set("BrokenRef", Object::Reference((9999, 0)));
    let mut broken_bytes = Vec::new();
    doc_broken.save_to(&mut broken_bytes).unwrap();
    assert!(verify_output(&snap, &broken_bytes, false, false).is_err());
  }
}
