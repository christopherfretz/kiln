//! Assertion 7. Match the multiset of changed items, working from
//! private constants to their users. A change in the hash of a reference
//! is excused only after the item that contributed it passed the check.
mod changes;
mod evidence;
mod initializers;

use kiln_driver::outcome::{Comparison, RowVerdict};
use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::{Item, Map, Side, Unit, ir};
use evidence::Evidence;

#[derive(Default, Debug)]
pub(super) struct Report {
    pub computed: BTreeSet<&'static str>,
    pub violations: Vec<(String, String)>,
}

pub(super) fn check(
    c: &Comparison,
    unit: &Unit,
    source: &str,
    map: &Map,
    (before, after): (&Side, &Side),
    (old, new): (&[Item], &[Item]),
) -> Result<Report, String> {
    // The extra parse has extents enabled. Join it back to the original
    // comparison by row key. A declaration id belongs to one parse only.
    let read = |mapping: &Map| {
        unit.parse(true, |fe| {
            let indexed = crate::before(fe, mapping)?;
            Evidence::read(fe, c, &indexed, mapping)
        })?
        .ok_or_else(|| "cannot recover component sites".to_owned())?
    };
    let right = read(&Map::Identity)?;
    unit.write(source)?;
    let left = read(map)?;
    let mut report = Report::default();
    if before.table && after.table && left.texts == right.texts {
        for (i, r) in c.rows.iter().enumerate() {
            if r.live && matches!(r.verdict,RowVerdict::EqualInCore(m) if m.spelled_text) {
                let row = c.rows[i].before.and_then(|d| before.outcome.entity(d));
                report.violations.push((
                    row.map_or("?", |e| &e.name).to_owned(),
                    "spelled_text without a changed string token of class Text".to_owned(),
                ));
            }
        }
    }
    let a = Module::new(old, left);
    let b = Module::new(new, right);
    report.items(c, &a, &b, before.table && after.table);
    Ok(report)
}

struct Module<'a> {
    items: &'a [Item],
    users: HashMap<String, Vec<usize>>,
    sites: Evidence,
}

// An anonymous string may be pooled on just one side. Charge one copy
// per use, keeping the row that reaches that use in the multiset key.
#[derive(Clone, Copy)]
struct Part<'a> {
    item: &'a Item,
    reader: Option<usize>,
}

impl Part<'_> {
    fn owners(self, module: &Module<'_>) -> Option<BTreeSet<usize>> {
        match self.reader {
            Some(i) => Some(BTreeSet::from([i])),
            None => module.owners(self.item),
        }
    }
}

impl<'a> Module<'a> {
    fn new(items: &'a [Item], mut sites: Evidence) -> Self {
        initializers::record(items, &mut sites);
        let mut users = HashMap::<String, Vec<usize>>::new();
        for (i, item) in items.iter().enumerate() {
            for s in ir::references(&item.text).filter(|s| s != &item.name) {
                users.entry(s).or_default().push(i);
            }
        }
        Self { items, users, sites }
    }

    // Follow reverse edges through private storage, stopping at the
    // first row on each path. A second reader must account for it too.
    fn owners(&self, item: &Item) -> Option<BTreeSet<usize>> {
        if initializers::dispatcher(&item.name) {
            return initializers::rows(item, &self.sites);
        }
        let mut found = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut todo = vec![item];
        while let Some(it) = todo.pop() {
            if !seen.insert(&it.name) {
                continue;
            }
            if let Some(&row) = self.sites.symbols.get(&it.name) {
                found.insert(row);
            } else if it.unnamed {
                for &caller in self.users.get(&it.name)? {
                    todo.push(&self.items[caller]);
                }
            } else {
                return None;
            }
        }
        (!found.is_empty()).then_some(found)
    }

    fn parts(&self) -> Vec<Part<'a>> {
        let mut parts = Vec::new();
        for item in self.items {
            if item.unnamed
                && string(&item.compared).is_some()
                && let Some(users) = self.users.get(&item.name)
            {
                for &user in users {
                    if let Some(rows) = self.owners(&self.items[user]) {
                        parts.extend(rows.into_iter().map(|i| Part { item, reader: Some(i) }));
                    } else {
                        parts.push(Part { item, reader: None });
                    }
                }
            } else {
                parts.push(Part { item, reader: None });
            }
        }
        parts
    }

    fn excess(&self, other: &Self) -> Vec<Part<'a>> {
        let mut counts = HashMap::new();
        for part in other.parts() {
            *counts.entry((&part.item.compared, part.reader)).or_insert(0_usize) += 1;
        }
        self.parts()
            .into_iter()
            .filter(|part| {
                let count = counts.entry((&part.item.compared, part.reader)).or_default();
                if *count == 0 {
                    return true;
                }
                *count -= 1;
                false
            })
            .collect()
    }

    // Identify a field annotation by its literal and presumed line. A
    // collision between fields is not evidence for either of them.
    fn field(&self, prefix: &str, line: u32) -> Option<&(usize, String)> {
        let (_, call) = prefix.rsplit_once("@llvm.ptr.annotation.")?;
        let reference = call.split(", ptr ").nth(1)?;
        let value = self.items.iter().find(|i| i.unnamed && hash_name(i) == reference)?;
        let (_, lit, _) = string(&value.compared)?;
        let names = self.sites.fields.get(&(line, lit.strip_suffix(r"\00")?.to_owned()))?;
        (names.len() == 1).then(|| names.first()).flatten()
    }
}

fn hash_name(i: &Item) -> String {
    format!("{}<{:016x}>", i.compared_name, ir::fnv(i.compared.as_bytes()))
}

// Only IR references receive the content hash written by ir::Module.
// Match them in the original text, once. An old hash can also be another
// item's new hash, and the same characters can occur in a string.
fn mapped_references(text: &str, approved: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut quoted = false;
    let mut start = 0;
    let mut reference = None;
    for (at, token) in text.match_indices(['"', '@', '>']) {
        match token {
            "\"" => {
                quoted = !quoted;
                reference = None;
            }
            "@" if !quoted => reference = Some(at),
            ">" => {
                // Under a move the symbol itself can contain angle
                // brackets, as in @<.str><0123456789abcdef>.
                if let Some(from) = reference
                    && let Some(mapped) = approved.get(&text[from..=at])
                {
                    out.push_str(&text[start..from]);
                    out.push_str(mapped);
                    start = at + 1;
                    reference = None;
                }
            }
            _ => {}
        }
    }
    out.push_str(&text[start..]);
    out
}

fn string(item: &str) -> Option<(&str, &str, &str)> {
    let (head, tail) = item.split_once(" constant [")?;
    let (size, data) = tail.split_once(" x i8] c\"")?;
    let (lit, rest) = data.split_once('"')?;
    size.parse::<usize>().ok()?;
    Some((head, lit, rest))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Direct,
    Computed,
}

impl Report {
    fn items(
        &mut self,
        comparison: &Comparison,
        before: &Module<'_>,
        after: &Module<'_>,
        table: bool,
    ) {
        let mut left = before.excess(after);
        let mut right = after.excess(before);
        let mut approved = BTreeMap::<String, String>::new();
        // First exhaust changes that need no computed-value allowance.
        // Otherwise a reference to a changed string could count as a fold.
        let mut strength = Kind::Direct;
        loop {
            let mut progress = false;
            left.retain(|&old| {
                let old_item = old.item;
                let text = mapped_references(&old_item.compared, &approved);
                let Some(j) = right.iter().position(|&new| {
                    let new_item = new.item;
                    old_item.compared_name == new_item.compared_name
                        && kind(comparison, (before, after), (old, new), &text, table)
                            == Some(strength)
                }) else {
                    return true;
                };
                let new_item = right.remove(j).item;
                if old_item.unnamed && new_item.unnamed {
                    approved.insert(hash_name(old_item), hash_name(new_item));
                }
                if strength == Kind::Computed {
                    for i in old.owners(before).into_iter().flatten() {
                        if let RowVerdict::EqualInCore(m) = comparison.rows[i].verdict {
                            for (yes, component) in [
                                (m.spelled_text, "spelled_text"),
                                (m.name_text, "name_text"),
                                (m.position, "position"),
                            ] {
                                if yes {
                                    self.computed.insert(component);
                                }
                            }
                        }
                    }
                }
                progress = true;
                false
            });
            if progress {
                strength = Kind::Direct;
            } else if strength == Kind::Direct && table {
                strength = Kind::Computed;
            } else {
                break;
            }
        }
        for (items, module, side) in [(left, before, "before"), (right, after, "after")] {
            for part in items {
                let item = part.item;
                let why = if part.owners(module).is_some() {
                    "difference outside the components of its live rows"
                } else {
                    "no live row accounts for this item"
                };
                self.violations.push((item.name.clone(), format!("{side}: {why}")));
            }
        }
    }
}

fn kind(
    comparison: &Comparison,
    (before, after): (&Module<'_>, &Module<'_>),
    (old, new): (Part<'_>, Part<'_>),
    text: &str,
    table: bool,
) -> Option<Kind> {
    let (old_item, new_item) = (old.item, new.item);
    if text == new_item.compared {
        // Only the exact references to items checked below the caller changed.
        let rows = old.owners(before)?;
        return (rows == new.owners(after)?).then_some(Kind::Direct);
    }
    if initializers::dispatcher(&old_item.name) {
        return None;
    }
    let global = old_item.name == "@llvm.global.annotations";
    let mut pos = false;
    let mut computed = false;
    if !global {
        pos = true;
        let owners = old.owners(before)?;
        if owners != new.owners(after)? {
            return None;
        }
        let mut all = true;
        let mut only_text = true;
        let mut spelled = true;
        let mut name = true;
        for i in owners {
            if let RowVerdict::EqualInCore(mask) = comparison.rows[i].verdict {
                pos &= mask.position;
                spelled &= mask.spelled_text;
                name &= mask.name_text;
                only_text &= mask.spelled_text || mask.name_text;
            } else {
                all = false;
            }
        }
        if all && !table {
            return Some(Kind::Direct);
        }
        if all
            && let (Some((l, s, r)), Some((ll, t, rr))) = (string(text), string(&new_item.compared))
            && l == ll
            && r == rr
            && (changes::direct(&before.sites, &after.sites, s, t, spelled, name)
                || pos
                    && before.sites.files.contains(s.trim_end_matches(r"\00"))
                    && after.sites.files.contains(t.trim_end_matches(r"\00")))
        {
            return Some(Kind::Direct);
        }
        pos &= all;
        computed = all && only_text;
        if pos
            && let (Some((a, _, b)), Some((x, _, y))) = (string(text), string(&new_item.compared))
            && a == x
            && b == y
        {
            computed = true;
        }
    }
    if let Some(change) = positions(comparison, before, after, text, &new_item.compared, pos) {
        return Some(change);
    }
    computed.then_some(Kind::Computed)
}

// Consume only a decimal operand, never an instruction, type, attribute,
// callee or an arbitrary integer inside another token.
fn number(s: &str) -> Option<(u32, &str)> {
    let end = s.bytes().take_while(u8::is_ascii_digit).count();
    let (value, tail) = s.split_at(end);
    Some((value.parse().ok()?, tail))
}

fn positions(
    comparison: &Comparison,
    before: &Module<'_>,
    after: &Module<'_>,
    mut old: &str,
    mut new: &str,
    pos: bool,
) -> Option<Kind> {
    let mut result = Kind::Direct;
    while old != new {
        let same = old
            .bytes()
            .zip(new.bytes())
            .take_while(|(old_rest, new_rest)| old_rest == new_rest)
            .count();
        let start = old.as_bytes()[..same]
            .iter()
            .rposition(|d| !d.is_ascii_hexdigit())
            .map_or(0, |at| at + 1);
        let prefix = old.get(..start)?;
        if prefix.matches('"').count() % 2 != 0 {
            return None;
        }
        if pos && prefix.ends_with("!srcloc !<") {
            let hash = |s: &str| s.len() == 16 && s.bytes().all(|d| d.is_ascii_hexdigit());
            let (Some((old_value, old_rest)), Some((new_value, new_rest))) =
                (old[start..].split_once('>'), new[start..].split_once('>'))
            else {
                return None;
            };
            if !hash(old_value) || !hash(new_value) {
                return None;
            }
            (old, new) = (old_rest, new_rest);
            continue;
        }
        let prefix = prefix.strip_suffix("noundef ").unwrap_or(prefix);
        if !prefix.ends_with("i32 ") && !prefix.ends_with("i64 ") {
            return None;
        }
        let (Some((old_value, old_rest)), Some((new_value, new_rest))) =
            (number(&old[start..]), number(&new[start..]))
        else {
            return None;
        };
        let line = prefix.lines().next_back().unwrap_or_default();
        let allowed = if line.contains("@llvm.ptr.annotation.") {
            before
                .field(line, old_value)
                .is_some_and(|field| Some(field) == after.field(line, new_value))
        } else if let Some((_, entry)) = line.rsplit_once("i32, ptr } { ptr ") {
            let symbol = entry.split(',').next().unwrap_or_default();
            before.sites.symbols.get(symbol).is_some_and(
                |&i| matches!(comparison.rows[i].verdict,RowVerdict::EqualInCore(m) if m.position),
            ) && before.sites.lines.contains(&old_value)
                && after.sites.lines.contains(&new_value)
        } else {
            if pos
                && !(before.sites.lines.contains(&old_value)
                    && after.sites.lines.contains(&new_value)
                    || before.sites.columns.contains(&old_value)
                        && after.sites.columns.contains(&new_value))
            {
                result = Kind::Computed;
            }
            pos
        };
        if !allowed {
            return None;
        }
        (old, new) = (old_rest, new_rest);
    }
    Some(result)
}

#[cfg(test)]
mod tests;
