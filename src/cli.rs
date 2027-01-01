use crate::*;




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
    _ => return Err(crate::msg!("cli.preset_invalid")),
  }
  Ok(())
}

pub(crate) fn default_opts() -> Opts {
  Opts {
    input: PathBuf::new(),
    output: None,
    quality: 80,
    dpi: 150.0,
    fonts: true,
    subset_form_fonts: false,
    images: true,
    content: true,
    keep_metadata: false,
    strip_structure: false,
    strip_hinting: false,
    color: None,
    mono_threshold: 0.5,
    mono_dither: false,
    strip_annotations: false,
    strip_javascript: false,
    strip_attachments: false,
    flatten: false,
    linearize: false,
    pdfa: false,
    compat: None,
    sampling: Sampling::S420,
    brotli: false,
    zopfli: false,
    inline_forms: true,
    aggressive: false,
    via_gs: false,
    analyze: false,
    json: false,
    best: false,
    best_all: false,
    chain: None,
    preset: "standard".into(),
    gs_path: None,
    target: Target::Any,
    subset: None,
    strict: false,
    allow_larger: false,
    password: None,
    password_env: None,
    force: false,
    lang: None,
  }
}

pub(crate) fn parse_args() -> Result<Opts, String> {
  parse_from(std::env::args().skip(1).collect())
}

pub(crate) fn parse_from(argv: Vec<String>) -> Result<Opts, String> {
  let env_lang = std::env::var("GYUTTOPDF_LANG").ok();
  parse_from_with_env(argv, env_lang.as_deref())
}

// Decide the display language before anything else so that help and errors
// use it. Priority is --lang, then GYUTTOPDF_LANG, then English; the system
// locale is never consulted. An invalid value is an English error because no
// language has been adopted yet.
fn resolve_lang(
  argv: &[String],
  env_lang: Option<&str>,
) -> Result<crate::i18n::Lang, String> {
  let mut chosen: Option<String> = None;
  let mut i = 0;
  while i < argv.len() {
    match argv[i].as_str() {
      "--lang" => {
        let v = argv.get(i + 1).ok_or("--lang requires an argument")?;
        if crate::i18n::parse_lang(v).is_none() {
          return Err(format!("--lang must be en or ja: {v}"));
        }
        chosen = Some(v.clone());
        i += 1;
      }
      s if s.starts_with("--lang=") => {
        let v = &s["--lang=".len()..];
        if crate::i18n::parse_lang(v).is_none() {
          return Err(format!("--lang must be en or ja: {v}"));
        }
        chosen = Some(v.to_string());
      }
      // Skip the value of an option that takes an argument so a value that
      // happens to look like --lang is not mistaken for the option.
      "-o" | "--output" | "--quality" | "--dpi" | "--preset" | "--sampling" | "--compat"
      | "--mono-threshold" | "--target" | "--subset" | "--chain" | "--gs-path"
      | "--password" | "--password-env" => {
        i += 1;
      }
      _ => {}
    }
    i += 1;
  }
  if let Some(v) = chosen {
    return Ok(crate::i18n::parse_lang(&v).expect("validated above"));
  }
  if let Some(v) = env_lang {
    return crate::i18n::parse_lang(v)
      .ok_or_else(|| format!("GYUTTOPDF_LANG must be en or ja: {v}"));
  }
  Ok(crate::i18n::Lang::En)
}

fn parse_from_with_env(argv: Vec<String>, env_lang: Option<&str>) -> Result<Opts, String> {
  let lang = resolve_lang(&argv, env_lang)?;
  crate::i18n::set_lang(lang);
  let mut o = default_opts();
  o.lang = Some(crate::i18n::lang_code().to_string());
  // Apply the preset first so individual options can override it.
  let mut i = 0;
  while i < argv.len() {
    if argv[i] == "--preset" {
      apply_preset(&mut o, argv.get(i + 1).ok_or_else(|| crate::msg!("cli.missing_arg", "--preset"))?)?;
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
        print!("{}", crate::msg!("cli.usage"));
        std::process::exit(0);
      }
      "-V" | "--version" => {
        println!("gyuttopdf {}", env!("CARGO_PKG_VERSION"));
        std::process::exit(0);
      }
      "-o" | "--output" => {
        o.output = Some(PathBuf::from(args.next().ok_or_else(|| crate::msg!("cli.missing_arg", "-o"))?));
      }
      "--quality" => {
        seen.push("quality");
        o.quality = args
          .next()
          .ok_or_else(|| crate::msg!("cli.missing_arg", "--quality"))?
          .parse()
          .map_err(|_| crate::msg!("cli.quality_invalid"))?;
        if !(1..=100).contains(&o.quality) {
          return Err(crate::msg!("cli.quality_invalid"));
        }
      }
      "--dpi" => {
        seen.push("dpi");
        o.dpi = args
          .next()
          .ok_or_else(|| crate::msg!("cli.missing_arg", "--dpi"))?
          .parse()
          .map_err(|_| crate::msg!("cli.dpi_number"))?;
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
          _ => return Err(crate::msg!("cli.sampling_invalid")),
        };
      }
      "--compat" => {
        let v = args.next().ok_or_else(|| crate::msg!("cli.missing_arg", "--compat"))?;
        if !matches!(v.as_str(), "1.4" | "1.5" | "1.6" | "1.7" | "2.0") {
          return Err(crate::msg!("cli.compat_invalid"));
        }
        o.compat = Some(v);
      }
      "--no-fonts" => o.fonts = false,
      "--subset-form-fonts" => o.subset_form_fonts = true,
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
      "--mono" => {
        seen.push("mono");
        o.color = Some(ColorTarget::Mono);
      }
      "--mono-threshold" => {
        seen.push("mono-threshold");
        o.mono_threshold = args
          .next()
          .ok_or_else(|| crate::msg!("cli.missing_arg", "--mono-threshold"))?
          .parse()
          .map_err(|_| crate::msg!("cli.mono_threshold_invalid"))?;
      }
      "--mono-dither" => {
        seen.push("mono-dither");
        o.mono_dither = true;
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
      "--zopfli" => {
        seen.push("zopfli");
        o.zopfli = true;
      }
      "--no-zopfli" => {
        seen.push("no-zopfli");
        o.zopfli = false;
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
          _ => return Err(crate::msg!("cli.target_invalid")),
        };
      }
      "--subset" => {
        o.subset = Some(match args.next().as_deref() {
          Some("pdfa-2b") => Subset::PdfA2b,
          Some("pdfx-4") => Subset::PdfX4,
          Some("pdfua-1") => Subset::PdfUa1,
          _ => return Err(crate::msg!("cli.subset_invalid")),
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
      "--json" => o.json = true,
      "--best" => o.best = true,
      "--best=all" => {
        o.best = true;
        o.best_all = true;
      }
      "--chain" => {
        o.chain = Some(args.next().ok_or_else(|| crate::msg!("cli.missing_arg", "--chain"))?);
      }
      "--gs-path" => {
        o.gs_path = Some(PathBuf::from(args.next().ok_or_else(|| crate::msg!("cli.missing_arg", "--gs-path"))?));
      }
      "--strict" => o.strict = true,
      "--allow-larger" => o.allow_larger = true,
      "--password" => {
        seen.push("password");
        o.password = Some(args.next().ok_or_else(|| crate::msg!("cli.missing_arg", "--password"))?);
      }
      "--password-env" => {
        seen.push("password-env");
        o.password_env = Some(args.next().ok_or_else(|| crate::msg!("cli.missing_arg", "--password-env"))?);
      }
      "--force" => o.force = true,
      // Already resolved in the pre-scan; just consume the value.
      "--lang" => {
        args.next();
      }
      s if s.starts_with("--lang=") => {}
      s if s.starts_with('-') && s != "-" => {
        return Err(crate::msg!("cli.unknown_option", s))
      }
      s => positional.push(s.to_string()),
    }
  }
  crate::cli_validate::validate(&mut o, &seen)?;
  if positional.len() != 1 {
    return Err(format!("{}\n{}", crate::msg!("cli.input_required"), crate::msg!("cli.usage")));
  }
  o.input = PathBuf::from(&positional[0]);
  Ok(o)
}

#[cfg(test)]
mod tests {
  use super::*;

  fn parse(argv: &[&str], env_lang: Option<&str>) -> Result<Opts, String> {
    parse_from_with_env(argv.iter().map(|s| s.to_string()).collect(), env_lang)
  }

  #[test]
  fn lang_defaults_to_english_and_env_is_next() {
    assert_eq!(parse(&["in.pdf"], None).unwrap().lang.as_deref(), Some("en"));
    assert_eq!(
      parse(&["in.pdf"], Some("ja")).unwrap().lang.as_deref(),
      Some("ja")
    );
    assert_eq!(
      parse(&["in.pdf"], Some("en-US")).unwrap().lang.as_deref(),
      Some("en")
    );
  }

  #[test]
  fn lang_option_wins_over_env() {
    assert_eq!(
      parse(&["--lang", "en", "in.pdf"], Some("ja"))
        .unwrap()
        .lang
        .as_deref(),
      Some("en")
    );
    assert_eq!(
      parse(&["--lang=ja-JP", "in.pdf"], Some("en"))
        .unwrap()
        .lang
        .as_deref(),
      Some("ja")
    );
    assert_eq!(
      parse(&["--lang", "en-US", "in.pdf"], None)
        .unwrap()
        .lang
        .as_deref(),
      Some("en")
    );
  }

  #[test]
  fn lang_invalid_value_is_an_english_error() {
    assert_eq!(
      parse(&["--lang", "fr", "in.pdf"], None).unwrap_err(),
      "--lang must be en or ja: fr"
    );
    assert_eq!(
      parse(&["--lang=fr", "in.pdf"], None).unwrap_err(),
      "--lang must be en or ja: fr"
    );
    assert_eq!(
      parse(&["in.pdf"], Some("fr")).unwrap_err(),
      "GYUTTOPDF_LANG must be en or ja: fr"
    );
    assert_eq!(
      parse(&["in.pdf", "--lang"], None).unwrap_err(),
      "--lang requires an argument"
    );
  }

  #[test]
  fn lang_switches_error_language() {
    // The current language is process-global and tests run in parallel, so
    // another test may flip it mid-parse; retry until this parse wins.
    let error_contains = |argv: &[&str], needle: &str| {
      (0..50).any(|_| parse(argv, None).unwrap_err().contains(needle))
    };
    assert!(error_contains(
      &["--lang", "ja", "--bogus", "in.pdf"],
      "不明なオプション"
    ));
    assert!(error_contains(
      &["--lang", "en", "--bogus", "in.pdf"],
      "unknown option"
    ));
  }
}
