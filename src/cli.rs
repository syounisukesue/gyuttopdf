use crate::*;

const USAGE: &str = "\
使い方: gyuttopdf [オプション] 入力.pdf [-o 出力.pdf]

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
      --no-images     画像の再エンコードをしない
      --no-content    描画コマンドの短縮をしない
      --keep-metadata /Metadata を残す
      --strip-structure / --keep-structure
                      構造ツリーを落とす / 保つ (落とすと読み上げ情報が消える)
      --strip-hinting / --keep-hinting
                      ヒンティングを落とす / 保つ (小さい文字が細くなる場合がある)
      --gray | --rgb | --cmyk
                      色変換。画像と描画色が対象 (シェーディングは対象外)
      --strip-annotations  注釈とフォームを落とす
      --strip-javascript   JavaScriptと危険なアクションを落とす
      --strip-attachments  添付ファイルを落とす
      --flatten       フォームと注釈の外観をページへ焼き込む
      --linearize     線形化する (Fast Web View。少し大きくなる)
      --pdfa          PDF/A-2b寄りに整形する (適合の保証はない)
      --subset S      サブセット指定 pdfa-2b|pdfx-4|pdfua-1 (適合の保証はない)
      --target T      対象ビューアー any|acrobat|sumatra|pdfjs|pdfium
      --brotli        BrotliDecodeで圧縮する (PDF 2.0拡張。読めるビューアーが限られる)
      --inline-forms / --no-inline-forms
                      1回だけ使われるForm XObjectを展開する / しない
      --aggressive    透明度グループも畳む (半透明の重なり合成が変わる場合がある)
      --via-gs        インストール済みGhostscriptで再蒸留する (構造や注釈は失われる)
      --analyze       圧縮せずに容量内訳と推奨手段だけ出す
      --best          解析で候補を絞って並列試行し最小を採用する (--best=all で5候補すべて)
      --chain C       組み合わせ圧縮 gs,strong / strong,gs (段は standard|strong|redistill|gs)
      --gs-path PATH  Ghostscriptの実行ファイル (既定: 環境変数GYUTTOPDF_GS、次にPATH上のgs/gswin64c)
      --sampling S    JPEGの色差サンプリング 444|422|420 (既定: 420)
      --compat V      PDF版 1.4|1.5|1.6|1.7|2.0 (1.4ではオブジェクトストリームなし)
      --strict        警告になる変換がある場合はエラーで止める
      --allow-larger  出力が入力より大きくてもそのまま書く
      --force         署名付きPDFでも処理する (署名は無効になる)
  -V, --version       バージョンを表示
  -h, --help          この説明
";

fn apply_preset(o: &mut Opts, name: &str) -> Result<(), String> {
  o.preset = name.to_string();
  match name {
    "standard" => {}
    "strong" => {
      o.quality = 65;
      o.dpi = 110.0;
      o.strip_structure = true;
      o.strip_hinting = true;
    }
    "print" => {
      o.quality = 92;
      o.dpi = 300.0;
      o.color = Some(ColorTarget::Cmyk);
      o.sampling = Sampling::S444;
    }
    "web" => {
      o.quality = 75;
      o.dpi = 120.0;
      o.linearize = true;
      o.strip_javascript = true;
      o.strip_attachments = true;
    }
    "redistill" => {
      o.quality = 65;
      o.dpi = 110.0;
      o.strip_structure = true;
      o.strip_hinting = true;
      o.flatten = true;
      o.strip_javascript = true;
      o.strip_attachments = true;
      o.aggressive = true;
    }
    "archive" => {
      o.quality = 90;
      o.dpi = 300.0;
      o.sampling = Sampling::S444;
      o.pdfa = true;
      o.keep_metadata = true;
    }
    _ => return Err("--preset は standard|strong|print|web|archive|redistill".into()),
  }
  Ok(())
}

pub(crate) fn parse_args() -> Result<Opts, String> {
  let mut o = Opts {
    input: PathBuf::new(),
    output: None,
    quality: 80,
    dpi: 150.0,
    fonts: true,
    images: true,
    content: true,
    keep_metadata: false,
    strip_structure: false,
    strip_hinting: false,
    color: None,
    strip_annotations: false,
    strip_javascript: false,
    strip_attachments: false,
    flatten: false,
    linearize: false,
    pdfa: false,
    compat: None,
    sampling: Sampling::S420,
    brotli: false,
    inline_forms: true,
    aggressive: false,
    via_gs: false,
    analyze: false,
    best: false,
    best_all: false,
    chain: None,
    preset: "standard".into(),
    gs_path: None,
    target: Target::Any,
    subset: None,
    strict: false,
    allow_larger: false,
    force: false,
  };
  let argv: Vec<String> = std::env::args().skip(1).collect();
  // プリセットを先に当て、個別オプションで上書きできるようにする
  let mut i = 0;
  while i < argv.len() {
    if argv[i] == "--preset" {
      apply_preset(&mut o, argv.get(i + 1).ok_or("--preset の引数がない")?)?;
      i += 1;
    }
    i += 1;
  }
  let mut seen: Vec<&'static str> = Vec::new();
  let mut args = argv.into_iter();
  let mut positional: Vec<String> = Vec::new();
  while let Some(a) = args.next() {
    match a.as_str() {
      "-h" | "--help" => {
        print!("{USAGE}");
        std::process::exit(0);
      }
      "-V" | "--version" => {
        println!("gyuttopdf {}", env!("CARGO_PKG_VERSION"));
        std::process::exit(0);
      }
      "-o" | "--output" => {
        o.output = Some(PathBuf::from(args.next().ok_or("-o の引数がない")?));
      }
      "--quality" => {
        seen.push("quality");
        o.quality = args
          .next()
          .ok_or("--quality の引数がない")?
          .parse()
          .map_err(|_| "--quality は1-100の整数")?;
        if !(1..=100).contains(&o.quality) {
          return Err("--quality は1-100の整数".into());
        }
      }
      "--dpi" => {
        seen.push("dpi");
        o.dpi = args
          .next()
          .ok_or("--dpi の引数がない")?
          .parse()
          .map_err(|_| "--dpi は数値")?;
      }
      "--preset" => {
        seen.push("preset");
        args.next();
      }
      "--sampling" => {
        o.sampling = match args.next().as_deref() {
          Some("444") => Sampling::S444,
          Some("422") => Sampling::S422,
          Some("420") => Sampling::S420,
          _ => return Err("--sampling は 444|422|420".into()),
        };
      }
      "--compat" => {
        let v = args.next().ok_or("--compat の引数がない")?;
        if !matches!(v.as_str(), "1.4" | "1.5" | "1.6" | "1.7" | "2.0") {
          return Err("--compat は 1.4|1.5|1.6|1.7|2.0".into());
        }
        o.compat = Some(v);
      }
      "--no-fonts" => o.fonts = false,
      "--no-images" => o.images = false,
      "--no-content" => o.content = false,
      "--keep-metadata" => o.keep_metadata = true,
      "--strip-structure" => {
        seen.push("strip-structure");
        o.strip_structure = true;
      }
      "--keep-structure" => {
        seen.push("keep-structure");
        o.strip_structure = false;
      }
      "--strip-hinting" => {
        seen.push("strip-hinting");
        o.strip_hinting = true;
      }
      "--keep-hinting" => {
        seen.push("keep-hinting");
        o.strip_hinting = false;
      }
      "--gray" => {
        seen.push("gray");
        o.color = Some(ColorTarget::Gray);
      }
      "--rgb" => {
        seen.push("rgb");
        o.color = Some(ColorTarget::Rgb);
      }
      "--cmyk" => {
        seen.push("cmyk");
        o.color = Some(ColorTarget::Cmyk);
      }
      "--strip-annotations" => {
        seen.push("strip-annotations");
        o.strip_annotations = true;
      }
      "--strip-javascript" => o.strip_javascript = true,
      "--strip-attachments" => o.strip_attachments = true,
      "--flatten" => {
        seen.push("flatten");
        o.flatten = true;
      }
      "--linearize" => {
        seen.push("linearize");
        o.linearize = true;
      }
      "--no-linearize" => {
        seen.push("no-linearize");
        o.linearize = false;
      }
      "--brotli" => {
        seen.push("brotli");
        o.brotli = true;
      }
      "--no-brotli" => {
        seen.push("no-brotli");
        o.brotli = false;
      }
      "--inline-forms" => {
        seen.push("inline-forms");
        o.inline_forms = true;
      }
      "--no-inline-forms" => {
        seen.push("no-inline-forms");
        o.inline_forms = false;
      }
      "--target" => {
        o.target = match args.next().as_deref() {
          Some("any") => Target::Any,
          Some("acrobat") => Target::Acrobat,
          Some("sumatra") => Target::Sumatra,
          Some("pdfjs") => Target::PdfJs,
          Some("pdfium") => Target::Pdfium,
          _ => return Err("--target は any|acrobat|sumatra|pdfjs|pdfium".into()),
        };
      }
      "--subset" => {
        o.subset = Some(match args.next().as_deref() {
          Some("pdfa-2b") => Subset::PdfA2b,
          Some("pdfx-4") => Subset::PdfX4,
          Some("pdfua-1") => Subset::PdfUa1,
          _ => return Err("--subset は pdfa-2b|pdfx-4|pdfua-1".into()),
        });
      }
      "--pdfa" => {
        seen.push("pdfa");
        o.pdfa = true;
        o.keep_metadata = true;
      }
      "--aggressive" => o.aggressive = true,
      "--via-gs" => {
        seen.push("via-gs");
        o.via_gs = true;
      }
      "--analyze" => o.analyze = true,
      "--best" => o.best = true,
      "--best=all" => {
        o.best = true;
        o.best_all = true;
      }
      "--chain" => {
        o.chain = Some(args.next().ok_or("--chain の引数がない")?);
      }
      "--gs-path" => {
        o.gs_path = Some(PathBuf::from(args.next().ok_or("--gs-path の引数がない")?));
      }
      "--strict" => o.strict = true,
      "--allow-larger" => o.allow_larger = true,
      "--force" => o.force = true,
      s if s.starts_with('-') && s != "-" => return Err(format!("不明なオプション: {s}")),
      s => positional.push(s.to_string()),
    }
  }
  validate(&mut o, &seen)?;
  if positional.len() != 1 {
    return Err(format!("入力PDFを1つ指定する\n{USAGE}"));
  }
  o.input = PathBuf::from(&positional[0]);
  Ok(o)
}

fn validate(o: &mut Opts, seen: &[&str]) -> Result<(), String> {
  let has = |f: &str| seen.contains(&f);
  let colors = ["gray", "rgb", "cmyk"].iter().filter(|f| has(f)).count();
  if colors > 1 {
    return Err("--gray / --rgb / --cmyk は1つだけ指定する".into());
  }
  for (a, b) in [
    ("strip-structure", "keep-structure"),
    ("strip-hinting", "keep-hinting"),
    ("linearize", "no-linearize"),
    ("brotli", "no-brotli"),
    ("inline-forms", "no-inline-forms"),
  ] {
    if has(a) && has(b) {
      return Err(format!("--{a} と --{b} は同時指定できない"));
    }
  }
  if o.gs_path.is_some() && !o.best && o.chain.is_none() && !o.analyze {
    o.via_gs = true;
  }
  if o.analyze {
    if o.best || o.chain.is_some() || has("via-gs") || o.gs_path.is_some() {
      return Err(
        "--analyze は圧縮しないため --best / --chain / --via-gs / --gs-path と併用できない".into(),
      );
    }
    if o.output.is_some() {
      return Err("--analyze はファイルを出力しないため -o と併用できない".into());
    }
  }
  if let Some(chain) = &o.chain {
    let stages: Vec<&str> = chain.split(',').collect();
    if !(2..=4).contains(&stages.len())
      || stages
        .iter()
        .any(|s| !matches!(*s, "standard" | "strong" | "redistill" | "gs"))
    {
      return Err(
        "--chain は gs,strong のように段を2〜4個、standard|strong|redistill|gs で指定する".into(),
      );
    }
    if o.best || has("via-gs") {
      return Err("--chain は --best / --via-gs と併用できない".into());
    }
  }
  if o.best && has("via-gs") {
    return Err("--best は内部で gs も試行するため --via-gs と併用できない".into());
  }
  if o.best || o.chain.is_some() {
    if has("preset") || has("quality") || has("dpi") {
      return Err("--best / --chain は --preset / --quality / --dpi と併用できない".into());
    }
    if o.strict {
      return Err(
        "--best / --chain は構造ツリー等を落とす候補を含むため --strict と併用できない".into(),
      );
    }
    if o.pdfa || o.subset.is_some() || o.brotli {
      return Err("--best / --chain は --pdfa / --subset / --brotli と併用できない".into());
    }
  }
  if o.via_gs && !has("pdfa") && o.subset.is_none() {
    o.pdfa = false;
  }
  if o.via_gs && (o.pdfa || o.subset.is_some()) {
    return Err("--via-gs と --pdfa / --subset は併用できない".into());
  }
  if o.via_gs && (o.flatten || o.strip_annotations || o.strip_javascript || o.strip_attachments) {
    return Err("--via-gs では注釈やJavaScriptの扱いを指定できない (gsの再蒸留に任せる)".into());
  }
  if o.aggressive && !o.inline_forms {
    return Err("--aggressive は Form 展開の指定のため --no-inline-forms とは併用できない".into());
  }
  if o.flatten && o.strip_annotations {
    return Err("--flatten と --strip-annotations は同時指定できない (焼き込むか落とすか)".into());
  }
  if !o.dpi.is_finite() || o.dpi < 0.0 {
    return Err("--dpi は0以上の数値".into());
  }
  match o.subset {
    Some(Subset::PdfA2b) => {
      o.pdfa = true;
      o.keep_metadata = true;
      if matches!(o.compat.as_deref(), Some(v) if v != "1.7") {
        return Err("pdfa-2b は PDF 1.7 が土台のため --compat は 1.7 か未指定にする".into());
      }
    }
    Some(Subset::PdfX4) => {
      if matches!(o.color, Some(ColorTarget::Gray | ColorTarget::Rgb)) {
        return Err("pdfx-4 は CMYK が前提のため --gray / --rgb とは併用できない".into());
      }
      o.color = Some(ColorTarget::Cmyk);
      o.keep_metadata = true;
      if matches!(o.compat.as_deref(), Some(v) if v != "1.6") {
        return Err("pdfx-4 は PDF 1.6 が土台のため --compat は 1.6 か未指定にする".into());
      }
    }
    Some(Subset::PdfUa1) => {
      if o.strip_structure {
        return Err(
          "pdfua-1 は構造ツリーが必須のため --strip-structure / strong とは併用できない".into(),
        );
      }
      o.keep_metadata = true;
      if matches!(o.compat.as_deref(), Some(v) if v != "1.7") {
        return Err("pdfua-1 は PDF 1.7 が土台のため --compat は 1.7 か未指定にする".into());
      }
    }
    None => {}
  }
  if o.pdfa && o.brotli {
    return Err(
      "--pdfa / pdfa-2b と --brotli は併用できない (BrotliDecodeはPDF/Aで認められない)".into(),
    );
  }
  if o.subset.is_some() && o.brotli {
    return Err("--subset と --brotli は併用できない (サブセット規格にBrotliDecodeはない)".into());
  }
  if o.brotli {
    if matches!(o.compat.as_deref(), Some(v) if v != "2.0") {
      return Err("--brotli は PDF 2.0 拡張のため --compat は 2.0 か未指定にする".into());
    }
    match o.target {
      Target::Acrobat => {
        return Err(
          "--target acrobat は BrotliDecode を読めないため --brotli と併用できない".into(),
        );
      }
      Target::PdfJs => {
        return Err(
          "--target pdfjs は BrotliDecode をまだ読めないため --brotli と併用できない".into(),
        );
      }
      Target::Pdfium => {
        return Err(
          "--target pdfium は BrotliDecode が既定で無効のため --brotli と併用できない".into(),
        );
      }
      Target::Any | Target::Sumatra => {}
    }
  }
  Ok(())
}
