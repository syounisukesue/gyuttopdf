use crate::cffread::*;
use crate::*;

// ---------- Type2 CharString scanning ----------

pub(crate) fn subroutine_bias(count: usize) -> i32 {
  if count < 1240 {
    107
  } else if count < 33900 {
    1131
  } else {
    32768
  }
}

pub(crate) enum Call {
  Local(usize, std::ops::Range<usize>),
  Global(usize, std::ops::Range<usize>),
}

/// Scan a CharString and return the subroutine calls (old number and numeric token position).
/// hintmask / cntrmask mask bytes are skipped using a length derived from the stem count.
pub(crate) fn scan_charstring(
  data: &[u8],
  local_count: usize,
  global_count: usize,
) -> Res<Vec<Call>> {
  let mut calls = Vec::new();
  let mut operands: Vec<(Option<i32>, std::ops::Range<usize>)> = Vec::new();
  let mut stems = 0usize;
  // Number of operands pushed after the previous operator. The implicit
  // vstem of a hintmask refers only to operands pushed from an empty stack.
  // Mistaking operands left over from a subroutine call for vstem would shift the mask length
  let mut since_op = 0usize;
  let mut i = 0;
  while i < data.len() {
    let b = data[i];
    match b {
      28 => {
        let v = data
          .get(i + 1..i + 3)
          .ok_or(crate::msg!("cffbuild.charstring_truncated"))?;
        operands.push((Some(i16::from_be_bytes([v[0], v[1]]) as i32), i..i + 3));
        since_op += 1;
        i += 3;
      }
      32..=246 => {
        operands.push((Some(b as i32 - 139), i..i + 1));
        since_op += 1;
        i += 1;
      }
      247..=250 => {
        let n = *data
          .get(i + 1)
          .ok_or(crate::msg!("cffbuild.charstring_truncated"))? as i32;
        operands.push((Some((b as i32 - 247) * 256 + n + 108), i..i + 2));
        since_op += 1;
        i += 2;
      }
      251..=254 => {
        let n = *data
          .get(i + 1)
          .ok_or(crate::msg!("cffbuild.charstring_truncated"))? as i32;
        operands.push((Some(-(b as i32 - 251) * 256 - n - 108), i..i + 2));
        since_op += 1;
        i += 2;
      }
      255 => {
        if data.get(i..i + 5).is_none() {
          return Err(crate::msg!("cffbuild.charstring_truncated"));
        }
        operands.push((None, i..i + 5));
        since_op += 1;
        i += 5;
      }
      12 => {
        if data.get(i + 1).is_none() {
          return Err(crate::msg!("cffbuild.charstring_truncated"));
        }
        operands.clear();
        since_op = 0;
        i += 2;
      }
      1 | 3 | 18 | 23 => {
        // Stem declaration. With an odd count, the first is the width
        stems += operands.len() / 2;
        operands.clear();
        since_op = 0;
        i += 1;
      }
      19 | 20 => {
        // hintmask / cntrmask. In the form where the preceding stem declaration
        // is omitted, vstem operands remain before the operator
        if since_op == operands.len() && since_op > 0 {
          stems += operands.len() / 2;
        }
        let mask = stems.div_ceil(8);
        if data.get(i + 1..i + 1 + mask).is_none() {
          return Err(crate::msg!("cffbuild.mask_truncated"));
        }
        operands.clear();
        since_op = 0;
        i += 1 + mask;
      }
      10 | 29 => {
        let (value, range) = operands
          .pop()
          .ok_or(crate::msg!("cffbuild.no_subroutine_number"))?;
        let value = value.ok_or(crate::msg!("cffbuild.subroutine_number_not_integer"))?;
        if b == 10 {
          let index = value + subroutine_bias(local_count);
          if index < 0 || index as usize >= local_count {
            return Err(crate::msg!("cffbuild.local_subroutine_out_of_range"));
          }
          calls.push(Call::Local(index as usize, range));
        } else {
          let index = value + subroutine_bias(global_count);
          if index < 0 || index as usize >= global_count {
            return Err(crate::msg!("cffbuild.global_subroutine_out_of_range"));
          }
          calls.push(Call::Global(index as usize, range));
        }
        since_op = 0;
        i += 1;
      }
      14 => {
        // endchar. The seac form (4 operands) is not used in CID-keyed fonts,
        // so it is not distinguished here. An endchar on the subroutine side
        // may receive operands left over from the caller, so it cannot be
        // judged on its own
        operands.clear();
        since_op = 0;
        i += 1;
      }
      0 | 2 | 4..=9 | 11 | 13 | 15..=17 | 21 | 22 | 24..=27 | 30 | 31 => {
        operands.clear();
        since_op = 0;
        i += 1;
      }
    }
  }
  Ok(calls)
}

pub(crate) fn encode_t2_int(out: &mut Vec<u8>, v: i32) {
  match v {
    -107..=107 => out.push((v + 139) as u8),
    108..=1131 => {
      let v = v - 108;
      out.push((v / 256 + 247) as u8);
      out.push((v % 256) as u8);
    }
    -1131..=-108 => {
      let v = -v - 108;
      out.push((v / 256 + 251) as u8);
      out.push((v % 256) as u8);
    }
    _ => {
      out.push(28);
      out.extend_from_slice(&(v as i16).to_be_bytes());
    }
  }
}

/// Build a CFF keeping only the used CIDs.
pub(crate) fn subset_cff(font: &CffFont, used_cids: &BTreeSet<u16>) -> Res<Vec<u8>> {
  let cid_to_gid: HashMap<u16, usize> = font
    .cids
    .iter()
    .enumerate()
    .map(|(gid, cid)| (*cid, gid))
    .collect();
  let mut kept_glyphs: BTreeSet<usize> = BTreeSet::from([0]);
  for cid in used_cids {
    if let Some(gid) = cid_to_gid.get(cid) {
      kept_glyphs.insert(*gid);
    }
  }

  // Collect reachable subroutines
  let fd_count = font.fd_dicts.len();
  let mut kept_local: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); fd_count];
  let mut kept_global: BTreeSet<usize> = BTreeSet::new();
  // Work list of (FD, local number) and global numbers. FD None means global
  let mut queue: Vec<(Option<usize>, usize)> = Vec::new();
  let enqueue = |calls: Vec<Call>,
                 fd: Option<usize>,
                 kept_local: &mut Vec<BTreeSet<usize>>,
                 kept_global: &mut BTreeSet<usize>,
                 queue: &mut Vec<(Option<usize>, usize)>|
   -> Res<()> {
    for call in calls {
      match call {
        Call::Local(index, _) => {
          let fd = fd.ok_or(crate::msg!("cffbuild.global_calls_local"))?;
          if kept_local[fd].insert(index) {
            queue.push((Some(fd), index));
          }
        }
        Call::Global(index, _) => {
          if kept_global.insert(index) {
            queue.push((None, index));
          }
        }
      }
    }
    Ok(())
  };
  for &gid in &kept_glyphs {
    let fd = font.fd_select[gid] as usize;
    let calls = scan_charstring(
      &font.charstrings[gid],
      font.local_subrs[fd].len(),
      font.global_subrs.len(),
    )?;
    enqueue(
      calls,
      Some(fd),
      &mut kept_local,
      &mut kept_global,
      &mut queue,
    )?;
  }
  while let Some((fd, index)) = queue.pop() {
    let (body, local_count) = match fd {
      Some(fd) => (&font.local_subrs[fd][index], font.local_subrs[fd].len()),
      None => (&font.global_subrs[index], 0),
    };
    let calls = scan_charstring(body, local_count, font.global_subrs.len())?;
    enqueue(calls, fd, &mut kept_local, &mut kept_global, &mut queue)?;
  }

  // Old number -> new number
  let local_map: Vec<HashMap<usize, usize>> = kept_local
    .iter()
    .map(|set| set.iter().enumerate().map(|(n, o)| (*o, n)).collect())
    .collect();
  let global_map: HashMap<usize, usize> = kept_global
    .iter()
    .enumerate()
    .map(|(n, o)| (*o, n))
    .collect();

  let rewrite = |body: &[u8], fd: usize| -> Res<Vec<u8>> {
    let calls = scan_charstring(body, font.local_subrs[fd].len(), font.global_subrs.len())?;
    let mut out = Vec::with_capacity(body.len());
    let mut pos = 0;
    for call in calls {
      let (new_index, range, bias) = match call {
        Call::Local(old, range) => (
          local_map[fd][&old] as i32,
          range,
          subroutine_bias(kept_local[fd].len()),
        ),
        Call::Global(old, range) => (
          global_map[&old] as i32,
          range,
          subroutine_bias(kept_global.len()),
        ),
      };
      out.extend_from_slice(&body[pos..range.start]);
      encode_t2_int(&mut out, new_index - bias);
      pos = range.end;
    }
    out.extend_from_slice(&body[pos..]);
    Ok(out)
  };

  let new_global: Vec<Vec<u8>> = kept_global
    .iter()
    .map(|&old| {
      // Scanning has confirmed that globals do not call locals.
      // FD is unused so 0 is passed, but in an FD with 0 locals a callsubr
      // would be out of range, so rewrite directly here
      let body = &font.global_subrs[old];
      let calls = scan_charstring(body, 0, font.global_subrs.len())?;
      let mut out = Vec::with_capacity(body.len());
      let mut pos = 0;
      for call in calls {
        let Call::Global(old_g, range) = call else {
          return Err(crate::msg!("cffbuild.global_calls_local"));
        };
        out.extend_from_slice(&body[pos..range.start]);
        encode_t2_int(
          &mut out,
          global_map[&old_g] as i32 - subroutine_bias(kept_global.len()),
        );
        pos = range.end;
      }
      out.extend_from_slice(&body[pos..]);
      Ok(out)
    })
    .collect::<Res<Vec<_>>>()?;
  let new_local: Vec<Vec<Vec<u8>>> = (0..fd_count)
    .map(|fd| {
      kept_local[fd]
        .iter()
        .map(|&old| rewrite(&font.local_subrs[fd][old], fd))
        .collect::<Res<Vec<_>>>()
    })
    .collect::<Res<Vec<_>>>()?;
  let new_charstrings: Vec<Vec<u8>> = kept_glyphs
    .iter()
    .map(|&gid| rewrite(&font.charstrings[gid], font.fd_select[gid] as usize))
    .collect::<Res<Vec<_>>>()?;

  // charset (format 0) and FDSelect (format 0)
  let mut charset = vec![0u8];
  for &gid in kept_glyphs.iter().skip(1) {
    charset.extend_from_slice(&font.cids[gid].to_be_bytes());
  }
  let mut fdselect = vec![0u8];
  for &gid in &kept_glyphs {
    fdselect.push(font.fd_select[gid]);
  }

  // Private DICT and Font DICT templates (offsets are filled in later)
  let private_templates: Vec<Vec<DictEntry>> = font
    .private_dicts
    .iter()
    .enumerate()
    .map(|(fd, dict)| {
      let mut entries: Vec<DictEntry> = dict.iter().filter(|e| e.op != [19]).cloned().collect();
      if !new_local[fd].is_empty() {
        entries.push(DictEntry {
          operands: vec![Operand::Int(0)],
          op: vec![19],
        });
      }
      entries
    })
    .collect();
  let private_sizes: Vec<usize> = private_templates
    .iter()
    .map(|d| encode_dict(d).len())
    .collect();

  // Decide the layout. Offset operators are fixed at 5 bytes, so dictionary lengths do not change
  let global_index = encode_index(&new_global);
  let charstrings_index = encode_index(&new_charstrings);
  let local_indexes: Vec<Vec<u8>> = new_local.iter().map(|s| encode_index(s)).collect();

  let top_template =
    |charset_off: i32, fdselect_off: i32, charstrings_off: i32, fdarray_off: i32| {
      let mut entries: Vec<DictEntry> = Vec::new();
      let mut seen = HashSet::new();
      for e in &font.top {
        let replacement: Option<Vec<Operand>> = match e.op.as_slice() {
          [15] => Some(vec![Operand::Int(charset_off)]),
          [16] => Some(vec![Operand::Int(0)]),
          [17] => Some(vec![Operand::Int(charstrings_off)]),
          [12, 36] => Some(vec![Operand::Int(fdarray_off)]),
          [12, 37] => Some(vec![Operand::Int(fdselect_off)]),
          _ => None,
        };
        seen.insert(e.op.clone());
        entries.push(DictEntry {
          operands: replacement.unwrap_or_else(|| e.operands.clone()),
          op: e.op.clone(),
        });
      }
      for (op, off) in [
        (vec![15], charset_off),
        (vec![17], charstrings_off),
        (vec![12, 36], fdarray_off),
        (vec![12, 37], fdselect_off),
      ] {
        if !seen.contains(&op) {
          entries.push(DictEntry {
            operands: vec![Operand::Int(off)],
            op,
          });
        }
      }
      entries
    };
  let top_len = encode_index(&[encode_dict(&top_template(0, 0, 0, 0))]).len();

  let fd_template = |private_offs: &[i32]| -> Vec<Vec<u8>> {
    font
      .fd_dicts
      .iter()
      .enumerate()
      .map(|(fd, dict)| {
        let entries: Vec<DictEntry> = dict
          .iter()
          .map(|e| {
            if e.op == [18] {
              DictEntry {
                operands: vec![
                  Operand::Int(private_sizes[fd] as i32),
                  Operand::Int(private_offs[fd]),
                ],
                op: e.op.clone(),
              }
            } else {
              e.clone()
            }
          })
          .collect();
        encode_dict(&entries)
      })
      .collect()
  };
  let fdarray_len = encode_index(&fd_template(&vec![0; fd_count])).len();

  let mut pos = font.header.len() + font.name_index.len() + top_len + font.string_index.len();
  pos += global_index.len();
  let charset_off = pos;
  pos += charset.len();
  let fdselect_off = pos;
  pos += fdselect.len();
  let charstrings_off = pos;
  pos += charstrings_index.len();
  let fdarray_off = pos;
  pos += fdarray_len;
  let mut private_offs = Vec::new();
  for fd in 0..fd_count {
    private_offs.push(pos as i32);
    pos += private_sizes[fd];
    if !new_local[fd].is_empty() {
      pos += local_indexes[fd].len();
    }
  }

  let mut out = Vec::with_capacity(pos);
  out.extend_from_slice(&font.header);
  out.extend_from_slice(&font.name_index);
  out.extend_from_slice(&encode_index(&[encode_dict(&top_template(
    charset_off as i32,
    fdselect_off as i32,
    charstrings_off as i32,
    fdarray_off as i32,
  ))]));
  out.extend_from_slice(&font.string_index);
  out.extend_from_slice(&global_index);
  out.extend_from_slice(&charset);
  out.extend_from_slice(&fdselect);
  out.extend_from_slice(&charstrings_index);
  out.extend_from_slice(&encode_index(&fd_template(&private_offs)));
  for fd in 0..fd_count {
    let mut entries = private_templates[fd].clone();
    for e in &mut entries {
      if e.op == [19] {
        // The Subrs position is relative to the start of the Private DICT
        e.operands = vec![Operand::Int(private_sizes[fd] as i32)];
      }
    }
    out.extend_from_slice(&encode_dict(&entries));
    if !new_local[fd].is_empty() {
      out.extend_from_slice(&local_indexes[fd]);
    }
  }
  debug_assert_eq!(out.len(), pos);
  // Read the assembled CFF back and check that every CharString call
  // target is in range. If a misread mask length or the like shifted
  // things, reject it here and keep the original font
  let check = parse_cff(&out)?;
  for (gid, body) in check.charstrings.iter().enumerate() {
    let fd = check.fd_select[gid] as usize;
    scan_charstring(body, check.local_subrs[fd].len(), check.global_subrs.len())?;
  }
  for (fd, subrs) in check.local_subrs.iter().enumerate() {
    for body in subrs {
      scan_charstring(body, check.local_subrs[fd].len(), check.global_subrs.len())?;
    }
  }
  for body in &check.global_subrs {
    scan_charstring(body, 0, check.global_subrs.len())?;
  }
  Ok(out)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn index_roundtrip() {
    let items = vec![vec![1, 2, 3], Vec::new(), vec![9; 300]];
    let encoded = encode_index(&items);
    let (decoded, end) = parse_index(&encoded, 0).unwrap();
    assert_eq!(decoded, items);
    assert_eq!(end, encoded.len());
    assert_eq!(encode_index::<&[u8]>(&[]), vec![0, 0]);
  }

  #[test]
  fn scan_skips_hintmask() {
    // width + hstem (2 stems) + hintmask (1 byte) + callsubr 0 + endchar
    let body = [
      139 + 10,
      139,
      139 + 20,
      139,
      139 + 20,
      1,
      19,
      0b1100_0000,
      32,
      10,
      14,
    ];
    let calls = scan_charstring(&body, 1, 0).unwrap();
    assert_eq!(calls.len(), 1);
    match &calls[0] {
      Call::Local(index, range) => {
        assert_eq!(*index, 0);
        assert_eq!(*range, 8..9);
      }
      _ => panic!("expected a local call"),
    }
  }
}
