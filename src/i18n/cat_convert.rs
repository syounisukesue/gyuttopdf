pub(super) const ENTRIES: &[(&str, &str, &str)] = &[
  ("convert.jpx_compat", "JPEG 2000 (JPXDecode) は PDF 1.5 以降の機能だが --compat {0} のまま残した", "JPEG 2000 (JPXDecode) requires PDF 1.5 or later but was kept with --compat {0}"),
  ("convert.jbig2_compat", "JBIG2 は PDF 1.4 以降の機能だが --compat {0} のまま残した", "JBIG2 requires PDF 1.4 or later but was kept with --compat {0}"),
  ("convert.gs_failed", "gs が失敗した (終了コード {0}){1}", "gs failed (exit code {0}){1}"),
  ("convert.gs_cannot_start", "gs を起動できない ({0}。--gs-path か環境変数GYUTTOPDF_GSで指定する): {1}", "cannot start gs ({0}; specify it with --gs-path or the GYUTTOPDF_GS environment variable): {1}"),
  ("convert.gs_not_found", "gs が見つからない ({0}。--gs-path か環境変数GYUTTOPDF_GSで指定する): {1}", "gs not found ({0}; specify it with --gs-path or the GYUTTOPDF_GS environment variable): {1}"),
  ("convert.gs_no_candidate", "gs の候補がない", "no gs candidate available"),
];
