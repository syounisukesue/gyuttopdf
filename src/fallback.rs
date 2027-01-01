use crate::*;

/// A scan that picks up only font selections and strings from a content
/// stream that fails strict parsing. Used only to collect used glyphs, never to rewrite.
pub(crate) fn fallback_collect(
  doc: &Document,
  ctx: &Context,
  used_strings: &mut HashMap<ObjectId, Vec<Vec<u8>>>,
  initial_font: Option<ObjectId>,
) -> (bool, Option<ObjectId>) {
  let Some(stream) = doc
    .objects
    .get(&ctx.stream_id)
    .and_then(|o| o.as_stream().ok())
  else {
    return (false, initial_font);
  };
  if !decodable(&filter_names(stream)) {
    return (false, initial_font);
  }
  let Ok(data) = decompress_stream_limited(stream, MAX_STREAM_DECOMPRESSED_BYTES) else {
    return (false, initial_font);
  };
  let fonts = resource_map(doc, ctx.resources.as_ref(), b"Font");
  #[derive(Clone)]
  enum Tok {
    Str(Vec<u8>),
    Name(Vec<u8>),
    Array(Vec<Vec<u8>>),
    Other,
  }
  let mut stack: Vec<Tok> = Vec::new();
  let mut current: Option<ObjectId> = initial_font;
  let mut i = 0;
  let mut ok = true;
  while i < data.len() {
    let c = data[i];
    match c {
      b'%' => {
        while i < data.len() && data[i] != b'\n' {
          i += 1;
        }
      }
      b'(' => {
        // String (with nesting and escapes)
        let mut depth = 1;
        let mut bytes = Vec::new();
        i += 1;
        while i < data.len() && depth > 0 {
          match data[i] {
            b'\\' => {
              i += 1;
              if i >= data.len() {
                break;
              }
              match data[i] {
                b'n' => bytes.push(b'\n'),
                b'r' => bytes.push(b'\r'),
                b't' => bytes.push(b'\t'),
                b'(' | b')' | b'\\' => bytes.push(data[i]),
                b'0'..=b'7' => {
                  let mut value = (data[i] - b'0') as u16;
                  for _ in 0..2 {
                    if i + 1 < data.len() && (b'0'..=b'7').contains(&data[i + 1]) {
                      i += 1;
                      value = value * 8 + (data[i] - b'0') as u16;
                    } else {
                      break;
                    }
                  }
                  bytes.push(value as u8);
                }
                b'\n' | b'\r' => {}
                other => bytes.push(other),
              }
              i += 1;
            }
            b'(' => {
              depth += 1;
              bytes.push(c);
              i += 1;
            }
            b')' => {
              depth -= 1;
              if depth > 0 {
                bytes.push(c);
              }
              i += 1;
            }
            _ => {
              bytes.push(data[i]);
              i += 1;
            }
          }
        }
        if depth != 0 {
          ok = false;
        }
        stack.push(Tok::Str(bytes));
      }
      b'<' => {
        if data.get(i + 1) == Some(&b'<') {
          // Skip dictionaries (nesting-aware)
          let mut depth = 0;
          while i + 1 < data.len() {
            if &data[i..i + 2] == b"<<" {
              depth += 1;
              if depth > MAX_RECURSION_DEPTH {
                ok = false;
                break;
              }
              i += 2;
            } else if &data[i..i + 2] == b">>" {
              depth -= 1;
              i += 2;
              if depth == 0 {
                break;
              }
            } else {
              i += 1;
            }
          }
          stack.push(Tok::Other);
        } else {
          let start = i + 1;
          while i < data.len() && data[i] != b'>' {
            i += 1;
          }
          let hex: Vec<u8> = data[start..i]
            .iter()
            .copied()
            .filter(|b| !b.is_ascii_whitespace())
            .collect();
          let mut bytes = Vec::new();
          for pair in hex.chunks(2) {
            let hi = (pair[0] as char).to_digit(16).unwrap_or(0);
            let lo = if pair.len() > 1 {
              (pair[1] as char).to_digit(16).unwrap_or(0)
            } else {
              0
            };
            bytes.push((hi * 16 + lo) as u8);
          }
          i += 1;
          stack.push(Tok::Str(bytes));
        }
      }
      b'[' => {
        stack.push(Tok::Other); // Other stands in as the array-start marker; collected at ']'
        // Push a special name right after it so the marker can be told apart
        stack.push(Tok::Name(b"\x00array".to_vec()));
        i += 1;
      }
      b']' => {
        let mut strings = Vec::new();
        while let Some(tok) = stack.pop() {
          match tok {
            Tok::Name(n) if n == b"\x00array" => break,
            Tok::Str(s) => strings.push(s),
            _ => {}
          }
        }
        strings.reverse();
        stack.push(Tok::Array(strings));
        i += 1;
      }
      b'/' => {
        let start = i + 1;
        i += 1;
        while i < data.len()
          && !data[i].is_ascii_whitespace()
          && !matches!(data[i], b'/' | b'[' | b']' | b'<' | b'>' | b'(' | b')')
        {
          i += 1;
        }
        stack.push(Tok::Name(data[start..i].to_vec()));
      }
      _ if c.is_ascii_whitespace() => {
        i += 1;
      }
      _ => {
        // Number or operator
        let start = i;
        while i < data.len()
          && !data[i].is_ascii_whitespace()
          && !matches!(
            data[i],
            b'/' | b'[' | b']' | b'<' | b'>' | b'(' | b')' | b'%'
          )
        {
          i += 1;
        }
        if i == start {
          i += 1;
          continue;
        }
        let word = &data[start..i];
        let is_number = word
          .first()
          .map(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.'))
          .unwrap_or(false);
        if is_number {
          stack.push(Tok::Other);
        } else {
          match word {
            b"Tf" => {
              // If "/F1" was in the previous stream because the content array was
              // split, a Tf without a name keeps the current font
              let named = stack.iter().rev().find_map(|t| match t {
                Tok::Name(n) => Some(n.clone()),
                _ => None,
              });
              if let Some(name) = named {
                current = fonts.get(&name).and_then(|v| v.as_reference().ok());
                if current.is_none() {
                  ok = false;
                }
              } else if current.is_none() {
                ok = false;
              }
            }
            b"Tj" | b"'" | b"\"" => {
              if let Some(fid) = current {
                for tok in &stack {
                  if let Tok::Str(s) = tok {
                    used_strings.entry(fid).or_default().push(s.clone());
                  }
                }
              }
            }
            b"TJ" => {
              if let Some(fid) = current {
                for tok in &stack {
                  if let Tok::Array(strings) = tok {
                    for s in strings {
                      used_strings.entry(fid).or_default().push(s.clone());
                    }
                  }
                }
              }
            }
            _ => {}
          }
          stack.clear();
        }
      }
    }
  }
  (ok, current)
}
