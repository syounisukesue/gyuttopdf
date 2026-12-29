// CFF (Type1C) の構築と Type2 CharString への変換。
// CFF仕様 (Adobe Technical Note #5176 / #5177) から自前で書いた。
// サブルーチンはインライン化済みのため Local Subrs は持たない。
use crate::cffread::encode_index;
use crate::type1::*;
/// Private DICT のエントリ列 (演算子, オペランド)。
/// 配列値は差分符号化済みで入れる。
#[derive(Default, Clone)]
pub(crate) struct PrivateDict(pub(crate) Vec<(Vec<u8>, Vec<f64>)>);
pub(crate) fn private_op(name: &str) -> Option<(&'static [u8], bool)> {
  Some(match name {
    "/BlueValues" => (&[6], true),
    "/OtherBlues" => (&[7], true),
    "/FamilyBlues" => (&[8], true),
    "/FamilyOtherBlues" => (&[9], true),
    "/StemSnapH" => (&[12, 12], true),
    "/StemSnapV" => (&[12, 13], true),
    "/StdHW" => (&[10], true),
    "/StdVW" => (&[11], true),
    "/BlueScale" => (&[12, 9], false),
    "/BlueShift" => (&[12, 10], false),
    "/BlueFuzz" => (&[12, 11], false),
    "/LanguageGroup" => (&[12, 17], false),
    "/ExpansionFactor" => (&[12, 18], false),
    _ => return None,
  })
}
/// CFF に入れる1グリフ (名前, コード, 幅, 幅を除いた CharString)。
/// glyphs[0] は .notdef でコードなし。
pub(crate) type CffGlyph = (String, Option<u8>, f64, Vec<u8>);
/// (名前, FontBBox, FontMatrix, Private, グリフ列)
pub(crate) type CffFont = (String, [f64; 4], [f64; 6], PrivateDict, Vec<CffGlyph>);
pub(crate) fn encode_t2_number(out: &mut Vec<u8>, v: f64) {
  if v == v.trunc() && v.abs() < 32768.0 {
    let n = v as i32;
    match n {
      -107..=107 => out.push((n + 139) as u8),
      108..=1131 => out.extend([247 + ((n - 108) / 256) as u8, ((n - 108) % 256) as u8]),
      -1131..=-108 => out.extend([251 + ((-n - 108) / 256) as u8, ((-n - 108) % 256) as u8]),
      _ => out.extend([28].into_iter().chain((n as i16).to_be_bytes())),
    }
  } else {
    // 16.16 固定小数点
    out.extend(
      [255]
        .into_iter()
        .chain(((v * 65536.0).round() as i32).to_be_bytes()),
    );
  }
}
fn encode_dict_number(out: &mut Vec<u8>, v: f64) {
  if v == v.trunc() && v.abs() < 32768.0 {
    encode_t2_number(out, v);
    return;
  }
  // 実数 (30 + ニブル列)
  out.push(30);
  let nibbles: Vec<u8> = format!("{v}")
    .bytes()
    .map(|c| match c {
      b'.' => 0xa,
      b'-' => 0xe,
      _ => c - b'0',
    })
    .chain([0xf])
    .collect();
  for pair in nibbles.chunks(2) {
    out.push(pair[0] * 16 + pair.get(1).copied().unwrap_or(0xf));
  }
}
pub(crate) fn build_cff(font: &CffFont) -> Vec<u8> {
  // 幅: 最頻値を defaultWidthX = nominalWidthX にし、違うグリフだけ
  // 差分を CharString 先頭に置く。
  let nominal = font
    .4
    .iter()
    .max_by_key(|g| font.4.iter().filter(|h| h.2 == g.2).count())
    .map_or(0.0, |g| g.2);
  let charstrings: Vec<Vec<u8>> = font
    .4
    .iter()
    .map(|g| {
      let mut cs = Vec::new();
      if g.2 != nominal {
        encode_t2_number(&mut cs, g.2 - nominal);
      }
      cs.extend_from_slice(&g.3);
      cs
    })
    .collect();
  // グリフ名は標準文字列かどうかによらず String INDEX へ入れる。
  // charset の SID が指す文字列が同じなら名前解決は変わらない。
  let mut strings: Vec<&[u8]> = Vec::new();
  let mut charset = vec![0u8]; // 形式0
  for g in &font.4[1..] {
    let idx = strings
      .iter()
      .position(|s| *s == g.0.as_bytes())
      .unwrap_or_else(|| {
        strings.push(g.0.as_bytes());
        strings.len() - 1
      });
    charset.extend_from_slice(&(391 + idx as u16).to_be_bytes());
  }
  // Encoding 形式0: GID 1.. の順にコード列
  let mut encoding = vec![0u8, (font.4.len() - 1) as u8];
  encoding.extend(font.4[1..].iter().map(|g| g.1.unwrap_or(0)));
  let name_index = encode_index(&[font.0.as_bytes()]);
  let string_index = encode_index(&strings);
  let global_subr_index = encode_index::<&[u8]>(&[]);
  let cs_refs: Vec<&[u8]> = charstrings.iter().map(|c| c.as_slice()).collect();
  let charstrings_index = encode_index(&cs_refs);
  let mut private = Vec::new();
  for (op, values) in &font.3.0 {
    for v in values {
      encode_dict_number(&mut private, *v);
    }
    private.extend_from_slice(op);
  }
  if nominal != 0.0 {
    // defaultWidthX と nominalWidthX は同じ値にする
    for op in [20u8, 21] {
      encode_dict_number(&mut private, nominal);
      private.push(op);
    }
  }
  // Top DICT はオフセットを固定長で書くので、長さは値によらない。
  let top_dict = |charset_off: i32, encoding_off: i32, cs_off: i32, private_off: i32| {
    let mut d = Vec::new();
    for v in font.1 {
      encode_dict_number(&mut d, v);
    }
    d.push(5); // FontBBox
    if font.2 != [0.001, 0.0, 0.0, 0.001, 0.0, 0.0] {
      for v in font.2 {
        encode_dict_number(&mut d, v);
      }
      d.extend_from_slice(&[12, 7]); // FontMatrix
    }
    for (off, op) in [(charset_off, 15u8), (encoding_off, 16), (cs_off, 17)] {
      d.push(29);
      d.extend_from_slice(&off.to_be_bytes());
      d.push(op);
    }
    for v in [private.len() as i32, private_off] {
      d.push(29);
      d.extend_from_slice(&v.to_be_bytes());
    }
    d.push(18); // Private
    d
  };
  let charset_off = 4
    + name_index.len()
    + encode_index(&[&top_dict(0, 0, 0, 0)]).len()
    + string_index.len()
    + global_subr_index.len();
  let encoding_off = charset_off + charset.len();
  let cs_off = encoding_off + encoding.len();
  let private_off = cs_off + charstrings_index.len();
  let top = top_dict(
    charset_off as i32,
    encoding_off as i32,
    cs_off as i32,
    private_off as i32,
  );
  // Header (major, minor, hdrSize, offSize) から Private DICT まで連結する
  let parts: [&[u8]; 9] = [
    &[1, 0, 4, 1],
    &name_index,
    &encode_index(&[&top]),
    &string_index,
    &global_subr_index,
    &charset,
    &encoding,
    &charstrings_index,
    &private,
  ];
  parts.concat()
}
/// 変換済みグリフ (幅, sbx, CharString, seac の部品名)。
pub(crate) type InterpretedGlyph = (f64, f64, Vec<u8>, Vec<String>);
type FlexState = ((f64, f64), Vec<(f64, f64)>);
#[derive(Default)]
struct Interp<'a> {
  font: Option<&'a Type1Font>,
  stack: Vec<f64>,
  results: Vec<f64>,
  body: Vec<u8>,
  stems: StemHints,
  path_started: bool,
  width: f64,
  sbx: f64,
  cur: (f64, f64),
  flex: Option<FlexState>,
  seac_names: Vec<String>,
  seac_done: bool,
  ended: bool,
  depth: usize,
}
pub(crate) fn interpret_glyph(font: &Type1Font, name: &str) -> Res<InterpretedGlyph> {
  interpret_depth(font, name, 0)
}
fn interpret_depth(font: &Type1Font, name: &str, depth: usize) -> Res<InterpretedGlyph> {
  if depth > 2 {
    return Err("seac の入れ子が深すぎる".into());
  }
  let cs = font
    .charstrings
    .get(name)
    .ok_or_else(|| format!("グリフ {name} がない"))?;
  let mut it = Interp {
    font: Some(font),
    depth,
    ..Default::default()
  };
  it.run(cs, 0)?;
  Ok((
    it.width,
    it.sbx,
    it.stems.emit(&it.body),
    it.seac_names.clone(),
  ))
}
impl Interp<'_> {
  fn pop(&mut self) -> Res<f64> {
    self.stack.pop().ok_or_else(|| "スタック不足".into())
  }
  fn pop_n<const N: usize>(&mut self) -> Res<[f64; N]> {
    if self.stack.len() < N {
      return Err("スタック不足".into());
    }
    Ok(
      self
        .stack
        .split_off(self.stack.len() - N)
        .try_into()
        .unwrap(),
    )
  }
  fn push_op(&mut self, operands: &[f64], op: &[u8]) {
    for v in operands {
      encode_t2_number(&mut self.body, *v);
    }
    self.body.extend_from_slice(op);
  }
  fn ensure_moveto(&mut self) {
    if !self.path_started {
      self.path_started = true;
      self.push_op(&[self.sbx, 0.0], &[21]);
      self.cur = (self.sbx, 0.0);
    }
  }
  fn run(&mut self, cs: &[u8], depth: usize) -> Res<()> {
    if depth > 16 {
      return Err("callsubr の入れ子が深すぎる".into());
    }
    let mut i = 0;
    while i < cs.len() && !self.ended {
      let b = cs[i];
      i += 1;
      match b {
        32..=246 => self.stack.push(b as f64 - 139.0),
        247..=254 => {
          let n = *cs.get(i).ok_or("CharStringが切れている")? as f64;
          i += 1;
          let (m, sign) = if b <= 250 {
            (b as f64 - 247.0, 1.0)
          } else {
            (251.0 - b as f64, -1.0)
          };
          self.stack.push(m * 256.0 + sign * (n + 108.0));
        }
        255 => {
          let bytes = cs.get(i..i + 4).ok_or("CharStringが切れている")?;
          self
            .stack
            .push(i32::from_be_bytes(bytes.try_into().unwrap()) as f64);
          i += 4;
        }
        12 => {
          let esc = *cs.get(i).ok_or("CharStringが切れている")?;
          i += 1;
          if self.escape_op(esc)? {
            return Ok(());
          }
        }
        _ => {
          if self.op(b, depth)? {
            return Ok(());
          }
        }
      }
    }
    Ok(())
  }
  fn op(&mut self, op: u8, depth: usize) -> Res<bool> {
    match op {
      1 | 3 => {
        let [pos, w] = self.pop_n()?;
        self.stems.add(
          op == 1,
          if op == 1 { pos } else { pos + self.sbx },
          w,
          self.path_started,
        );
      }
      4 | 21 | 22 => {
        let (dx, dy) = match op {
          21 => {
            let [dx, dy] = self.pop_n()?;
            (dx, dy)
          }
          22 => (self.pop()?, 0.0),
          _ => (0.0, self.pop()?),
        };
        // flex 中の moveto は点の記録用で、出力しない
        if self.flex.is_none() {
          if !self.path_started {
            self.path_started = true;
            self.push_op(&[dx + self.sbx, dy], &[21]);
          } else {
            match op {
              21 => self.push_op(&[dx, dy], &[21]),
              22 => self.push_op(&[dx], &[22]),
              _ => self.push_op(&[dy], &[4]),
            }
          }
        }
        self.cur.0 += dx;
        self.cur.1 += dy;
      }
      5..=8 | 30 | 31 => self.path_op(op)?,
      9 => {} // closepath は暗黙に閉じる
      10 => {
        let idx = self.pop()? as usize;
        let font = self.font.unwrap();
        let subr = font
          .subrs
          .get(idx)
          .ok_or_else(|| format!("Subrs {idx} がない"))?
          .clone();
        self.run(&subr, depth + 1)?;
      }
      11 => return Ok(true),
      13 => {
        let [sbx, width] = self.pop_n()?;
        (self.sbx, self.width, self.cur) = (sbx, width, (sbx, 0.0));
      }
      14 => {
        if !self.seac_done {
          self.push_op(&[], &[14]);
        }
        self.ended = true;
        return Ok(true);
      }
      _ => return Err(format!("未対応の CharString 演算子 {op}")),
    }
    Ok(false)
  }
  fn escape_op(&mut self, esc: u8) -> Res<bool> {
    match esc {
      0 => {} // dotsection は落とす
      1 | 2 => {
        let a: [f64; 6] = self.pop_n()?;
        for pair in a.chunks(2) {
          let pos = pair[0] + if esc == 1 { self.sbx } else { 0.0 };
          self.stems.add(esc == 2, pos, pair[1], self.path_started);
        }
      }
      6 => {
        // seac → Type2 の endchar 4引数形式
        let [_asb, adx, ady, bchar, achar] = self.pop_n()?;
        let (bchar, achar) = (bchar as u8, achar as u8);
        let base = crate::glyph_names::standard_name(bchar).to_string();
        let accent = crate::glyph_names::standard_name(achar).to_string();
        let base_sbx = interpret_depth(self.font.unwrap(), &base, self.depth + 1)
          .map(|g| g.1)
          .unwrap_or(self.sbx);
        self.seac_names = vec![base, accent];
        let operands = [adx + self.sbx - base_sbx, ady, bchar as f64, achar as f64];
        self.push_op(&operands, &[14]);
        self.seac_done = true;
      }
      7 => {
        let [sbx, sby, width, wy] = self.pop_n()?;
        if sby != 0.0 || wy != 0.0 {
          return Err("縦書き sbw は未対応".into());
        }
        (self.sbx, self.width, self.cur) = (sbx, width, (sbx, 0.0));
      }
      12 => {
        let b = self.pop()?;
        let a = self.pop()?;
        if b == 0.0 {
          return Err("div by zero".into());
        }
        self.stack.push(a / b);
      }
      16 => self.call_other_subr()?,
      17 => {
        let v = self.results.pop().ok_or("pop する値がない")?;
        self.stack.push(v);
      }
      33 => {
        let [x, y] = self.pop_n()?;
        if (x, y) != self.cur {
          self.ensure_moveto();
          self.push_op(&[x - self.cur.0, y - self.cur.1], &[21]);
          self.cur = (x, y);
        }
      }
      _ => return Err(format!("未対応の CharString 拡張演算子 12 {esc}")),
    }
    Ok(false)
  }
  fn path_op(&mut self, op: u8) -> Res<()> {
    // Type1 では通常ちょうど必要な数だけ積まれているため、
    // スタック全体をこの演算子のオペランドとして取る。
    let unit = match op {
      5 => 2,
      6 | 7 => 1,
      8 => 6,
      _ => 4, // 30, 31
    };
    if self.stack.is_empty() || !self.stack.len().is_multiple_of(unit) {
      return Err("オペランド数が合わない".into());
    }
    let a = std::mem::take(&mut self.stack);
    self.ensure_moveto();
    // 現在点の更新。31 (hvcurveto) 以外は偶数番目と奇数番目の和で決まる。
    let even: f64 = a.iter().step_by(2).sum();
    let odd: f64 = a.iter().skip(1).step_by(2).sum();
    let (dx, dy) = match op {
      7 | 30 => (odd, even),
      31 => (
        a.chunks(4).map(|g| g[0] + g[1]).sum(),
        a.chunks(4).map(|g| g[2] + g[3]).sum(),
      ),
      _ => (even, odd),
    };
    self.cur.0 += dx;
    self.cur.1 += dy;
    self.push_op(&a, &[op]);
    Ok(())
  }
  fn call_other_subr(&mut self) -> Res<()> {
    let which = self.pop()? as i64;
    let n = self.pop()? as usize;
    if self.stack.len() < n {
      return Err("スタック不足".into());
    }
    let args = self.stack.split_off(self.stack.len() - n);
    match which {
      0 => {
        // flex 終了: args = [fd, endx, endy]。記録した7点の
        // 先頭は参照点で、残り6点が2本の曲線を表す。
        if args.len() != 3 {
          return Err("flex の引数が合わない".into());
        }
        let (start, points) = self.flex.take().ok_or("flex の開始がない")?;
        if points.len() != 7 {
          return Err(format!("flex の点が {} 個", points.len()));
        }
        self.ensure_moveto();
        let mut operands = Vec::new();
        let mut prev = start;
        for point in &points[1..] {
          operands.extend([point.0 - prev.0, point.1 - prev.1]);
          prev = *point;
        }
        operands.push(args[0]);
        self.push_op(&operands, &[12, 35]);
        self.cur = (args[1], args[2]);
        // pop pop setcurrentpoint 用に endx, endy を返す
        self.results.extend([args[2], args[1]]);
      }
      1 => {
        if self.flex.is_some() {
          return Err("flex が入れ子になっている".into());
        }
        self.flex = Some((self.cur, Vec::new()));
      }
      2 => {
        let (_, points) = self.flex.as_mut().ok_or("flex の開始がない")?;
        points.push(self.cur);
      }
      3 => {
        // ヒント置換: Subrs 番号を pop で返し、続く callsubr が
        // 新しいステムを宣言する (ステム自体は落とす)
        if args.len() != 1 {
          return Err("ヒント置換の引数が合わない".into());
        }
        self.results.push(args[0]);
      }
      _ => return Err(format!("未対応の OtherSubrs {which}")),
    }
    Ok(())
  }
}
#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn encoding_and_build() {
    let enc = |v| {
      let mut out = Vec::new();
      encode_t2_number(&mut out, v);
      out
    };
    assert_eq!(enc(0.0), vec![139]);
    assert_eq!(enc(108.0), vec![247, 0]);
    assert_eq!(enc(-108.0), vec![251, 0]);
    assert_eq!(enc(1000.0), vec![250, 124]);
    assert_eq!(enc(0.5)[0], 255);
    assert_eq!(encode_index::<&[u8]>(&[]), vec![0, 0]);
    assert_eq!(
      encode_index::<&[u8]>(&[b"ab", b"c"]),
      vec![0, 2, 1, 1, 3, 4, b'a', b'b', b'c']
    );
    let glyph = |name: &str, code, body| (name.to_string(), code, 500.0, body);
    let font: CffFont = (
      "Test".into(),
      [0.0, 0.0, 1000.0, 1000.0],
      [0.001, 0.0, 0.0, 0.001, 0.0, 0.0],
      PrivateDict::default(),
      vec![
        glyph(".notdef", None, vec![14]),
        glyph("A", Some(65), vec![21, 14]),
      ],
    );
    let cff = build_cff(&font);
    assert_eq!(&cff[0..4], &[1, 0, 4, 1]);
    assert!(cff.windows(4).any(|w| w == b"Test"));
  }
}
