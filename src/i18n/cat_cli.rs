pub(super) const ENTRIES: &[(&str, &str, &str)] = &[
  ("cli.preset_invalid", "--preset は standard|strong|print|web|archive|redistill", "--preset must be standard|strong|print|web|archive|redistill"),
  ("cli.missing_arg", "{0} の引数がない", "{0} requires an argument"),
  ("cli.quality_invalid", "--quality は1-100の整数", "--quality must be an integer from 1 to 100"),
  ("cli.dpi_number", "--dpi は数値", "--dpi must be a number"),
  ("cli.sampling_invalid", "--sampling は 444|422|420", "--sampling must be 444|422|420"),
  ("cli.compat_invalid", "--compat は 1.4|1.5|1.6|1.7|2.0", "--compat must be 1.4|1.5|1.6|1.7|2.0"),
  ("cli.mono_threshold_invalid", "--mono-threshold は 0.0〜1.0 の数値", "--mono-threshold must be a number from 0.0 to 1.0"),
  ("cli.target_invalid", "--target は any|acrobat|sumatra|pdfjs|pdfium", "--target must be any|acrobat|sumatra|pdfjs|pdfium"),
  ("cli.subset_invalid", "--subset は pdfa-2b|pdfx-4|pdfua-1", "--subset must be pdfa-2b|pdfx-4|pdfua-1"),
  ("cli.unknown_option", "不明なオプション: {0}", "unknown option: {0}"),
  ("cli.input_required", "入力PDFを1つ指定する", "specify exactly one input PDF"),
  ("cli.colors_one", "--gray / --rgb / --cmyk / --mono は1つだけ指定する", "specify only one of --gray / --rgb / --cmyk / --mono"),
  ("cli.mono_threshold_requires_mono", "--mono-threshold は --mono と併用する", "--mono-threshold requires --mono"),
  ("cli.password_conflict", "--password と --password-env は同時指定できない", "--password and --password-env cannot be used together"),
  ("cli.mono_dither_requires_mono", "--mono-dither は --mono と併用する", "--mono-dither requires --mono"),
  ("cli.mutually_exclusive", "--{0} と --{1} は同時指定できない", "--{0} and --{1} cannot be used together"),
  ("cli.analyze_conflict_trials", "--analyze は圧縮しないため --best / --chain / --via-gs / --gs-path と併用できない", "--analyze does not compress, so it cannot be used with --best / --chain / --via-gs / --gs-path"),
  ("cli.analyze_output_conflict", "--analyze はファイルを出力しないため -o と併用できない", "--analyze does not write a file, so it cannot be used with -o"),
  ("cli.chain_invalid", "--chain は gs,strong のように段を2〜4個、standard|strong|redistill|gs で指定する", "--chain takes 2 to 4 stages such as gs,strong, each standard|strong|redistill|gs"),
  ("cli.chain_conflict", "--chain は --best / --via-gs と併用できない", "--chain cannot be used with --best / --via-gs"),
  ("cli.mono_chain_gs_conflict", "--mono は Ghostscript の色変換へ翻訳できないため gs を含む --chain と併用できない", "--mono cannot be translated to Ghostscript color conversion, so it cannot be used with a --chain that includes gs"),
  ("cli.best_via_gs_conflict", "--best は内部で gs も試行するため --via-gs と併用できない", "--best already tries gs internally, so it cannot be used with --via-gs"),
  ("cli.best_chain_preset_conflict", "--best / --chain は --preset / --quality / --dpi と併用できない", "--best / --chain cannot be used with --preset / --quality / --dpi"),
  ("cli.best_chain_strict_conflict", "--best / --chain は構造ツリー等を落とす候補を含むため --strict と併用できない", "--best / --chain include candidates that drop the structure tree and more, so they cannot be used with --strict"),
  ("cli.best_chain_subset_conflict", "--best / --chain は --pdfa / --subset / --brotli と併用できない", "--best / --chain cannot be used with --pdfa / --subset / --brotli"),
  ("cli.via_gs_subset_conflict", "--via-gs と --pdfa / --subset は併用できない", "--via-gs cannot be used with --pdfa / --subset"),
  ("cli.mono_via_gs_conflict", "--mono は Ghostscript の色変換へ翻訳できないため --via-gs と併用できない", "--mono cannot be translated to Ghostscript color conversion, so it cannot be used with --via-gs"),
  ("cli.via_gs_annotation_conflict", "--via-gs では注釈やJavaScriptの扱いを指定できない (gsの再蒸留に任せる)", "with --via-gs, annotation and JavaScript handling cannot be specified (left to gs redistillation)"),
  ("cli.aggressive_inline_conflict", "--aggressive は Form 展開の指定のため --no-inline-forms とは併用できない", "--aggressive controls Form expansion, so it cannot be used with --no-inline-forms"),
  ("cli.flatten_strip_conflict", "--flatten と --strip-annotations は同時指定できない (焼き込むか落とすか)", "--flatten and --strip-annotations cannot be used together (flatten or drop)"),
  ("cli.dpi_nonnegative", "--dpi は0以上の数値", "--dpi must be a number of 0 or more"),
  ("cli.pdfa2b_compat", "pdfa-2b は PDF 1.7 が土台のため --compat は 1.7 か未指定にする", "pdfa-2b is based on PDF 1.7, so --compat must be 1.7 or unspecified"),
  ("cli.pdfx4_color_conflict", "pdfx-4 は CMYK が前提のため --gray / --rgb / --mono とは併用できない", "pdfx-4 requires CMYK, so it cannot be used with --gray / --rgb / --mono"),
  ("cli.pdfx4_compat", "pdfx-4 は PDF 1.6 が土台のため --compat は 1.6 か未指定にする", "pdfx-4 is based on PDF 1.6, so --compat must be 1.6 or unspecified"),
  ("cli.pdfua1_structure_conflict", "pdfua-1 は構造ツリーが必須のため --strip-structure / strong とは併用できない", "pdfua-1 requires the structure tree, so it cannot be used with --strip-structure / strong"),
  ("cli.pdfua1_compat", "pdfua-1 は PDF 1.7 が土台のため --compat は 1.7 か未指定にする", "pdfua-1 is based on PDF 1.7, so --compat must be 1.7 or unspecified"),
  ("cli.pdfa_brotli_conflict", "--pdfa / pdfa-2b と --brotli は併用できない (BrotliDecodeはPDF/Aで認められない)", "--pdfa / pdfa-2b cannot be used with --brotli (BrotliDecode is not allowed in PDF/A)"),
  ("cli.subset_brotli_conflict", "--subset と --brotli は併用できない (サブセット規格にBrotliDecodeはない)", "--subset cannot be used with --brotli (subset standards have no BrotliDecode)"),
  ("cli.brotli_compat", "--brotli は PDF 2.0 拡張のため --compat は 2.0 か未指定にする", "--brotli is a PDF 2.0 extension, so --compat must be 2.0 or unspecified"),
  ("cli.brotli_target_acrobat", "--target acrobat は BrotliDecode を読めないため --brotli と併用できない", "--target acrobat cannot read BrotliDecode, so it cannot be used with --brotli"),
  ("cli.brotli_target_pdfjs", "--target pdfjs は BrotliDecode をまだ読めないため --brotli と併用できない", "--target pdfjs cannot read BrotliDecode yet, so it cannot be used with --brotli"),
  ("cli.brotli_target_pdfium", "--target pdfium は BrotliDecode が既定で無効のため --brotli と併用できない", "--target pdfium has BrotliDecode disabled by default, so it cannot be used with --brotli"),
  ("cli.json_requires_analyze", "--json は --analyze と併用する", "--json requires --analyze"),
  ("cli.subset_form_fonts_conflict", "--subset-form-fonts と --no-fonts は同時指定できない", "--subset-form-fonts and --no-fonts cannot be used together"),
  ("cli.usage", r#"使い方: gyuttopdf [オプション] 入力.pdf [-o 出力.pdf]

プリセット (--preset NAME。個別オプションが優先する):
  standard  既定。q80 / dpi150。構造・ヒンティング・色・注釈は保つ
  strong    q65 / dpi110。構造ツリーとヒンティングも落とす
  print     q92 / dpi300。CMYK化する
  web       q75 / dpi120。線形化し、JavaScriptと添付を落とす
  archive   q90 / dpi300。PDF/A-2b寄りに整形し、メタデータを保つ
  redistill gsの再蒸留に寄せる。strong + 注釈焼き込み + JavaScript・添付除去 + 透明度グループも畳む

オプション:
  -o, --output FILE   出力先 (既定: 入力名.gyutto.pdf)
      --quality N     JPEG品質 1-100
      --dpi N         画像の目標解像度。表示サイズから縮小する (0で縮小なし)
      --no-fonts      フォントのサブセット化をしない
      --subset-form-fonts
                      記入フォーム用フォントもサブセット化する (後入力で文字が欠ける場合がある)
      --no-images     画像の再エンコードをしない
      --no-content    描画コマンドの短縮をしない
      --keep-metadata /Metadata を残す
      --strip-structure / --keep-structure
                      構造ツリーを落とす / 保つ (落とすと読み上げ情報が消える)
      --strip-hinting / --keep-hinting
                      ヒンティングを落とす / 保つ (小さい文字が細くなる場合がある)
      --gray | --rgb | --cmyk | --mono
                      色変換。画像と描画色が対象 (--monoは1bit白黒2値化。シェーディングは対象外)
      --mono-threshold V
                      --mono の白黒閾値 0.0-1.0 (既定: 0.5)
      --mono-dither   --mono の画像2値化に Floyd-Steinberg ディザを使う (既定: 無効)
      --strip-annotations  注釈とフォームを落とす
      --strip-javascript   JavaScriptと危険なアクションを落とす
      --strip-attachments  添付ファイルを落とす
      --flatten       フォームと注釈の外観をページへ焼き込む
      --linearize     線形化する (Fast Web View。少し大きくなる)
      --pdfa          PDF/A-2b寄りに整形する (適合の保証はない)
      --subset S      サブセット指定 pdfa-2b|pdfx-4|pdfua-1 (適合の保証はない)
      --target T      対象ビューアー any|acrobat|sumatra|pdfjs|pdfium
      --brotli        BrotliDecodeで圧縮する (PDF 2.0拡張。読めるビューアーが限られる)
      --zopfli        Flateストリームをzopfliで圧縮する (大幅に遅いが少し小さくなる)
      --inline-forms / --no-inline-forms
                      1回だけ使われるForm XObjectを展開する / しない
      --aggressive    透明度グループも畳む (半透明の重なり合成が変わる場合がある)
      --via-gs        インストール済みGhostscriptで再蒸留する (構造や注釈は失われる)
      --analyze       圧縮せずに容量内訳と推奨手段だけ出す
      --json          --analyze の結果をJSON形式で出力する
      --best          解析で候補を絞って並列試行し最小を採用する (--best=all で5候補すべて)
      --chain C       組み合わせ圧縮 gs,strong / strong,gs (段は standard|strong|redistill|gs)
      --gs-path PATH  Ghostscriptの実行ファイル (既定: 環境変数GYUTTOPDF_GS、次にPATH上のgs/gswin64c)
      --sampling S    JPEGの色差サンプリング 444|422|420 (既定: 420)
      --compat V      PDF版 1.4|1.5|1.6|1.7|2.0 (1.4ではオブジェクトストリームなし)
      --strict        警告になる変換がある場合はエラーで止める
      --allow-larger  出力が入力より大きくてもそのまま書く
      --password PW   暗号化PDFを開くパスワード (復号して出力するため暗号化と権限制限は外れる)
      --password-env NAME
                      環境変数 NAME からパスワードを読む (--password と同時指定できない)
      --force         署名付きPDFでも処理する (署名は無効になる)
      --lang LANG     表示言語 en|ja (既定: 環境変数GYUTTOPDF_LANG、なければ en)
  -V, --version       バージョンを表示
  -h, --help          この説明
"#, r#"Usage: gyuttopdf [options] input.pdf [-o output.pdf]

Presets (--preset NAME; individual options take precedence):
  standard  Default. q80 / dpi150. Keeps structure, hinting, color, and annotations
  strong    q65 / dpi110. Also drops the structure tree and hinting
  print     q92 / dpi300. Converts to CMYK
  web       q75 / dpi120. Linearizes and drops JavaScript and attachments
  archive   q90 / dpi300. Shapes toward PDF/A-2b and keeps metadata
  redistill Approximates gs redistillation. strong + flatten annotations + remove JavaScript and attachments + flatten transparency groups

Options:
  -o, --output FILE   Output file (default: input name.gyutto.pdf)
      --quality N     JPEG quality 1-100
      --dpi N         Target image resolution; downscales from the display size (0 disables downscaling)
      --no-fonts      Do not subset fonts
      --subset-form-fonts
                      Also subset fonts for fillable forms (characters may be missing for later input)
      --no-images     Do not re-encode images
      --no-content    Do not shorten drawing commands
      --keep-metadata Keep /Metadata
      --strip-structure / --keep-structure
                      Drop / keep the structure tree (dropping removes screen-reader information)
      --strip-hinting / --keep-hinting
                      Drop / keep hinting (small text may become thinner)
      --gray | --rgb | --cmyk | --mono
                      Color conversion for images and drawing colors (--mono binarizes to 1-bit black and white; shadings are excluded)
      --mono-threshold V
                      Black/white threshold for --mono, 0.0-1.0 (default: 0.5)
      --mono-dither   Use Floyd-Steinberg dithering for --mono image binarization (default: off)
      --strip-annotations  Drop annotations and forms
      --strip-javascript   Drop JavaScript and dangerous actions
      --strip-attachments  Drop attachments
      --flatten       Flatten form and annotation appearances into the page
      --linearize     Linearize (Fast Web View; slightly larger)
      --pdfa          Shape toward PDF/A-2b (conformance is not guaranteed)
      --subset S      Subset specification pdfa-2b|pdfx-4|pdfua-1 (conformance is not guaranteed)
      --target T      Target viewer any|acrobat|sumatra|pdfjs|pdfium
      --brotli        Compress with BrotliDecode (PDF 2.0 extension; few viewers can read it)
      --zopfli        Compress Flate streams with zopfli (much slower, slightly smaller)
      --inline-forms / --no-inline-forms
                      Expand / do not expand Form XObjects used only once
      --aggressive    Also flatten transparency groups (translucent overlap compositing may change)
      --via-gs        Redistill with the installed Ghostscript (structure and annotations are lost)
      --analyze       Only report the size breakdown and recommended approach, without compressing
      --json          Print --analyze results as JSON
      --best          Narrow candidates by analysis, try them in parallel, and adopt the smallest (--best=all tries all 5)
      --chain C       Combined compression gs,strong / strong,gs (stages are standard|strong|redistill|gs)
      --gs-path PATH  Ghostscript executable (default: GYUTTOPDF_GS environment variable, then gs/gswin64c on PATH)
      --sampling S    JPEG chroma subsampling 444|422|420 (default: 420)
      --compat V      PDF version 1.4|1.5|1.6|1.7|2.0 (no object streams at 1.4)
      --strict        Stop with an error if any conversion would produce a warning
      --allow-larger  Write the output even if it is larger than the input
      --password PW   Password for an encrypted PDF (the output is decrypted, so encryption and permission restrictions are removed)
      --password-env NAME
                      Read the password from environment variable NAME (cannot be used with --password)
      --force         Process a signed PDF anyway (the signature becomes invalid)
      --lang LANG     Display language en|ja (default: GYUTTOPDF_LANG environment variable, otherwise en)
  -V, --version       Show the version
  -h, --help          Show this help
"#),
];
