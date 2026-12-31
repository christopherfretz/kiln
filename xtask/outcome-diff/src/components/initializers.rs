//! Recover the owning variable from the destination of the initializer's store.
//! A dispatcher may only change through calls to checked initializers.
use super::{Evidence, Item, ir};
use std::collections::{BTreeSet, HashMap};

fn initializer(name: &str) -> bool {
    name == "@__cxx_global_var_init"
        || name.strip_prefix("@__cxx_global_var_init.").is_some_and(|s| s.parse::<u64>().is_ok())
}

pub(super) fn dispatcher(name: &str) -> bool {
    name.starts_with("@_GLOBAL__sub_I_") || name == "@__tls_init"
}

pub(super) fn record(items: &[Item], sites: &mut Evidence) {
    for it in
        items.iter().filter(|it| initializer(&it.name) && it.text.starts_with("define internal "))
    {
        let mut addresses = HashMap::new();
        let mut targets = BTreeSet::new();
        for line in it.text.lines().map(str::trim) {
            if let Some((id, call)) = line.split_once(" = ")
                && let Some((_, arg)) = call.split_once("@llvm.threadlocal.address.")
                && let Some(target) = ir::references(arg).next()
            {
                addresses.insert(id, target);
            }
            if let Some((_, rest)) =
                line.strip_prefix("store ").and_then(|l| l.split_once(", ptr "))
                && let Some(dest) = rest.split([',', ' ']).next()
            {
                let name = addresses.get(dest).map_or(dest, String::as_str);
                if name.starts_with('@') {
                    targets.insert(name.to_owned());
                }
            }
        }
        if targets.len() == 1
            && let Some(row) = targets.first().and_then(|n| sites.symbols.get(n))
        {
            sites.symbols.insert(it.name.clone(), *row);
        }
    }
}

pub(super) fn rows(item: &Item, sites: &Evidence) -> Option<BTreeSet<usize>> {
    let mut rows = BTreeSet::new();
    for symbol in ir::references(&item.text).filter(|s| initializer(s)) {
        rows.insert(*sites.symbols.get(&symbol)?);
    }
    (!rows.is_empty()).then_some(rows)
}
