pub(super) const ENTRIES: &[(&str, &str, &str)] = &[
  (
    "guard.total_limit",
    "文書全体の展開サイズ上限 ({0} bytes) を超過",
    "total decompressed size limit ({0} bytes) exceeded",
  ),
  (
    "guard.cannot_read_pdf",
    "PDFを読めない: {0}",
    "cannot read PDF: {0}",
  ),
  (
    "guard.cannot_decrypt",
    "暗号化PDFを復号できない (パスワード誤りまたは未対応方式): {0}",
    "cannot decrypt encrypted PDF (wrong password or unsupported method): {0}",
  ),
  (
    "guard.password_required",
    "暗号化PDFはパスワードが必要 (--password で指定するか復号してから渡す)",
    "encrypted PDF requires a password (pass --password or decrypt it first)",
  ),
  (
    "guard.decrypt_incomplete",
    "暗号化PDFの復号が完了しなかった (--password を確認するか復号してから渡す)",
    "decryption of the encrypted PDF did not complete (check --password or decrypt it first)",
  ),
  (
    "guard.decrypted_with_password",
    "暗号化PDFを指定パスワードで復号して処理した (出力では暗号化と権限制限が外れる)",
    "decrypted the encrypted PDF with the given password (output has no encryption or permission restrictions)",
  ),
  (
    "guard.decrypted_empty_password",
    "空ユーザーパスワードの暗号化PDFを復号して処理した (出力では暗号化と権限制限が外れる)",
    "decrypted the encrypted PDF with an empty user password (output has no encryption or permission restrictions)",
  ),
  (
    "guard.decompressed_limit",
    "展開サイズ上限を超過",
    "decompressed size limit exceeded",
  ),
  (
    "guard.decompressed_limit_bytes",
    "展開サイズ上限 ({0} bytes) を超過",
    "decompressed size limit ({0} bytes) exceeded",
  ),
  (
    "guard.brotli_failed",
    "Brotli展開に失敗: {0}",
    "Brotli decompression failed: {0}",
  ),
  (
    "guard.stream_decompress_failed",
    "ストリーム展開に失敗: {0}",
    "stream decompression failed: {0}",
  ),
  (
    "guard.output_catalog_unreadable",
    "出力PDFのCatalogが読めない",
    "cannot read the output PDF Catalog",
  ),
  (
    "guard.output_pages_ref_broken",
    "出力PDFのPages参照が壊れている",
    "output PDF Pages reference is broken",
  ),
  (
    "guard.output_pages_missing",
    "出力PDFのPagesオブジェクトが存在しない",
    "output PDF Pages object does not exist",
  ),
  (
    "guard.page_count_mismatch",
    "ページ数が一致しない (入力 {0} -> 出力 {1})",
    "page count mismatch (input {0} -> output {1})",
  ),
  (
    "guard.page_dict_missing",
    "ページ{0}の辞書が存在しない",
    "page {0} dictionary does not exist",
  ),
  (
    "guard.page_contents_ref_broken",
    "ページ{0}のContents参照が切れている",
    "page {0} Contents reference is dangling",
  ),
  (
    "guard.page_contents_array_ref_broken",
    "ページ{0}のContents配列参照が切れている",
    "page {0} Contents array reference is dangling",
  ),
  (
    "guard.page_contents_bad_type",
    "ページ{0}のContents型が不正",
    "page {0} Contents has an invalid type",
  ),
  (
    "guard.output_reload_failed",
    "出力PDFを再読込できない: {0}",
    "cannot reload the output PDF: {0}",
  ),
  (
    "guard.dangling_refs_increased",
    "切れたオブジェクト参照が増えた (入力 {0} -> 出力 {1})",
    "dangling object references increased (input {0} -> output {1})",
  ),
  (
    "guard.annot_counts_mismatch",
    "注釈の種類ごとの件数が一致しない",
    "annotation counts by type do not match",
  ),
  (
    "guard.form_fields_mismatch",
    "フォームのフィールド名または値が一致しない",
    "form field names or values do not match",
  ),
  (
    "guard.image_draws_decreased",
    "画像の描画回数が減った",
    "image draw count decreased",
  ),
  (
    "guard.outline_dests_decreased",
    "アウトラインの宛先が減った",
    "outline destinations decreased",
  ),
  (
    "guard.parent_tree_lost",
    "構造ツリーの ParentTree が失われた",
    "structure tree ParentTree was lost",
  ),
  (
    "guard.page_text_extract_failed",
    "ページ{0}のテキスト抽出に失敗: {1}",
    "text extraction failed on page {0}: {1}",
  ),
  (
    "guard.page_text_shrunk",
    "ページ{0}の抽出テキストが減った ({1} -> {2} bytes)",
    "extracted text shrank on page {0} ({1} -> {2} bytes)",
  ),
  (
    "guard.page_text_mismatch",
    "ページ{0}の抽出テキストが一致しない",
    "extracted text does not match on page {0}",
  ),
  (
    "guard.gs_output_reload_failed",
    "gs出力PDFを再読込できない: {0}",
    "cannot reload the gs output PDF: {0}",
  ),
];
