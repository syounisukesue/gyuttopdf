pub(super) const ENTRIES: &[(&str, &str, &str)] = &[
  (
    "images.skipped_pixel_limit",
    "画素数上限を超える画像{0}件の再エンコードを見送った",
    "skipped re-encoding {0} image(s) that exceed the pixel count limit",
  ),
  (
    "images.skipped_memory_limit",
    "画像メモリ上限を超える画像{0}件の再エンコードを見送った",
    "skipped re-encoding {0} image(s) that exceed the image memory limit",
  ),
  (
    "images.skipped_stream_limit",
    "展開サイズ上限を超える画像{0}件の再エンコードを見送った",
    "skipped re-encoding {0} image(s) that exceed the decompressed size limit",
  ),
  (
    "images.skipped_mono_smask",
    "SMask がある画像{0}件は透過保持のため2値化の対象から外した",
    "excluded {0} image(s) with an SMask from binarization to preserve transparency",
  ),
  (
    "images.unreadable_stream",
    "画像ストリームが読めない",
    "cannot read image stream",
  ),
  ("images.missing_width", "Widthなし", "missing Width"),
  ("images.missing_height", "Heightなし", "missing Height"),
  (
    "images.unreadable_jpeg_kept",
    "JPEGを読めない画像を残した: {0}",
    "kept an image whose JPEG could not be read: {0}",
  ),
  (
    "images.stream_decode_failed",
    "画像ストリームを解けない: {0}",
    "could not decode image stream: {0}",
  ),
  (
    "images.pixel_count_mismatch",
    "画素数が合わない",
    "pixel count does not match",
  ),
  (
    "images.stream_vanished",
    "画像ストリームが消えた",
    "image stream disappeared",
  ),
  (
    "image_opt.smask_dropped",
    "全不透明な SMask {0}件の参照を外した",
    "removed references to {0} fully opaque SMask(s)",
  ),
  (
    "image_opt.smask_binarized",
    "2値 SMask {0}件を 1bit 化した",
    "converted {0} binary SMask(s) to 1-bit",
  ),
  (
    "image_pixels.jpeg_pre_filter_kept",
    "JPEGの前段フィルタを解けない画像を残した",
    "kept an image whose pre-JPEG filters could not be decoded",
  ),
  (
    "image_pixels.double_wrapped_jpeg",
    "二重ラップJPEGを剥がせない: {0}",
    "could not strip double-wrapped JPEG: {0}",
  ),
  (
    "image_pixels.jpeg_encode_failed",
    "JPEG化に失敗: {0}",
    "JPEG encoding failed: {0}",
  ),
];
