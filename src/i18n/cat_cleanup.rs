pub(super) const ENTRIES: &[(&str, &str, &str)] = &[
  (
    "form.catalog_unreadable",
    "カタログが読めない",
    "cannot read the catalog",
  ),
  (
    "form.da_font_unresolved",
    "フォームのDAが参照するフォントを特定できないためサブセット化を見送った",
    "skipped subsetting: cannot identify the font referenced by the form DA",
  ),
  (
    "flatten.no_appearance_kept",
    "外観ストリームがない注釈{0}件は焼き込まず残した",
    "kept {0} annotation(s) without an appearance stream instead of flattening them",
  ),
  (
    "flatten.rotated_kept",
    "回転した注釈{0}件は焼き込まず残した",
    "kept {0} rotated annotation(s) instead of flattening them",
  ),
  (
    "flatten.hidden_kept",
    "非表示の注釈{0}件は焼き込まず残した",
    "kept {0} hidden annotation(s) instead of flattening them",
  ),
  (
    "flatten.acroform_kept",
    "焼き込めなかった入力欄{0}件のため AcroForm を保持した",
    "kept the AcroForm for {0} form field(s) that could not be flattened",
  ),
  (
    "strip.acroform_dropped_with_annotations",
    "注釈除去に伴い AcroForm も落とした",
    "also dropped the AcroForm along with the annotations",
  ),
];
