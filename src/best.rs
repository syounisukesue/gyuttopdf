use crate::analyze::PredictedBest;
use crate::*;

// --best / --chain: 独立な試行を並列実行し、最小のものを採用する。
// 子プロセスの一時出力は Drop で確実に削除し、中間段の非縮小フォールバックを防ぐため
// 子には --allow-larger を渡して最終段でのみ元サイズと比較する。
type Trial = (String, std::path::PathBuf, usize);

struct TempFiles {
  paths: Vec<std::path::PathBuf>,
}

impl TempFiles {
  fn new() -> Self {
    Self { paths: Vec::new() }
  }

  fn make(&mut self, tag: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let pid = std::process::id();
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .map(|d| d.subsec_nanos())
      .unwrap_or(0);
    let p = std::env::temp_dir().join(format!("gyuttopdf-{pid}-{nanos}-{seq}-{tag}.pdf"));
    self.paths.push(p.clone());
    p
  }
}

impl Drop for TempFiles {
  fn drop(&mut self) {
    for p in &self.paths {
      let _ = std::fs::remove_file(p);
    }
  }
}

fn trial_len(path: &std::path::Path) -> usize {
  std::fs::metadata(path)
    .map(|m| m.len() as usize)
    .unwrap_or(0)
}

fn color_flag(color: Option<ColorTarget>) -> Option<&'static str> {
  match color {
    Some(ColorTarget::Gray) => Some("--gray"),
    Some(ColorTarget::Rgb) => Some("--rgb"),
    Some(ColorTarget::Cmyk) => Some("--cmyk"),
    Some(ColorTarget::Mono) => Some("--mono"),
    None => None,
  }
}

fn append_common_child_args(args: &mut Vec<std::ffi::OsString>, opts: &Opts) {
  args.push("--allow-larger".into());
  if let Some(flag) = color_flag(opts.color) {
    args.push(flag.into());
  }
  if opts.color == Some(ColorTarget::Mono) {
    if (opts.mono_threshold - 0.5).abs() > 1e-9 {
      args.push("--mono-threshold".into());
      args.push(opts.mono_threshold.to_string().into());
    }
    if opts.mono_dither {
      args.push("--mono-dither".into());
    }
  }
  if opts.subset_form_fonts {
    args.push("--subset-form-fonts".into());
  }
  if let Some(name) = &opts.password_env {
    // 子へはパスワードそのものではなく環境変数名を引き継ぐ
    args.push("--password-env".into());
    args.push(name.into());
  } else if let Some(pw) = &opts.password {
    args.push("--password".into());
    args.push(pw.into());
  }
  if opts.force {
    args.push("--force".into());
  }
}

/// 入力の大きさで同時実行数を制限する。画像メモリ予算はプロセスごとのため、
/// 大きい入力では並列数を落として合計のメモリ消費を抑える。
fn parallel_limit(total: usize) -> usize {
  if total > 32 * 1024 * 1024 {
    1
  } else if total > 8 * 1024 * 1024 {
    2
  } else {
    3
  }
}

type TrialJob<'a> = Box<dyn FnOnce() -> (usize, Option<usize>) + Send + 'a>;

fn run_parallel<T: Send>(jobs: Vec<Box<dyn FnOnce() -> T + Send + '_>>, limit: usize) -> Vec<T> {
  let mut results = Vec::new();
  let mut iter = jobs.into_iter();
  loop {
    let chunk: Vec<_> = iter.by_ref().take(limit.max(1)).collect();
    if chunk.is_empty() {
      break;
    }
    let chunk_results: Vec<T> = std::thread::scope(|scope| {
      let handles: Vec<_> = chunk.into_iter().map(|job| scope.spawn(job)).collect();
      handles
        .into_iter()
        .map(|h| h.join().unwrap_or_else(|_| panic!("trial thread panicked")))
        .collect()
    });
    results.extend(chunk_results);
  }
  results
}

fn run_child(
  exe: &std::path::Path,
  args: &[std::ffi::OsString],
  out: &std::path::Path,
) -> Option<usize> {
  let ok = std::process::Command::new(exe)
    .args(args)
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null())
    .status()
    .is_ok_and(|st| st.success());
  let len = if ok { trial_len(out) } else { 0 };
  if len == 0 {
    let _ = std::fs::remove_file(out);
    None
  } else {
    Some(len)
  }
}

pub(crate) fn run_best(
  opts: &Opts,
  output: &std::path::Path,
  total: usize,
  predicted: PredictedBest,
) -> Result<(), String> {
  // 既定では解析の予測で候補を絞る。遅い gs 2回起動を避けつつ 3 候補試し、
  // --best=all のときだけ 5 候補すべて試す。
  let want_standard = opts.best_all;
  let want_hybrid = opts.best_all || predicted != PredictedBest::StrongThenGs;
  let want_rev = opts.best_all || predicted == PredictedBest::StrongThenGs;
  if !opts.best_all {
    println!(
      "解析の予測: {} (候補を絞って試行する。--best=all で5候補すべて)",
      predicted.label()
    );
  }
  let exe = std::env::current_exe().map_err(|e| format!("自分自身を起動できない: {e}"))?;
  let mut temps = TempFiles::new();
  let (std_out, strong_out, gs_out) = (
    temps.make("standard"),
    temps.make("strong"),
    temps.make("gs"),
  );
  let (hybrid_out, rev_out) = (temps.make("gs-strong"), temps.make("strong-gs"));

  let preset_args = |preset: &str, input: &std::path::Path, out: &std::path::Path| {
    let mut a: Vec<std::ffi::OsString> = vec![
      "--preset".into(),
      preset.into(),
      input.as_os_str().into(),
      "-o".into(),
      out.as_os_str().into(),
    ];
    append_common_child_args(&mut a, opts);
    a
  };
  let gs_args = |input: &std::path::Path, out: &std::path::Path| {
    let mut a: Vec<std::ffi::OsString> = vec![
      "--via-gs".into(),
      input.as_os_str().into(),
      "-o".into(),
      out.as_os_str().into(),
    ];
    if let Some(gs) = &opts.gs_path {
      a.push("--gs-path".into());
      a.push(gs.as_os_str().into());
    }
    append_common_child_args(&mut a, opts);
    a
  };

  // 第1段: standard / strong / gs は独立なので並列に回す。同時実行数は入力サイズで制限する。
  let limit = parallel_limit(total);
  // 試さない候補はジョブに入れない。並列数の枠を空ジョブで消費しないため
  let mut jobs: Vec<TrialJob<'_>> = Vec::new();
  if want_standard {
    jobs.push(Box::new(|| {
      (0, run_child(&exe, &preset_args("standard", &opts.input, &std_out), &std_out))
    }));
  }
  jobs.push(Box::new(|| {
    (1, run_child(&exe, &preset_args("strong", &opts.input, &strong_out), &strong_out))
  }));
  if opts.color != Some(ColorTarget::Mono) {
    jobs.push(Box::new(|| (2, run_child(&exe, &gs_args(&opts.input, &gs_out), &gs_out))));
  }
  let mut stage1: [Option<usize>; 3] = [None, None, None];
  for (idx, len) in run_parallel(jobs, limit) {
    stage1[idx] = len;
  }
  let (std_len, strong_len, gs_len) = (stage1[0], stage1[1], stage1[2]);

  let color_note = color_flag(opts.color)
    .map(|f| format!(" {f}"))
    .unwrap_or_default();
  let mut results: Vec<Trial> = Vec::new();
  for (label, out, len) in [
    (format!("--preset standard{color_note}"), std_out, std_len),
    (
      format!("--preset strong{color_note}"),
      strong_out.clone(),
      strong_len,
    ),
    (format!("--via-gs{color_note}"), gs_out.clone(), gs_len),
  ] {
    if let Some(len) = len {
      results.push((label, out, len));
    }
  }
  if gs_len.is_none() {
    println!("gs試行はスキップした (gs が見つからないか失敗した)");
  }

  // 第2段: 両順序の組み合わせも独立なので並列に回す。
  let jobs: Vec<Box<dyn FnOnce() -> Option<usize> + Send + '_>> = vec![
    Box::new(|| {
      want_hybrid
        .then(|| {
          gs_len.and_then(|_| {
            run_child(&exe, &preset_args("strong", &gs_out, &hybrid_out), &hybrid_out)
          })
        })
        .flatten()
    }),
    Box::new(|| {
      want_rev
        .then(|| strong_len.and_then(|_| run_child(&exe, &gs_args(&strong_out, &rev_out), &rev_out)))
        .flatten()
    }),
  ];
  let stage2 = run_parallel(jobs, limit);
  let (hybrid_len, rev_len) = (stage2[0], stage2[1]);
  for (label, out, len) in [
    (
      format!("--chain gs,strong{color_note}"),
      hybrid_out,
      hybrid_len,
    ),
    (format!("--chain strong,gs{color_note}"), rev_out, rev_len),
  ] {
    if let Some(len) = len {
      results.push((label, out, len));
    }
  }
  if results.is_empty() {
    return Err("どの試行も成功しなかった".into());
  }

  println!("試行結果 (入力 {total} bytes):");
  for (label, _, len) in &results {
    println!(
      "  gyuttopdf {label}: {len} bytes ({:.1}%削減)",
      (1.0 - *len as f64 / total.max(1) as f64) * 100.0
    );
  }
  let (label, path, len) = results
    .iter()
    .min_by_key(|(_, _, len)| *len)
    .expect("results is not empty")
    .clone();
  if len >= total && !opts.allow_larger {
    let bytes = std::fs::read(&opts.input)
      .map_err(|e| format!("{} を読めない: {e}", opts.input.display()))?;
    write_atomic(output, &bytes)?;
    println!("  縮まなかったため入力をそのまま書いた (--allow-larger で強制可)");
  } else {
    let bytes = std::fs::read(&path).map_err(|e| format!("試行結果を読めない: {e}"))?;
    write_atomic(output, &bytes)?;
    println!(
      "  採用: gyuttopdf {label} ({len} bytes) -> {}",
      output.display()
    );
    if label.contains("via-gs") || label.contains("gs,") || label.contains(",gs") {
      println!("  警告: gs の再蒸留を含むため構造ツリー・レイヤー・注釈の一部は失われる");
    } else if label.contains("strong") {
      println!("  警告: strong は構造ツリーとヒンティングを落とす");
    }
  }
  Ok(())
}

// --chain gs,strong / strong,gs: 組み合わせ圧縮を単独で実行する。
pub(crate) fn run_chain(opts: &Opts, output: &std::path::Path, total: usize) -> Result<(), String> {
  let exe = std::env::current_exe().map_err(|e| format!("自分自身を起動できない: {e}"))?;
  let chain = opts.chain.as_deref().unwrap_or_default();
  let stages: Vec<&str> = chain.split(',').collect();
  let mut temps = TempFiles::new();
  let mut current = opts.input.clone();
  for (i, stage) in stages.iter().enumerate() {
    let out = temps.make(&format!("chain-{i}"));
    let mut args: Vec<std::ffi::OsString> = Vec::new();
    match *stage {
      "gs" => {
        args.push("--via-gs".into());
        if let Some(gs) = &opts.gs_path {
          args.push("--gs-path".into());
          args.push(gs.as_os_str().into());
        }
      }
      preset => {
        args.push("--preset".into());
        args.push(preset.into());
      }
    }
    append_common_child_args(&mut args, opts);
    args.push(current.as_os_str().into());
    args.push("-o".into());
    args.push(out.as_os_str().into());
    let len =
      run_child(&exe, &args, &out).ok_or_else(|| format!("組み合わせの段 {stage} が失敗した"))?;
    println!("  段{}: {stage} -> {len} bytes", i + 1);
    current = out;
  }
  let bytes = std::fs::read(&current).map_err(|e| format!("結果を読めない: {e}"))?;
  if bytes.len() >= total && !opts.allow_larger {
    let input = std::fs::read(&opts.input)
      .map_err(|e| format!("{} を読めない: {e}", opts.input.display()))?;
    write_atomic(output, &input)?;
    println!("縮まなかったため入力をそのまま書いた (--allow-larger で強制可)");
  } else {
    write_atomic(output, &bytes)?;
    println!(
      "{} -> {}: {} -> {} bytes ({:.1}%削減)",
      opts.input.display(),
      output.display(),
      total,
      bytes.len(),
      (1.0 - bytes.len() as f64 / total.max(1) as f64) * 100.0
    );
  }
  if stages.contains(&"gs") {
    println!("  警告: gs の再蒸留を含むため構造ツリー・レイヤー・注釈の一部は失われる");
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn parallel_limit_scales_with_input_size() {
    assert_eq!(parallel_limit(1024), 3);
    assert_eq!(parallel_limit(16 * 1024 * 1024), 2);
    assert_eq!(parallel_limit(64 * 1024 * 1024), 1);
  }

  #[test]
  fn temp_files_cleaned_on_drop() {
    let path = {
      let mut temps = TempFiles::new();
      let p = temps.make("unit");
      std::fs::write(&p, b"dummy").unwrap();
      assert!(p.exists());
      p
    };
    assert!(!path.exists());
  }
}
