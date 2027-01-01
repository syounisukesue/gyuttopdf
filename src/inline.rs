use crate::*;
struct Caller(ObjectId, ObjectId, bool);
fn collect_callers(doc: &Document) -> Vec<Caller> {
  let mut callers = Vec::new();
  let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
  let mut stream_owners: HashMap<ObjectId, usize> = HashMap::new();
  for &page_id in &pages {
    for sid in doc.get_page_contents(page_id) {
      *stream_owners.entry(sid).or_default() += 1;
    }
  }
  for &page_id in &pages {
    for sid in doc.get_page_contents(page_id) {
      // Rewriting content shared by multiple pages would affect the others
      if stream_owners.get(&sid) == Some(&1) {
        callers.push(Caller(sid, page_id, true));
      }
    }
  }
  // Counting Forms whose references are gone inflates usage counts and stops child expansion.
  let mut seen: HashSet<ObjectId> = HashSet::new();
  let mut queue: Vec<Caller> = callers.iter().map(|c| Caller(c.0, c.1, c.2)).collect();
  while let Some(caller) = queue.pop() {
    let (Some(resources), Some(ops)) =
      (caller_resources(doc, &caller), parse_content(doc, caller.0))
    else {
      continue;
    };
    let xobjects = xobject_map(doc, &resources);
    for op in &ops {
      if let Some((_, id)) = do_target(op, &xobjects)
        && is_form(doc, id)
        && seen.insert(id)
      {
        callers.push(Caller(id, id, false));
        queue.push(Caller(id, id, false));
      }
    }
  }
  callers
}
fn caller_resources(doc: &Document, caller: &Caller) -> Option<Dictionary> {
  if caller.2 {
    page_resources(doc, caller.1)
  } else {
    let dict = doc.objects.get(&caller.1).and_then(dict_of)?;
    get(doc, dict, b"Resources").and_then(dict_of).cloned()
  }
}
fn collect_refs(obj: &Object, out: &mut HashSet<ObjectId>) {
  match obj {
    Object::Reference(id) => {
      out.insert(*id);
    }
    Object::Array(arr) => arr.iter().for_each(|o| collect_refs(o, out)),
    Object::Dictionary(d) => d.iter().for_each(|(_, o)| collect_refs(o, out)),
    Object::Stream(s) => s.dict.iter().for_each(|(_, o)| collect_refs(o, out)),
    _ => {}
  }
}
fn excluded_forms(doc: &Document) -> HashSet<ObjectId> {
  fn walk(obj: &Object, out: &mut HashSet<ObjectId>, depth: usize) {
    if depth > 8 {
      return;
    }
    let Some(d) = dict_of(obj) else {
      if let Object::Array(arr) = obj {
        arr.iter().for_each(|o| walk(o, out, depth + 1));
      }
      return;
    };
    for (key, value) in d.iter() {
      match key.as_slice() {
        b"AP" => collect_refs(value, out),
        b"Pattern" => {
          if let Some(cat) = dict_of(value) {
            cat.iter().for_each(|(_, o)| collect_refs(o, out));
          }
        }
        b"SMask" => {
          if let Some(sm) = dict_of(value)
            && let Ok(g) = sm.get(b"G")
          {
            collect_refs(g, out);
          }
        }
        _ => walk(value, out, depth + 1),
      }
    }
  }
  let mut out = HashSet::new();
  for (id, obj) in &doc.objects {
    walk(obj, &mut out, 0);
    if let Object::Stream(s) = obj
      && s.dict.get(b"Type").ok().and_then(|o| o.as_name().ok()) == Some(b"Pattern".as_slice())
    {
      out.insert(*id);
    }
  }
  out
}
fn xobject_map(doc: &Document, resources: &Dictionary) -> HashMap<Vec<u8>, ObjectId> {
  resource_map(doc, Some(resources), b"XObject")
    .into_iter()
    .filter_map(|(name, obj)| obj.as_reference().ok().map(|id| (name, id)))
    .collect()
}
fn do_target(op: &Operation, xobjects: &HashMap<Vec<u8>, ObjectId>) -> Option<(Vec<u8>, ObjectId)> {
  if op.operator != "Do" {
    return None;
  }
  let name = op.operands.first()?.as_name().ok()?;
  xobjects.get(name).map(|id| (name.to_vec(), *id))
}
fn is_form(doc: &Document, id: ObjectId) -> bool {
  doc
    .objects
    .get(&id)
    .and_then(|o| o.as_stream().ok())
    .is_some_and(|s| {
      s.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) == Some(b"Form".as_slice())
    })
}
fn update_alpha(doc: &Document, resources: &Dictionary, op: &Operation, alpha: &mut (f64, f64)) {
  let Some(gs) = op
    .operands
    .first()
    .and_then(|o| o.as_name().ok())
    .and_then(|name| {
      get(doc, resources, b"ExtGState")
        .and_then(dict_of)
        .and_then(|d| d.get(name).ok())
    })
    .and_then(|e| deref(doc, e).and_then(|(_, o)| dict_of(o)))
  else {
    return;
  };
  if let Some(v) = get(doc, gs, b"ca").and_then(|o| o.as_float_f64().ok()) {
    alpha.0 = v;
  }
  if let Some(v) = get(doc, gs, b"CA").and_then(|o| o.as_float_f64().ok()) {
    alpha.1 = v;
  }
}
fn expand_in_caller(
  doc: &mut Document,
  caller: &Caller,
  aggressive: bool,
  usage: &HashMap<ObjectId, usize>,
  excluded: &HashSet<ObjectId>,
  counter: &mut usize,
  skipped_group: &mut HashSet<ObjectId>,
) -> usize {
  let Some(ops) = parse_content(doc, caller.0) else {
    return 0;
  };
  if ops.iter().any(|op| op.operator == "BI") {
    return 0;
  }
  let Some(mut resources) = caller_resources(doc, caller) else {
    return 0;
  };
  let xobjects = xobject_map(doc, &resources);
  // Track the caller's alpha (ca, CA). Pages and transparency groups
  let caller_is_group = !caller.2
    && doc
      .objects
      .get(&caller.1)
      .and_then(dict_of)
      .is_some_and(|d| d.get(b"Group").is_ok());
  // Represent unknown alpha as NaN
  let init = if caller.2 || caller_is_group {
    (1.0, 1.0)
  } else {
    (f64::NAN, f64::NAN)
  };
  let mut alpha = init;
  let mut alpha_stack: Vec<(f64, f64)> = Vec::new();
  let mut out: Vec<Operation> = Vec::with_capacity(ops.len());
  let mut additions: Vec<(&'static [u8], Vec<u8>, Object)> = Vec::new();
  let mut expanded_names: Vec<Vec<u8>> = Vec::new();
  for op in ops {
    match op.operator.as_str() {
      "q" => alpha_stack.push(alpha),
      "Q" => alpha = alpha_stack.pop().unwrap_or(init),
      "gs" => update_alpha(doc, &resources, &op, &mut alpha),
      _ => {}
    }
    let Some((name, form_id)) = do_target(&op, &xobjects) else {
      out.push(op);
      continue;
    };
    if !is_form(doc, form_id)
      || usage.get(&form_id) != Some(&1)
      || excluded.contains(&form_id)
      || alpha.0.is_nan()
      || alpha.1.is_nan()
    {
      out.push(op);
      continue;
    }
    let before = additions.len();
    match crate::inline_expand::build_expansion(
      doc,
      form_id,
      alpha,
      caller_is_group,
      aggressive,
      counter,
      &mut additions,
    ) {
      Ok(expansion) => {
        out.extend(expansion);
        expanded_names.push(name);
      }
      Err(skip) => {
        additions.truncate(before);
        if skip {
          skipped_group.insert(form_id);
        }
        out.push(op);
      }
    }
  }
  if expanded_names.is_empty() {
    return 0;
  }
  // Register resources in the cloned dictionary so shared/inherited dictionaries are not polluted
  for (cat, name, entry) in additions {
    if let Some(d) = category_dict_mut(doc, &mut resources, cat) {
      d.set(String::from_utf8_lossy(&name).into_owned(), entry);
    }
  }
  if let Some(xo) = category_dict_mut(doc, &mut resources, b"XObject") {
    for name in &expanded_names {
      xo.remove(name);
    }
  }
  let Ok(encoded) = Content { operations: out }.encode() else {
    return 0;
  };
  let resources_id = doc.add_object(Object::Dictionary(resources));
  if let Some(owner) = doc.objects.get_mut(&caller.1).and_then(dict_of_mut) {
    owner.set("Resources", Object::Reference(resources_id));
  }
  if let Some(stream) = doc
    .objects
    .get_mut(&caller.0)
    .and_then(|o| o.as_stream_mut().ok())
  {
    stream.set_plain_content(encoded);
  }
  expanded_names.len()
}
/// Return a category dictionary mutably, cloning it first if it is an indirect reference.
fn category_dict_mut<'a>(
  doc: &Document,
  resources: &'a mut Dictionary,
  cat: &[u8],
) -> Option<&'a mut Dictionary> {
  if !matches!(resources.get(cat), Ok(Object::Dictionary(_))) {
    let cloned = match resources.get(cat) {
      Ok(Object::Reference(id)) => doc
        .objects
        .get(id)
        .and_then(dict_of)
        .cloned()
        .unwrap_or_default(),
      _ => Dictionary::new(),
    };
    resources.set(
      String::from_utf8_lossy(cat).into_owned(),
      Object::Dictionary(cloned),
    );
  }
  match resources.get_mut(cat) {
    Ok(Object::Dictionary(d)) => Some(d),
    _ => None,
  }
}
#[rustfmt::skip]
pub(crate) fn inline_forms(doc: &mut Document, stats: &mut Stats, aggressive: bool) -> usize {
    let excluded = excluded_forms(doc);
    let mut counter = 0usize;
    let mut total = 0usize;
    let mut skipped_group: HashSet<ObjectId> = HashSet::new();
    // Fold nesting from the inside over repeated passes
    for _ in 0..64 {
        let callers = collect_callers(doc);
        let mut usage: HashMap<ObjectId, usize> = HashMap::new();
        for caller in &callers {
            let Some(resources) = caller_resources(doc, caller) else {
                continue;
            };
            let xobjects = xobject_map(doc, &resources);
            if let Some(ops) = parse_content(doc, caller.0) {
                for op in &ops {
                    if let Some((_, id)) = do_target(op, &xobjects) {
                        *usage.entry(id).or_default() += 1;
                    }
                }
            }
        }
        let mut expanded = 0usize;
        for caller in &callers {
            expanded += expand_in_caller(doc, caller, aggressive, &usage, &excluded, &mut counter, &mut skipped_group);
        }
        total += expanded;
        if expanded == 0 { break; }
    }
    if !skipped_group.is_empty() {
        stats.notes.push(crate::msg!("inline.skipped_transparency_group", skipped_group.len()));
    }
    total
}
#[cfg(test)]
#[rustfmt::skip]
mod tests {
    use super::*;
    use lopdf::dictionary;
    fn form_stream(content: &[u8], extra: Dictionary) -> Object {
        let mut d = dictionary! { "Type" => "XObject", "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 100.into(), 50.into()] };
        for (k, v) in extra.iter() { d.set(String::from_utf8_lossy(k).into_owned(), v.clone()); }
        let mut stream = Stream::new(d, content.to_vec()); stream.compress().unwrap();
        Object::Stream(stream)
    }
    fn make_doc(form: Object, page_content: &[u8]) -> Document {
        let mut doc = Document::with_version("1.7");
        let form_id = doc.add_object(form);
        let content_id = doc.add_object(Stream::new(Dictionary::new(), page_content.to_vec()));
        let page_id = doc.add_object(dictionary! { "Type" => "Page", "Contents" => content_id,
            "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
            "Resources" => dictionary! { "XObject" => dictionary! { "Fm0" => form_id } } });
        let pages_id = doc.add_object(dictionary! { "Type" => "Pages",
            "Kids" => vec![page_id.into()], "Count" => 1 });
        if let Some(d) = doc.objects.get_mut(&page_id).and_then(dict_of_mut) {
            d.set("Parent", Object::Reference(pages_id)); }
        let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", Object::Reference(catalog_id)); doc
    }
    #[test]
    fn inlines_single_use_form_and_renames_resources() {
        let fres = dictionary! { "ExtGState" => dictionary! { "GS0" => Dictionary::new() } };
        let form = form_stream(b"/GS0 gs 1 0 0 rg 0 0 10 10 re f",
            dictionary! { "Resources" => fres });
        let mut doc = make_doc(form, b"q 2 0 0 2 10 10 cm /Fm0 Do Q");
        assert_eq!(inline_forms(&mut doc, &mut Stats::default(), false), 1);
        let page_id = *doc.get_pages().values().next().unwrap();
        let ops = parse_content(&doc, doc.get_page_contents(page_id)[0]).unwrap();
        let text: Vec<&str> = ops.iter().map(|o| o.operator.as_str()).collect();
        assert_eq!(text, ["q", "cm", "q", "re", "W", "n", "gs", "rg", "re", "f", "Q", "Q"]);
        let gs_name = ops[6].operands[0].as_name().unwrap(); assert_ne!(gs_name, b"GS0");
        let res = page_resources(&doc, page_id).unwrap();
        assert!(resource_map(&doc, Some(&res), b"ExtGState").contains_key(gs_name));
        assert!(resource_map(&doc, Some(&res), b"XObject").is_empty());
    }
    #[test]
    fn keeps_isolated_group_and_multi_use_forms() {
        let group = dictionary! { "S" => "Transparency", "I" => true };
        let form = form_stream(b"0 0 10 10 re f", dictionary! { "Group" => group });
        let mut doc = make_doc(form, b"/Fm0 Do"); let mut stats = Stats::default();
        assert_eq!(inline_forms(&mut doc, &mut stats, false), 0); assert_eq!(stats.notes.len(), 1);
        let mut doc = make_doc(form_stream(b"0 0 10 10 re f", Dictionary::new()),
            b"/Fm0 Do /Fm0 Do");
        assert_eq!(inline_forms(&mut doc, &mut Stats::default(), false), 0);
    }
    #[test]
    fn keeps_group_form_on_page() {
        let group = dictionary! { "S" => "Transparency", "I" => false, "K" => false };
        let form = form_stream(b"0 0 10 10 re f", dictionary! { "Group" => group });
        let mut doc = make_doc(form, b"/Fm0 Do");
        assert_eq!(inline_forms(&mut doc, &mut Stats::default(), false), 0);
    }
    #[test]
    fn keeps_forms_with_struct_parents_or_mcid() {
        let f1 = form_stream(b"0 0 10 10 re f", dictionary! { "StructParents" => 0 });
        let mut doc = make_doc(f1, b"/Fm0 Do");
        assert_eq!(inline_forms(&mut doc, &mut Stats::default(), false), 0);

        let f2 = form_stream(b"/P << /MCID 0 >> BDC 0 0 10 10 re f EMC", Dictionary::new());
        let mut doc = make_doc(f2, b"/Fm0 Do");
        assert_eq!(inline_forms(&mut doc, &mut Stats::default(), false), 0);

        let props = dictionary! { "Properties" => dictionary! { "MC0" => dictionary! { "MCID" => 1 } } };
        let f3 = form_stream(b"/P /MC0 BDC 0 0 10 10 re f EMC", dictionary! { "Resources" => props });
        let mut doc = make_doc(f3, b"/Fm0 Do");
        assert_eq!(inline_forms(&mut doc, &mut Stats::default(), false), 0);
    }
}
