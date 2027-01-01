use crate::*;

// Shaping toward PDF/A-2b. Full conformance cannot be guaranteed.
// Attach an output intent and XMP identifier, drop JavaScript/actions, and
// leave unfixable points such as unembedded fonts in the notes.

/// Shape the document toward PDF/A-2b.
pub(crate) fn make_pdfa(doc: &mut Document, stats: &mut Stats) {
  let removed = strip_actions(doc);
  if removed > 0 {
    stats
      .notes
      .push(crate::msg!("pdfa.actions_removed", removed));
  }
  add_output_intent(doc);
  ensure_metadata(doc, stats);
  report_unembedded_fonts(doc, stats);
  if doc.trailer.get(b"Encrypt").is_ok() {
    stats
      .notes
      .push(crate::msg!("pdfa.encrypted"));
  }
  // PDF/A-2 is based on PDF 1.7. Only raise an older version label.
  if doc.version.as_str() < "1.7" {
    doc.version = "1.7".into();
  }
  stats
    .notes
    .push(crate::msg!("pdfa.shaped_not_guaranteed"));
}

/// Drop JavaScript and action entry points from all dictionaries.
/// Action dictionaries that become unreachable are left to the later unused-object removal.
fn strip_actions(doc: &mut Document) -> usize {
  let mut removed = 0;
  for obj in doc.objects.values_mut() {
    if let Some(d) = dict_of_mut(obj) {
      for key in [
        b"OpenAction".as_slice(),
        b"AA",
        b"JavaScript",
        b"JS",
        b"EmbeddedFiles",
      ] {
        if d.remove(key).is_some() {
          removed += 1;
        }
      }
    }
  }
  removed
}

/// Attach an sRGB output intent to the catalog, replacing any existing one.
fn add_output_intent(doc: &mut Document) {
  let mut profile_dict = Dictionary::new();
  profile_dict.set("N", 3i64);
  profile_dict.set("Alternate", Object::Name(b"DeviceRGB".to_vec()));
  let profile_id = doc.add_object(Object::Stream(Stream::new(
    profile_dict,
    srgb_icc_profile(),
  )));
  let mut intent = Dictionary::new();
  intent.set("Type", Object::Name(b"OutputIntent".to_vec()));
  intent.set("S", Object::Name(b"GTS_PDFA1".to_vec()));
  intent.set(
    "OutputConditionIdentifier",
    Object::string_literal("sRGB IEC61966-2.1"),
  );
  intent.set(
    "OutputCondition",
    Object::string_literal("sRGB IEC61966-2.1"),
  );
  intent.set(
    "RegistryName",
    Object::string_literal("http://www.color.org"),
  );
  intent.set("Info", Object::string_literal("sRGB IEC61966-2.1"));
  intent.set("DestOutputProfile", Object::Reference(profile_id));
  let intent_id = doc.add_object(Object::Dictionary(intent));
  if let Ok(catalog) = doc.catalog_mut() {
    catalog.set(
      "OutputIntents",
      Object::Array(vec![Object::Reference(intent_id)]),
    );
  }
}

const PDFAID_DESCRIPTION: &str = concat!(
  "<rdf:Description rdf:about=\"\" ",
  "xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">",
  "<pdfaid:part>2</pdfaid:part>",
  "<pdfaid:conformance>B</pdfaid:conformance>",
  "</rdf:Description>"
);

fn fresh_xmp() -> String {
  format!(
    concat!(
      "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n",
      "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n",
      "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n",
      "<rdf:Description rdf:about=\"\" ",
      "xmlns:dc=\"http://purl.org/dc/elements/1.1/\">",
      "<dc:format>application/pdf</dc:format></rdf:Description>\n",
      "{}\n</rdf:RDF>\n</x:xmpmeta>\n",
      "<?xpacket end=\"w\"?>"
    ),
    PDFAID_DESCRIPTION
  )
}

/// Move existing XMP pdfaid values to 2 / B. Return Some if inserted.
fn patch_xmp(xmp: &str) -> Option<String> {
  if xmp.contains("pdfaid:part") {
    let mut out = xmp.to_string();
    for (tag, value) in [("part", "2"), ("conformance", "B")] {
      // Both the element form <pdfaid:part>1</pdfaid:part> and the attribute form pdfaid:part="1"
      let open = format!("<pdfaid:{tag}>");
      if let Some(start) = out.find(&open) {
        let value_start = start + open.len();
        if let Some(end) = out[value_start..].find('<') {
          out.replace_range(value_start..value_start + end, value);
          continue;
        }
      }
      let attr = format!("pdfaid:{tag}=\"");
      if let Some(start) = out.find(&attr) {
        let value_start = start + attr.len();
        if let Some(end) = out[value_start..].find('"') {
          out.replace_range(value_start..value_start + end, value);
        }
      }
    }
    return Some(out);
  }
  let close = xmp.rfind("</rdf:RDF>")?;
  let mut out = String::with_capacity(xmp.len() + PDFAID_DESCRIPTION.len());
  out.push_str(&xmp[..close]);
  out.push_str(PDFAID_DESCRIPTION);
  out.push_str(&xmp[close..]);
  Some(out)
}

/// Prepare the catalog /Metadata and put the pdfaid identifier in it.
fn ensure_metadata(doc: &mut Document, stats: &mut Stats) {
  let existing_id = doc
    .catalog()
    .ok()
    .and_then(|c| c.get(b"Metadata").ok())
    .and_then(|o| o.as_reference().ok());
  let existing_xmp = existing_id
    .and_then(|id| doc.objects.get(&id))
    .and_then(|o| o.as_stream().ok())
    .and_then(|s| s.decompressed_content_with_limit(MAX_STREAM_DECOMPRESSED_BYTES).ok())
    .and_then(|bytes| String::from_utf8(bytes).ok());
  let xmp = match existing_xmp.as_deref().map(patch_xmp) {
    Some(Some(patched)) => patched,
    Some(None) => {
      stats
        .notes
        .push(crate::msg!("pdfa.xmp_rebuilt"));
      fresh_xmp()
    }
    None => fresh_xmp(),
  };
  let mut dict = Dictionary::new();
  dict.set("Type", Object::Name(b"Metadata".to_vec()));
  dict.set("Subtype", Object::Name(b"XML".to_vec()));
  // Under PDF/A, do not compress the metadata stream. Add no Filter.
  let metadata_id = doc.add_object(Object::Stream(Stream::new(dict, xmp.into_bytes())));
  if let Ok(catalog) = doc.catalog_mut() {
    catalog.set("Metadata", Object::Reference(metadata_id));
  }
}

/// List unembedded fonts in a note. Do not embed them.
fn report_unembedded_fonts(doc: &Document, stats: &mut Stats) {
  let mut missing: BTreeSet<String> = BTreeSet::new();
  for obj in doc.objects.values() {
    let Some(d) = dict_of(obj) else { continue };
    let Some(subtype) = get_name(doc, d, b"Subtype") else {
      continue;
    };
    // Type3 glyphs are in the document itself. CIDFonts are judged on the Type0 side.
    if matches!(subtype, b"Type3" | b"CIDFontType0" | b"CIDFontType2") {
      continue;
    }
    if !matches!(subtype, b"Type0" | b"Type1" | b"MMType1" | b"TrueType") {
      continue;
    }
    if font_is_embedded(doc, d, subtype) {
      continue;
    }
    let name = get_name(doc, d, b"BaseFont")
      .map(|n| String::from_utf8_lossy(n).into_owned())
      .unwrap_or_else(|| crate::msg!("pdfa.unnamed_font"));
    missing.insert(name);
  }
  if !missing.is_empty() {
    let list: Vec<&str> = missing.iter().map(|s| s.as_str()).collect();
    stats
      .notes
      .push(crate::msg!("pdfa.unembedded_fonts", list.join(", ")));
  }
}

fn descriptor_is_embedded(doc: &Document, dict: &Dictionary) -> bool {
  let Some(descriptor) = get(doc, dict, b"FontDescriptor").and_then(dict_of) else {
    return false;
  };
  [b"FontFile".as_slice(), b"FontFile2", b"FontFile3"]
    .iter()
    .any(|key| descriptor.get(key).is_ok())
}

fn font_is_embedded(doc: &Document, dict: &Dictionary, subtype: &[u8]) -> bool {
  if subtype != b"Type0" {
    return descriptor_is_embedded(doc, dict);
  }
  // For Type0, look at the descendant CIDFont's FontDescriptor
  let Some(descendants) = get(doc, dict, b"DescendantFonts").and_then(|o| o.as_array().ok()) else {
    return false;
  };
  !descendants.is_empty()
    && descendants.iter().all(|child| {
      deref(doc, child)
        .and_then(|(_, o)| dict_of(o))
        .is_some_and(|d| descriptor_is_embedded(doc, d))
    })
}

// ---------- sRGB ICC profile generation ----------
// Do not copy an existing binary; build it from the sRGB primaries, white point,
// and transfer characteristics.
// The XYZ values are the sRGB primaries chromatically adapted to the PCS D50 white point.

fn s15_fixed16(value: f64) -> [u8; 4] {
  ((value * 65536.0).round() as i32).to_be_bytes()
}

fn xyz_tag(x: f64, y: f64, z: f64) -> Vec<u8> {
  let mut out = b"XYZ ".to_vec();
  out.extend_from_slice(&[0; 4]);
  for v in [x, y, z] {
    out.extend_from_slice(&s15_fixed16(v));
  }
  out
}

fn mluc_tag(text: &str) -> Vec<u8> {
  let utf16: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
  let mut out = b"mluc".to_vec();
  out.extend_from_slice(&[0; 4]);
  out.extend_from_slice(&1u32.to_be_bytes()); // record count
  out.extend_from_slice(&12u32.to_be_bytes()); // record length
  out.extend_from_slice(b"enUS");
  out.extend_from_slice(&(utf16.len() as u32).to_be_bytes());
  out.extend_from_slice(&28u32.to_be_bytes()); // offset to the string
  out.extend_from_slice(&utf16);
  out
}

/// Express the sRGB transfer characteristics as parametricCurveType (function type 3).
fn srgb_trc_tag() -> Vec<u8> {
  let mut out = b"para".to_vec();
  out.extend_from_slice(&[0; 4]);
  out.extend_from_slice(&3u16.to_be_bytes()); // function type 3
  out.extend_from_slice(&[0; 2]);
  // Y = (aX + b)^g (X >= d), Y = cX (X < d)
  for v in [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045] {
    out.extend_from_slice(&s15_fixed16(v));
  }
  out
}

/// Generate a minimal sRGB ICC v4 profile.
fn srgb_icc_profile() -> Vec<u8> {
  let desc = mluc_tag("sRGB IEC61966-2.1");
  let cprt = mluc_tag("Public domain sRGB profile generated by gyuttopdf");
  let wtpt = xyz_tag(0.96422, 1.0, 0.82491);
  let r_xyz = xyz_tag(0.43607, 0.22249, 0.01392);
  let g_xyz = xyz_tag(0.38515, 0.71687, 0.09708);
  let b_xyz = xyz_tag(0.14307, 0.06061, 0.71410);
  let trc = srgb_trc_tag();
  // Share the same TRC across three tags, pointing at the same offset in the tag table
  let tags: [(&[u8; 4], &Vec<u8>); 9] = [
    (b"desc", &desc),
    (b"cprt", &cprt),
    (b"wtpt", &wtpt),
    (b"rXYZ", &r_xyz),
    (b"gXYZ", &g_xyz),
    (b"bXYZ", &b_xyz),
    (b"rTRC", &trc),
    (b"gTRC", &trc),
    (b"bTRC", &trc),
  ];
  let header_len = 128;
  let table_len = 4 + tags.len() * 12;
  let mut data: Vec<u8> = Vec::new();
  let mut entries: Vec<(&[u8; 4], u32, u32)> = Vec::new();
  let mut seen: Vec<(*const Vec<u8>, u32)> = Vec::new();
  for (sig, payload) in tags {
    let offset = match seen.iter().find(|(p, _)| std::ptr::eq(*p, payload)) {
      Some((_, offset)) => *offset,
      None => {
        while !(header_len + table_len + data.len()).is_multiple_of(4) {
          data.push(0);
        }
        let offset = (header_len + table_len + data.len()) as u32;
        data.extend_from_slice(payload);
        seen.push((payload as *const _, offset));
        offset
      }
    };
    entries.push((sig, offset, payload.len() as u32));
  }
  let total = header_len + table_len + data.len();
  let mut out = vec![0u8; header_len];
  out[0..4].copy_from_slice(&(total as u32).to_be_bytes());
  out[8..12].copy_from_slice(&0x0430_0000u32.to_be_bytes()); // ICC v4.3
  out[12..16].copy_from_slice(b"mntr");
  out[16..20].copy_from_slice(b"RGB ");
  out[20..24].copy_from_slice(b"XYZ ");
  // Creation date/time (2026-01-01 00:00:00 UTC), fixed for reproducibility.
  for (i, v) in [2026u16, 1, 1, 0, 0, 0].iter().enumerate() {
    out[24 + i * 2..26 + i * 2].copy_from_slice(&v.to_be_bytes());
  }
  out[36..40].copy_from_slice(b"acsp");
  out[64..68].copy_from_slice(&0u32.to_be_bytes()); // perceptual rendering intent
  out[68..80].copy_from_slice(&xyz_tag(0.96422, 1.0, 0.82491)[8..20]); // D50 illuminant
  out[80..84].copy_from_slice(b"gyut");
  out.extend_from_slice(&(entries.len() as u32).to_be_bytes());
  for (sig, offset, size) in entries {
    out.extend_from_slice(sig);
    out.extend_from_slice(&offset.to_be_bytes());
    out.extend_from_slice(&size.to_be_bytes());
  }
  out.extend_from_slice(&data);
  debug_assert_eq!(out.len(), total);
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn icc_profile_header_and_tags() {
    let profile = srgb_icc_profile();
    let size = u32::from_be_bytes(profile[0..4].try_into().unwrap()) as usize;
    assert_eq!(size, profile.len());
    assert_eq!(&profile[12..16], b"mntr");
    assert_eq!(&profile[16..20], b"RGB ");
    assert_eq!(&profile[20..24], b"XYZ ");
    assert_eq!(&profile[36..40], b"acsp");
    let count = u32::from_be_bytes(profile[128..132].try_into().unwrap()) as usize;
    assert_eq!(count, 9);
    let mut sigs = Vec::new();
    for i in 0..count {
      let base = 132 + i * 12;
      sigs.push(String::from_utf8_lossy(&profile[base..base + 4]).into_owned());
      let offset = u32::from_be_bytes(profile[base + 4..base + 8].try_into().unwrap()) as usize;
      let len = u32::from_be_bytes(profile[base + 8..base + 12].try_into().unwrap()) as usize;
      assert!(offset + len <= profile.len(), "tag out of range");
      assert_eq!(offset % 4, 0, "tag is 4-byte aligned");
    }
    for expected in [
      "desc", "wtpt", "rXYZ", "gXYZ", "bXYZ", "rTRC", "gTRC", "bTRC",
    ] {
      assert!(sigs.iter().any(|s| s == expected), "{expected} missing");
    }
  }

  #[test]
  fn xmp_patch_inserts_pdfaid() {
    let xmp = "<x:xmpmeta><rdf:RDF></rdf:RDF></x:xmpmeta>";
    let patched = patch_xmp(xmp).unwrap();
    assert!(patched.contains("<pdfaid:part>2</pdfaid:part>"));
    assert!(patched.contains("<pdfaid:conformance>B</pdfaid:conformance>"));
    let other = "<rdf:RDF><pdfaid:part>1</pdfaid:part>\
                     <pdfaid:conformance>A</pdfaid:conformance></rdf:RDF>";
    let patched = patch_xmp(other).unwrap();
    assert!(patched.contains("<pdfaid:part>2</pdfaid:part>"));
    assert!(patched.contains("<pdfaid:conformance>B</pdfaid:conformance>"));
  }
}
