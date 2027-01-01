pub(super) const ENTRIES: &[(&str, &str, &str)] = &[
  (
    "streams.skipped_large",
    "展開サイズ上限を超えるストリーム{0}件の再圧縮を見送った",
    "skipped recompressing {0} stream(s) that exceed the decompressed size limit",
  ),
  (
    "streams.zopfli_budget",
    "zopfli の時間上限に達したため{0}件のストリームは通常の Flate で圧縮した",
    "compressed {0} stream(s) with ordinary Flate after reaching the zopfli time budget",
  ),
  (
    "pdfa.actions_removed",
    "PDF/A化のためJavaScript/アクションを{0}件除去した",
    "removed {0} JavaScript/action entries for PDF/A conversion",
  ),
  (
    "pdfa.encrypted",
    "暗号化されているためPDF/Aには適合しない",
    "not PDF/A conformant because the document is encrypted",
  ),
  (
    "pdfa.shaped_not_guaranteed",
    "PDF/A-2b整形を行ったが完全な適合は保証しない (色空間・注釈・透明などは未検証)",
    "shaped toward PDF/A-2b but full conformance is not guaranteed (color spaces, annotations, transparency, etc. are unverified)",
  ),
  (
    "pdfa.xmp_rebuilt",
    "既存XMPメタデータを解釈できなかったため作り直した",
    "rebuilt the XMP metadata because the existing metadata could not be parsed",
  ),
  ("pdfa.unnamed_font", "(名前なし)", "(unnamed)"),
  (
    "pdfa.unembedded_fonts",
    "埋め込まれていないフォントがあるためPDF/Aに適合しない: {0}",
    "not PDF/A conformant because some fonts are not embedded: {0}",
  ),
];
