pub(super) const ENTRIES: &[(&str, &str, &str)] = &[
  (
    "cff.seac_too_deep",
    "seac の入れ子が深すぎる",
    "seac nesting is too deep",
  ),
  ("cff.glyph_missing", "グリフ {0} がない", "no glyph {0}"),
  ("cff.stack_underflow", "スタック不足", "stack underflow"),
  (
    "cff.callsubr_too_deep",
    "callsubr の入れ子が深すぎる",
    "callsubr nesting is too deep",
  ),
  (
    "cff.charstring_truncated",
    "CharStringが切れている",
    "CharString is truncated",
  ),
  ("cff.subrs_missing", "Subrs {0} がない", "no Subrs {0}"),
  (
    "cff.unsupported_operator",
    "未対応の CharString 演算子 {0}",
    "unsupported CharString operator {0}",
  ),
  (
    "cff.vertical_sbw_unsupported",
    "縦書き sbw は未対応",
    "vertical sbw is unsupported",
  ),
  ("cff.div_by_zero", "0 除算", "div by zero"),
  ("cff.nothing_to_pop", "pop する値がない", "no value to pop"),
  (
    "cff.unsupported_escape_operator",
    "未対応の CharString 拡張演算子 12 {0}",
    "unsupported CharString escape operator 12 {0}",
  ),
  (
    "cff.operand_count_mismatch",
    "オペランド数が合わない",
    "operand count mismatch",
  ),
  (
    "cff.flex_operand_mismatch",
    "flex の引数が合わない",
    "flex operand mismatch",
  ),
  (
    "cff.flex_not_started",
    "flex の開始がない",
    "flex not started",
  ),
  (
    "cff.flex_point_count",
    "flex の点が {0} 個",
    "flex has {0} points",
  ),
  (
    "cff.flex_nested",
    "flex が入れ子になっている",
    "flex is nested",
  ),
  (
    "cff.hint_replacement_mismatch",
    "ヒント置換の引数が合わない",
    "hint replacement operand mismatch",
  ),
  (
    "cff.unsupported_othersubrs",
    "未対応の OtherSubrs {0}",
    "unsupported OtherSubrs {0}",
  ),
  (
    "cff_noncid.predefined_encoding_skipped",
    "定義済みEncodingの非CID CFFは安全側に見送る",
    "skipping non-CID CFF with a predefined Encoding to be safe",
  ),
  (
    "cff_noncid.encoding_out_of_range",
    "Encodingが範囲外",
    "Encoding out of range",
  ),
  (
    "cff_noncid.encoding_truncated",
    "Encodingが途中で終わる",
    "Encoding ends prematurely",
  ),
  (
    "cff_noncid.unknown_encoding_format",
    "未知のCFF Encoding形式",
    "unknown CFF Encoding format",
  ),
  ("cff_noncid.bad_header", "CFFヘッダが不正", "bad CFF header"),
  (
    "cff_noncid.multiple_fonts",
    "複数フォントCFFは対象外",
    "multi-font CFF is unsupported",
  ),
  (
    "cff_noncid.top_dict_not_one",
    "Top DICTが1つでない",
    "Top DICT count is not one",
  ),
  (
    "cff_noncid.cid_keyed_other_path",
    "CID-keyed CFFは別経路",
    "CID-keyed CFF takes another path",
  ),
  (
    "cff_noncid.no_charstrings",
    "CharStringsなし",
    "no CharStrings",
  ),
  ("cff_noncid.no_private", "Privateなし", "no Private"),
  (
    "cff_noncid.bad_private_length",
    "Private長不正",
    "bad Private length",
  ),
  (
    "cff_noncid.bad_private_offset",
    "Private位置不正",
    "bad Private offset",
  ),
  (
    "cff_noncid.bad_private_form",
    "Private形式不正",
    "bad Private form",
  ),
  (
    "cff_noncid.private_out_of_range",
    "Private範囲外",
    "Private out of range",
  ),
  (
    "cff_noncid.code_not_in_encoding",
    "使用コードがCFF内蔵Encodingにない",
    "used code is not in the CFF built-in Encoding",
  ),
  (
    "cff_noncid.no_glyphs_to_remove",
    "削減できるグリフがない",
    "no glyphs can be removed",
  ),
  (
    "cff_noncid.global_calls_local",
    "グローバルからローカル呼び出し",
    "global subroutine calls a local one",
  ),
  (
    "cffbuild.charstring_truncated",
    "CharStringが途中で終わる",
    "CharString ends prematurely",
  ),
  (
    "cffbuild.mask_truncated",
    "CharStringのマスクが途中で終わる",
    "CharString mask ends prematurely",
  ),
  (
    "cffbuild.no_subroutine_number",
    "サブルーチン番号がない",
    "no subroutine number",
  ),
  (
    "cffbuild.subroutine_number_not_integer",
    "サブルーチン番号が整数でない",
    "subroutine number is not an integer",
  ),
  (
    "cffbuild.local_subroutine_out_of_range",
    "ローカルサブルーチン番号が範囲外",
    "local subroutine number out of range",
  ),
  (
    "cffbuild.global_subroutine_out_of_range",
    "グローバルサブルーチン番号が範囲外",
    "global subroutine number out of range",
  ),
  (
    "cffbuild.global_calls_local",
    "グローバルサブルーチンがローカルを呼ぶ",
    "global subroutine calls a local one",
  ),
  (
    "cffread.dict_truncated",
    "DICTが途中で終わる",
    "DICT ends prematurely",
  ),
  (
    "cffread.dict_real_truncated",
    "DICTの実数が途中で終わる",
    "DICT real number ends prematurely",
  ),
  (
    "cffread.dict_unknown_byte",
    "DICTに未知のバイト {0} がある",
    "unknown byte {0} in DICT",
  ),
  (
    "cffread.dict_no_trailing_operator",
    "DICTの末尾に演算子がない",
    "no operator at the end of DICT",
  ),
  (
    "cffread.index_truncated",
    "INDEXが途中で終わる",
    "INDEX ends prematurely",
  ),
  (
    "cffread.index_bad_offset_size",
    "INDEXのオフセット長が不正",
    "bad INDEX offset size",
  ),
  (
    "cffread.index_offsets_reversed",
    "INDEXのオフセットが逆転している",
    "INDEX offsets go backwards",
  ),
  (
    "cffread.index_out_of_range",
    "INDEXが範囲外を指す",
    "INDEX points out of range",
  ),
  (
    "cffread.cff_truncated",
    "CFFが途中で終わる",
    "CFF ends prematurely",
  ),
  (
    "cffread.unknown_predefined_charset",
    "未知の定義済みcharset",
    "unknown predefined charset",
  ),
  (
    "cffread.predefined_charset_glyph_count",
    "定義済みcharsetのグリフ数が合わない",
    "predefined charset glyph count mismatch",
  ),
  (
    "cffread.charset_out_of_range",
    "charsetが範囲外",
    "charset out of range",
  ),
  (
    "cffread.charset_truncated",
    "charsetが途中で終わる",
    "charset ends prematurely",
  ),
  (
    "cffread.charset_cid_out_of_range",
    "charsetのCIDが範囲外",
    "charset CID out of range",
  ),
  (
    "cffread.charset_format_unsupported",
    "charset形式 {0} は対象外",
    "charset format {0} is unsupported",
  ),
  (
    "cffread.charset_glyph_count",
    "charsetのグリフ数が合わない",
    "charset glyph count mismatch",
  ),
  (
    "cffread.fdselect_out_of_range",
    "FDSelectが範囲外",
    "FDSelect out of range",
  ),
  (
    "cffread.fdselect_truncated",
    "FDSelectが途中で終わる",
    "FDSelect ends prematurely",
  ),
  (
    "cffread.fdselect_bad_range",
    "FDSelectの範囲が不正",
    "bad FDSelect range",
  ),
  (
    "cffread.fdselect_glyph_count",
    "FDSelectのグリフ数が合わない",
    "FDSelect glyph count mismatch",
  ),
  (
    "cffread.fdselect_format_unsupported",
    "FDSelect形式 {0} は対象外",
    "FDSelect format {0} is unsupported",
  ),
  (
    "cffread.header_unreadable",
    "CFFのヘッダが読めない",
    "CFF header is unreadable",
  ),
  (
    "cffread.bad_header_length",
    "CFFのヘッダ長が不正",
    "bad CFF header length",
  ),
  (
    "cffread.multiple_fonts",
    "CFFにフォントが複数入っている",
    "CFF contains multiple fonts",
  ),
  (
    "cffread.top_dict_not_one",
    "CFFのTop DICTが1つでない",
    "CFF Top DICT count is not one",
  ),
  (
    "cffread.non_cid_keyed_unsupported",
    "CID-keyedでないCFFは対象外",
    "non-CID-keyed CFF is unsupported",
  ),
  (
    "cffread.top_dict_private_unsupported",
    "Top DICTにPrivateがあるCFFは対象外",
    "CFF with Private in the Top DICT is unsupported",
  ),
  (
    "cffread.no_charstrings_offset",
    "CharStringsの位置がない",
    "no CharStrings offset",
  ),
  ("cffread.no_glyphs", "グリフがないCFF", "CFF with no glyphs"),
  (
    "cffread.no_charset_offset",
    "charsetの位置がない",
    "no charset offset",
  ),
  (
    "cffread.no_fdarray_offset",
    "FDArrayの位置がない",
    "no FDArray offset",
  ),
  (
    "cffread.bad_fdarray_count",
    "FDArrayの数が不正",
    "bad FDArray count",
  ),
  (
    "cffread.no_fdselect_offset",
    "FDSelectの位置がない",
    "no FDSelect offset",
  ),
  (
    "cffread.fdselect_fd_out_of_range",
    "FDSelectが範囲外のFDを指す",
    "FDSelect points to an out-of-range FD",
  ),
  (
    "cffread.font_dict_no_private",
    "Font DICTにPrivateがない",
    "no Private in Font DICT",
  ),
  (
    "cffread.private_length_unreadable",
    "Privateの長さが読めない",
    "Private length is unreadable",
  ),
  (
    "cffread.private_offset_unreadable",
    "Privateの位置が読めない",
    "Private offset is unreadable",
  ),
  (
    "cffread.bad_private_spec",
    "Privateの指定が不正",
    "bad Private specification",
  ),
  (
    "cffread.private_dict_out_of_range",
    "Private DICTが範囲外",
    "Private DICT out of range",
  ),
  (
    "cffsubset.unreadable_stream_skipped",
    "読めないコンテンツストリームがあるためCFFフォントのサブセット化を見送った",
    "Skipped CFF font subsetting because a content stream could not be read",
  ),
  (
    "cffsubset.font_name_not_in_resources",
    "資源辞書に無いフォント名があるためCFFフォントのサブセット化を見送った",
    "Skipped CFF font subsetting because a font name is missing from the resource dictionary",
  ),
  (
    "cffsubset.direct_dict_font",
    "直接辞書のフォントがあるためCFFフォントのサブセット化を見送った",
    "Skipped CFF font subsetting because a font is a direct dictionary",
  ),
  (
    "cffsubset.unreadable_kept",
    "CFFフォントを読めないためそのまま残した",
    "Kept a CFF font unchanged because it could not be read",
  ),
  (
    "cffsubset.subset_skipped",
    "CFFフォントのサブセット化を見送った: {0}",
    "Skipped CFF font subsetting: {0}",
  ),
  (
    "type1.length_unreadable",
    "長さが読めない",
    "length is unreadable",
  ),
  ("type1.rd_not_found", "RD が見つからない", "RD not found"),
  (
    "type1.charstring_truncated",
    "CharString が途中で切れている",
    "CharString is truncated",
  ),
  (
    "type1.eexec_not_found",
    "eexec が見つからない",
    "eexec not found",
  ),
  (
    "type1.charstrings_unreadable",
    "CharStrings か .notdef が読めない",
    "CharStrings or .notdef is unreadable",
  ),
  (
    "type1.subrs_count_unreadable",
    "/Subrs の個数が読めない",
    "/Subrs count is unreadable",
  ),
  (
    "type1.subrs_index_unreadable",
    "Subrs の添字が読めない",
    "Subrs index is unreadable",
  ),
  (
    "type1.glyph_name_unknown",
    "コード {0} のグリフ名が不明",
    "glyph name for code {0} is unknown",
  ),
  (
    "type1.unsupported_base_encoding",
    "対応していない BaseEncoding",
    "unsupported BaseEncoding",
  ),
  (
    "type1.unsupported_encoding",
    "対応していない Encoding",
    "unsupported Encoding",
  ),
  (
    "type1.fontfile_unreadable",
    "FontFile が読めない",
    "FontFile is unreadable",
  ),
  (
    "type1.fontfile_decompress_failed",
    "FontFile を解凍できない",
    "cannot decompress FontFile",
  ),
  (
    "type1.font_dict_unreadable",
    "フォント辞書が読めない",
    "font dictionary is unreadable",
  ),
  ("type1.no_used_codes", "使用コードが空", "no used codes"),
  (
    "type1.not_smaller",
    "変換後が小さくならない ({0} -> {1})",
    "converted font would not get smaller ({0} -> {1})",
  ),
  (
    "type1.conversion_skipped",
    "Type1→CFF変換を見送った ({0}): {1}",
    "Skipped Type1 to CFF conversion ({0}): {1}",
  ),
];
