pub(super) const ENTRIES: &[(&str, &str, &str)] = &[
  (
    "fonts.unreadable_content_stream",
    "読めないコンテンツストリーム ({0} {1}) があるためフォントのサブセット化を見送った",
    "Skipped font subsetting because a content stream ({0} {1}) could not be read",
  ),
  (
    "fonts.font_name_not_in_resources",
    "資源辞書に無いフォント名があるためサブセット化を見送った",
    "Skipped font subsetting because a font name is missing from the resource dictionary",
  ),
  (
    "fonts.direct_dict_font",
    "直接辞書のフォントがあるためサブセット化を見送った",
    "Skipped font subsetting because a font is a direct dictionary",
  ),
  (
    "fonts.form_fonts_ascii_only",
    "フォーム用フォントはASCII範囲と既存の入力値だけ残した (日本語入力は欠ける場合がある)",
    "Kept only the ASCII range and existing input values for form fonts (Japanese input may be missing glyphs)",
  ),
  (
    "fonts.form_fonts_excluded",
    "記入フォーム用フォント{0}件をサブセット化の対象から外した (--subset-form-fonts で対象に含められる)",
    "Excluded {0} form font(s) from subsetting (--subset-form-fonts includes them)",
  ),
  (
    "fonts.simple_font_skipped_unparseable",
    "解析できないストリームがあるため単純フォント変換を見送った",
    "Skipped simple-font conversion because a stream could not be parsed",
  ),
  (
    "fonts.subset_failed_kept",
    "サブセット化に失敗したフォントをそのまま残した",
    "Kept a font unchanged because subsetting failed",
  ),
  (
    "fontmerge.merge_skipped",
    "フォント {0} のサブセット統合を見送った: {1}",
    "Skipped subset merging for font {0}: {1}",
  ),
  (
    "fontmerge.not_a_dictionary",
    "辞書でない",
    "not a dictionary",
  ),
  (
    "fontmerge.encoding_not_identity",
    "Encoding が Identity でない",
    "Encoding is not Identity",
  ),
  (
    "fontmerge.no_descendant_fonts",
    "DescendantFonts がない",
    "no DescendantFonts",
  ),
  (
    "fontmerge.descendant_count_not_one",
    "子孫フォントが1つでない",
    "descendant font count is not one",
  ),
  (
    "fontmerge.descendant_not_indirect",
    "子孫が間接でない",
    "descendant font is not an indirect reference",
  ),
  (
    "fontmerge.descendant_unreadable",
    "子孫が読めない",
    "descendant font is unreadable",
  ),
  (
    "fontmerge.not_cidfonttype2",
    "CIDFontType2 でない",
    "not CIDFontType2",
  ),
  (
    "fontmerge.no_font_descriptor",
    "FontDescriptor がない",
    "no FontDescriptor",
  ),
  (
    "fontmerge.font_descriptor_unreadable",
    "読めない",
    "FontDescriptor is unreadable",
  ),
  ("fontmerge.no_fontfile2", "FontFile2 がない", "no FontFile2"),
  ("fontmerge.not_a_stream", "ストリームでない", "not a stream"),
  (
    "fontmerge.decompress_failed",
    "解凍できない",
    "cannot decompress",
  ),
  (
    "fontmerge.cidtogidmap_unreadable",
    "CIDToGIDMap が読めない",
    "CIDToGIDMap is unreadable",
  ),
  (
    "fontmerge.cidtogidmap_unknown_format",
    "CIDToGIDMap の形式が不明",
    "unknown CIDToGIDMap format",
  ),
  (
    "fontmerge.shared_outside_group",
    "群の外とフォントファイルか FontDescriptor を共有している",
    "shares a font file or FontDescriptor with a font outside the group",
  ),
  (
    "fontmerge.not_truetype",
    "TrueType として読めない",
    "unreadable as TrueType",
  ),
  (
    "fontmerge.not_smaller",
    "小さくならない ({0} → {1} bytes)",
    "would not get smaller ({0} → {1} bytes)",
  ),
  (
    "fontmerge.composite_too_deep",
    "複合グリフの入れ子が深すぎる",
    "composite glyph nesting is too deep",
  ),
  (
    "fontmerge.gid_out_of_range",
    "GID が範囲外",
    "GID out of range",
  ),
  (
    "fontmerge.too_many_glyphs",
    "統合後のグリフ数が多すぎる",
    "too many glyphs after merging",
  ),
  (
    "fontmerge.composite_broken",
    "複合グリフが壊れている",
    "composite glyph is broken",
  ),
  (
    "fontmerge.table_present",
    "{0} テーブルがある",
    "has a {0} table",
  ),
  (
    "fontmerge.units_per_em_differs",
    "unitsPerEm が違う",
    "unitsPerEm differs",
  ),
  (
    "fontmerge.table_differs",
    "{0} テーブルが違う",
    "{0} table differs",
  ),
  (
    "simple_font.resource_name_conflict",
    "資源辞書でフォント名の解決先が食い違うため単純フォント変換を見送った",
    "Skipped simple-font conversion because resource dictionaries resolve a font name differently",
  ),
  (
    "simple_font.stream_not_rewritable",
    "単純フォント変換で文字列を書き換えられないストリームがあった",
    "A stream's strings could not be rewritten during simple-font conversion",
  ),
  (
    "simple_font.font_dict_unreadable",
    "フォント辞書が読めない",
    "font dictionary is unreadable",
  ),
  (
    "simple_font.unknown_encoding_skipped",
    "符号化が分からない単純フォントの変換を見送った",
    "skipped converting a simple font with an unknown encoding",
  ),
  (
    "simple_font.tounicode_unreadable_skipped",
    "ToUnicodeを読めない単純フォントの変換を見送った",
    "skipped converting a simple font whose ToUnicode is unreadable",
  ),
  (
    "simple_font.fontfile2_unreadable",
    "FontFile2を読めない",
    "FontFile2 is unreadable",
  ),
  (
    "simple_font.font_file_unreadable",
    "フォントファイルを読めない",
    "font file is unreadable",
  ),
  (
    "simple_font.glyph_unidentified_skipped",
    "コード {0} のグリフを特定できない単純フォントの変換を見送った",
    "skipped converting a simple font whose glyph for code {0} cannot be identified",
  ),
  (
    "simple_font.font_dict_not_rewritable",
    "フォント辞書を書き換えられない",
    "font dictionary cannot be rewritten",
  ),
];
