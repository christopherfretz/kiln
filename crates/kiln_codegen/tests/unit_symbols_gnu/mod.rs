//! The forms g++ writes otherwise than clang (spec/abi.md "Unit symbols"):
//! what kiln names for each g++ is a symbol of its object, byte for byte,
//! and what it leaves out is listed.

use super::{compilers, disagreements, level_of, nm, parse};
use kiln_abi::unit_symbols::{Family, unit_symbols};

mod cases;

/// A program, the names of declared functions it does not use, and the
/// symbols that answer a Reason for the g++ versions named.
struct Form {
    name: &'static str,
    src: &'static str,
    idle: &'static [&'static str],
    kept: &'static [(&'static [u32], &'static [&'static str])],
}

impl Form {
    fn kept_for(&self, version: u32) -> Vec<&'static str> {
        let of = self.kept.iter().filter(|(v, _)| v.contains(&version));
        of.flat_map(|(_, names)| names.iter().copied()).collect()
    }
}

/// Both ways, with each installed g++: an `Ok` name is a symbol, a symbol is
/// an `Ok` name or listed.
#[test]
fn the_forms_of_gnu_are_named_as_each_gnu_names_them() {
    let (real, missing) = compilers();
    let mut bad = Vec::new();
    for r in real.iter().filter(|r| r.compiler.family == Family::Gnu) {
        for form in cases::FORMS {
            let tu = parse(form.src, level_of(r.compiler));
            let rows = unit_symbols(&tu.ast, r.compiler);
            let who = format!("{} {}", r.command, form.name);
            let symbols = nm(r, form.name, form.src);
            let kept = form.kept_for(r.compiler.version);
            disagreements(&who, &tu.ast, &rows, &symbols, form.idle, &kept, &mut bad);
        }
    }
    eprintln!("missing: {missing:?}");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
