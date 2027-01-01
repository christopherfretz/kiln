//! Assertion 7 holds the rest of the unit unchanged. A value computed
//! from a text or a place can change any instruction in its own item.
mod evidence;
use crate::{Item, Map, Side, Unit, is_equal};
use evidence::Evidence;
use kiln_driver::outcome::{Comparison, RowVerdict};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Debug)]
struct Open {
    symbols: BTreeSet<String>,
    closed: [BTreeSet<String>; 2],
    left_to_2: BTreeSet<String>,
    anywhere: bool,
    start: bool,
    unit: bool,
}

#[derive(Default, Debug)]
pub(super) struct Report {
    pub owned: usize,
    pub reached: usize,
    pub undecided: usize,
    pub violations: Vec<(String, String)>,
}

pub(super) fn check(
    c: &Comparison,
    unit: &Unit,
    source: &str,
    map: &Map,
    (before, after): (&Side, &Side),
    (old, new): (&[Item], &[Item]),
    (judged, fixed): (BTreeSet<String>, bool),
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
    let mut open = Open {
        left_to_2: judged,
        start: c.init_order != RowVerdict::Equal,
        unit: before.outcome.unit != after.outcome.unit,
        ..Open::default()
    };
    let texts = (before.table, after.table, left.texts == right.texts);
    for (side, evidence) in [left, right].into_iter().enumerate() {
        for (symbol, index) in evidence.symbols {
            if is_equal(&c.rows[index]) {
                open.closed[side].insert(symbol);
            } else {
                open.symbols.insert(symbol);
            }
        }
    }
    for row in c.rows.iter().filter(|r| r.live && !is_equal(r)) {
        open.anywhere |= row.before.and_then(|d| before.facts.get(&d)).is_some_and(|f| f.anywhere)
            || row.after.and_then(|d| after.facts.get(&d)).is_some_and(|f| f.anywhere);
    }
    let mut report = items(&open, old, new);
    // A change to a named item can fail the same rule on both sides.
    report.violations.sort();
    report.violations.dedup();
    for row in c.rows.iter().filter(|r| r.live) {
        for why in verdict_errors(row.verdict, texts, fixed).into_iter().flatten() {
            let entity = row.before.and_then(|d| before.outcome.entity(d));
            report.violations.push((entity.map_or("?", |e| &e.name).to_owned(), why.to_owned()));
        }
    }
    Ok(report)
}

fn verdict_errors(
    v: RowVerdict,
    (left_table, right_table, equal): (bool, bool, bool),
    fixed: bool,
) -> [Option<&'static str>; 2] {
    let RowVerdict::EqualInCore(m) = v else { return [None; 2] };
    [
        (left_table && right_table && equal && m.spelled_text)
            .then_some("spelled_text without a changed string token of class Text"),
        (fixed && m.position).then_some("position under an edit that moves no place"),
    ]
}

fn initializer(name: &str) -> bool {
    name == "@__cxx_global_var_init"
        || name.strip_prefix("@__cxx_global_var_init.").is_some_and(|s| s.parse::<u64>().is_ok())
}

fn dispatcher(name: &str) -> bool {
    name.starts_with("@_GLOBAL__sub_I_")
        || name.starts_with("@_GLOBAL__I_")
        || matches!(name, "@__tls_init" | "@llvm.global_ctors" | "@llvm.global_dtors")
}

fn held_for_use(i: &Item) -> bool {
    let text = &i.text;
    if text.starts_with("declare ") {
        return true;
    }
    let body = text.strip_prefix("define ").or_else(|| text.split_once(" = ").map(|(_, rhs)| rhs));
    matches!(
        body.and_then(|s| s.split_whitespace().next()),
        Some(
            "external"
                | "extern_weak"
                | "linkonce"
                | "linkonce_odr"
                | "available_externally"
                | "internal"
                | "private"
        )
    )
}

fn items(open: &Open, old: &[Item], new: &[Item]) -> Report {
    let mut report = Report::default();
    let mut count = BTreeMap::<&str, i64>::new();
    for i in old {
        *count.entry(&i.compared).or_default() += 1;
    }
    for i in new {
        *count.entry(&i.compared).or_default() -= 1;
    }
    let helpers = |v: &[Item]| v.iter().filter(|i| initializer(&i.name)).count();
    let same_helpers = helpers(old) == helpers(new);
    for (side, here, other, sign) in [(0, old, new, 1), (1, new, old, -1)] {
        let differing: Vec<_> =
            here.iter().filter(|i| count[i.compared.as_str()] * sign > 0).collect();
        let there: BTreeSet<_> = other.iter().map(|i| &i.compared_name).collect();
        let numbered: BTreeSet<_> =
            here.iter().filter(|i| i.unnamed).filter_map(|i| i.name.strip_prefix('@')).collect();
        let changed_helpers: BTreeSet<_> =
            differing.iter().filter(|i| initializer(&i.name)).map(|i| &i.name[1..]).collect();
        let mut named = BTreeSet::<String>::new();
        let mut held = Vec::new();
        for i in differing {
            let symbol = i.name.strip_prefix('@');
            let alone = !i.unnamed && !there.contains(&i.compared_name);
            if open.left_to_2.contains(&i.compared_name) {
                // A one-sided constructor can be the only user of a
                // vtable. Relay its uses, leaving the verdict to 2.
                if alone && held_for_use(i) {
                    held.push((i, true));
                }
                continue;
            }
            if i.unnamed && !i.text.starts_with("define ")
                || alone && i.name.starts_with(['%', '$'])
            {
                continue;
            }
            let mut fail = |why: &str| report.violations.push((i.name.clone(), why.to_owned()));
            if dispatcher(&i.name) {
                if open.start {
                    report.owned += 1;
                } else if same_helpers
                    && i.symbols.iter().any(|s| changed_helpers.contains(s.as_str()))
                {
                    report.reached += 1;
                } else {
                    fail(
                        "start-up code differs without a change of order or a reference to a changed initializer with matching initializer counts",
                    );
                    continue;
                }
            } else if let Some(s) = symbol {
                if alone {
                    if held_for_use(i) {
                        held.push((i, false));
                    } else {
                        fail("on one side only");
                    }
                    continue;
                }
                if open.symbols.contains(s) {
                    report.owned += 1;
                } else if i.symbols.iter().any(|r| {
                    r != s
                        && open.symbols.contains(r)
                        && (!open.closed[side].contains(s) || numbered.contains(r.as_str()))
                }) {
                    report.reached += 1;
                } else if open.anywhere {
                    report.undecided += 1;
                } else {
                    fail("differs under rows that read equal");
                    continue;
                }
            } else if i.name.starts_with('%') && open.anywhere {
                report.undecided += 1;
            } else if !i.name.starts_with('%') && open.unit {
                report.owned += 1;
            } else {
                fail("belongs to no row and has no changed owner");
                continue;
            }
            named.extend(i.symbols.iter().cloned());
        }
        follow(held, named, &mut report);
    }
    report
}

fn follow(mut held: Vec<(&Item, bool)>, mut named: BTreeSet<String>, report: &mut Report) {
    // Follow uses to a fixed point. A cycle cannot account for itself.
    loop {
        let n = held.len();
        held.retain(|(i, relay)| {
            if named.contains(&i.name[1..]) {
                named.extend(i.symbols.iter().cloned());
                report.reached += usize::from(!relay);
                false
            } else {
                true
            }
        });
        if held.len() == n {
            break;
        }
    }
    for (i, relay) in held {
        if relay {
            continue;
        }
        report.violations.push((
            i.name.clone(),
            "on one side only and nothing accounted for names it".to_owned(),
        ));
    }
}

#[cfg(test)]
mod tests;
