// CLI message catalog. Each entry is (id, Japanese, English); placeholders are
// positional ({0}, {1}, ...) so translations may reorder arguments. The
// default language is English. --lang and GYUTTOPDF_LANG are the only inputs;
// the system locale is never consulted. JSON keys and values never pass
// through this catalog, so they do not change with the language.

use std::sync::atomic::{AtomicU8, Ordering};

mod cat_analyze;
mod cat_best;
mod cat_cff;
mod cat_cleanup;
mod cat_cli;
mod cat_content;
mod cat_convert;
mod cat_fonts;
mod cat_gray;
mod cat_guard;
mod cat_images;
mod cat_main;
mod cat_misc;
mod cat_prune;

const CATALOGS: &[&[(&str, &str, &str)]] = &[
  cat_cli::ENTRIES,
  cat_main::ENTRIES,
  cat_analyze::ENTRIES,
  cat_best::ENTRIES,
  cat_convert::ENTRIES,
  cat_guard::ENTRIES,
  cat_prune::ENTRIES,
  cat_cleanup::ENTRIES,
  cat_fonts::ENTRIES,
  cat_cff::ENTRIES,
  cat_images::ENTRIES,
  cat_gray::ENTRIES,
  cat_content::ENTRIES,
  cat_misc::ENTRIES,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Lang {
  En,
  Ja,
}

static LANG: AtomicU8 = AtomicU8::new(0); // 0 = English (default), 1 = Japanese

pub(crate) fn lang() -> Lang {
  if LANG.load(Ordering::Relaxed) == 1 {
    Lang::Ja
  } else {
    Lang::En
  }
}

pub(crate) fn set_lang(l: Lang) {
  LANG.store(if l == Lang::Ja { 1 } else { 0 }, Ordering::Relaxed);
}

pub(crate) fn lang_code() -> &'static str {
  match lang() {
    Lang::En => "en",
    Lang::Ja => "ja",
  }
}

/// Accepts en/ja, optionally with a region suffix such as en-US or ja-JP.
pub(crate) fn parse_lang(v: &str) -> Option<Lang> {
  let lower = v.trim().to_ascii_lowercase();
  let head = lower.split(['-', '_']).next().unwrap_or("");
  match head {
    "en" => Some(Lang::En),
    "ja" => Some(Lang::Ja),
    _ => None,
  }
}

fn lookup(id: &str) -> Option<&'static (&'static str, &'static str, &'static str)> {
  CATALOGS.iter().flat_map(|c| c.iter()).find(|e| e.0 == id)
}

/// Message text in the current language. An unknown id is returned as-is so a
/// missing entry is visible instead of silently empty.
pub(crate) fn text(id: &str) -> &'static str {
  match lookup(id) {
    Some(e) => match lang() {
      Lang::En => e.2,
      Lang::Ja => e.1,
    },
    None => {
      debug_assert!(false, "unknown message id: {id}");
      // Leak is avoided by returning a static marker; the id itself is
      // appended by msg() callers only through placeholders, so keep this
      // simple and obvious in output.
      "<unknown message>"
    }
  }
}

/// Formatted message; {0}, {1}, ... are replaced by the given arguments.
pub(crate) fn format_msg(id: &str, args: &[String]) -> String {
  let mut out = text(id).to_string();
  for (i, a) in args.iter().enumerate() {
    out = out.replace(&format!("{{{i}}}"), a);
  }
  out
}

/// True when `s` contains the message in either language. Used where a
/// warning produced earlier must be recognized after the fact.
pub(crate) fn contains_msg(s: &str, id: &str) -> bool {
  match lookup(id) {
    Some(e) => s.contains(e.1) || s.contains(e.2),
    None => false,
  }
}

/// msg!("id") or msg!("id", arg0, arg1) -> String in the current language.
#[macro_export]
macro_rules! msg {
  ($id:expr) => {
    $crate::i18n::text($id).to_string()
  };
  ($id:expr, $($arg:expr),+ $(,)?) => {
    $crate::i18n::format_msg($id, &[$(format!("{}", $arg)),+])
  };
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn parse_lang_accepts_region_suffix() {
    assert_eq!(parse_lang("en"), Some(Lang::En));
    assert_eq!(parse_lang("en-US"), Some(Lang::En));
    assert_eq!(parse_lang("ja"), Some(Lang::Ja));
    assert_eq!(parse_lang("ja_JP"), Some(Lang::Ja));
    assert_eq!(parse_lang("fr"), None);
    assert_eq!(parse_lang(""), None);
  }

  #[test]
  fn catalog_ids_are_unique_and_complete() {
    let mut seen = std::collections::HashSet::new();
    for e in CATALOGS.iter().flat_map(|c| c.iter()) {
      assert!(seen.insert(e.0), "duplicate message id: {}", e.0);
      assert!(!e.1.is_empty(), "empty Japanese text: {}", e.0);
      assert!(!e.2.is_empty(), "empty English text: {}", e.0);
      // Placeholder sets must match between languages; a translation that
      // drops or adds one would break formatting.
      let ph = |s: &str| {
        let mut v: Vec<String> = Vec::new();
        let mut rest = s;
        while let Some(i) = rest.find('{') {
          rest = &rest[i..];
          if let Some(j) = rest.find('}') {
            v.push(rest[..=j].to_string());
            rest = &rest[j + 1..];
          } else {
            break;
          }
        }
        v.sort();
        v
      };
      assert_eq!(ph(e.1), ph(e.2), "placeholder mismatch: {}", e.0);
    }
  }
}

