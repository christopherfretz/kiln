//! Programs with their answers written down beside them, judged by the same
//! evidence. `KILN_BLESS=1` writes the answers anew.
//!
//! They have several subjects to a line, and some that g++ has no use for.
//! So a name that is not defined at a line of its entity is a fault when it is
//! defined at another one, and that of a guard or a TLS function when it does
//! not follow from the symbol of the variable. When it is not defined at all,
//! or g++ has no line for it, that is written down with it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use kiln_abi::unit_symbols::{Reason, Role, Subject};
use kiln_ast::Ast;

use super::{
    Cell, Evidence, Real, Row, closure_member, derived, derived_prefix, evidence, gnus, rows, text,
};

const PROGRAMS: [&str; 19] = [
    "array_initializers",
    "braceless_linkage",
    "closure_bodies",
    "closure_members",
    "closure_places",
    "closure_variables",
    "constant_templates",
    "default_argument_lambda",
    "discarded_explicit_object",
    "extended_temporaries",
    "guards",
    "initializers",
    "internal",
    "internal_types",
    "locals",
    "member_closures",
    "reference_guards",
    "shifted_closures",
    "variable_templates",
];

/// Programs of which every computed row is written down, functions too. In
/// most a type, a tag or an attribute is written in a way of its own.
const WHOLE: &[&str] = &[
    "alias_arguments",
    "alias_forms",
    "aliases",
    "attributed_types",
    "attributes",
    "c_locals",
    "clang_attributes",
    "conversions",
    "deduced",
    "deduced_members",
    "deduced_scopes",
    "doubtful_tags",
    "edges",
    "float_types",
    "implicit_members",
    "inherited",
    "inherited_members",
    "inherited_tags",
    "local_tags",
    "members",
    "more_internal",
    "more_tags",
    "neutral_attributes",
    "no_callee_saved_registers",
    "objects",
    "packs",
    "parts",
    "plain_forms",
    "refused_attributes",
    "register_parameters",
    "scoped_values",
    "strub",
    "tag_edges",
    "tag_paths",
    "tag_places",
    "tag_scopes",
    "tagged_members",
    "tagged_specializations",
    "tagged_statics",
    "tags",
    "template_tags",
    "templates",
    "transaction_safe",
    "transaction_unsafe",
    "type_attributes",
    "type_layouts",
    "type_modes",
    "types",
    "unnamed",
    "value_tags",
    "value_types",
    "values",
];

/// What is written down of the rows of a program, each with its first line:
/// those of variables and of the call operators of closure types, or, with
/// `whole`, all but those that no compiler has a name for.
fn answers(
    ast: &Ast,
    rows: &[Row],
    e: &Evidence,
    whole: bool,
) -> (BTreeSet<(u32, String)>, Vec<String>) {
    let (mut out, mut bad) = (BTreeSet::new(), Vec::new());
    let has_a_line = |n: &String| e.at.values().any(|at| at.contains(n));
    let is_here = |lines: &BTreeSet<u32>, n: &String| {
        lines.iter().any(|l| e.at.get(l).is_some_and(|at| at.contains(n)))
    };
    let paired: BTreeMap<_, _> = rows
        .iter()
        .filter_map(|(lines, (s, role, name))| {
            let own = matches!(role, Role::Declaration | Role::StaticLocal);
            let Subject::Decl(d) = *s else { return None };
            let n = text(name.as_ref().ok()?);
            (own && is_here(lines, &n)).then_some((d, n))
        })
        .collect();
    // Of a line with more symbols no row has than rows with a reason, one of
    // the names that no symbol has is wrong. Of the parts g++ makes of a
    // function (`f.resolver`) no row speaks.
    let claimed: BTreeSet<String> =
        rows.iter().filter_map(|(_, (_, _, n))| Some(text(n.as_ref().ok()?))).collect();
    let is_unclaimed = |line: u32| {
        let left = e.at.get(&line).map_or(0, |at| {
            at.iter().filter(|n| !claimed.contains(*n) && !n.contains('.')).count()
        });
        let refused = |(lines, (_, _, n)): &&Row| {
            lines.contains(&line)
                && matches!(n, Err(r) if !matches!(r, Reason::Dependent | Reason::NoSymbol))
        };
        left > rows.iter().filter(refused).count()
    };
    for (lines, (s, role, name)) in rows {
        let (Subject::Decl(d), Some(&line)) = (*s, lines.first()) else { continue };
        let is_call = closure_member(ast, d).is_some_and(|(_, call)| call);
        let is_written = if whole {
            !matches!(name, Err(Reason::Dependent | Reason::NotComputed))
        } else {
            (ast.decls.var(d).is_some() || is_call)
                && !matches!(role, Role::ReferenceTemporary { .. })
        };
        if !is_written {
            continue;
        }
        let answer = match name {
            Err(r) => format!("{r:?}"),
            Ok(n) => {
                let n = text(n);
                let defined = e.defined.contains(&n);
                let prefix = derived_prefix(role);
                let wrong = match prefix {
                    Some(p) => paired.get(&d).is_some_and(|v| !defined || derived(p, v) != n),
                    // A section group has the lines of its functions.
                    None if *role == Role::StructorComdat => e.groups.get(&n).is_some_and(|g| {
                        g.iter().any(has_a_line) && !g.iter().any(|f| is_here(lines, f))
                    }),
                    None if !defined => *role == Role::Declaration && is_unclaimed(line),
                    None => !is_here(lines, &n) && has_a_line(&n),
                };
                if wrong {
                    bad.push(format!("line {line}: {role:?} is Ok({n})"));
                }
                match defined {
                    false => format!("{n} (unused)"),
                    true if prefix.is_none() && !has_a_line(&n) => format!("{n} (without a line)"),
                    true => n,
                }
            }
        };
        out.insert((line, format!("{role:?} {answer}")));
    }
    (out, bad)
}

#[test]
fn the_programs_keep_their_answers() {
    let bad = differences(&gnus());
    assert!(bad.is_empty(), "{} differ:\n{}", bad.len(), bad.join("\n"));
}

/// Where no g++ makes objects for `x86_64` there is nothing to compare.
#[test]
fn without_a_gnu_nothing_differs() {
    assert_eq!(differences(&[]), Vec::<String>::new());
}

/// Where the answers for `gnus` are not those written down.
fn differences(gnus: &[Real]) -> Vec<String> {
    // What is written without a version is the answer of all of them.
    if gnus.is_empty() {
        return Vec::new();
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/unit_symbols_pairing/programs");
    let read = |name: &str, ext: &str| {
        std::fs::read_to_string(dir.join(format!("{name}.{ext}"))).unwrap_or_default()
    };
    let programs: Vec<Cell> = PROGRAMS
        .iter()
        .chain(WHOLE)
        .map(|&n| Cell { name: n.to_owned(), src: read(n, "cpp"), undefined: false })
        .collect();
    // By program and answer, the versions that give it.
    let mut got: Vec<BTreeMap<(u32, String), Vec<u32>>> = vec![BTreeMap::new(); programs.len()];
    let mut bad = Vec::new();
    for g in gnus {
        let version = g.compiler.version;
        for ((p, got), e) in programs.iter().zip(&mut got).zip(evidence(g, &programs)) {
            let who = format!("g++-{version} {}", p.name);
            match (rows(&p.src, g.compiler), e) {
                (Ok((tu, rows)), Ok(e)) => {
                    let whole = WHOLE.contains(&p.name.as_str());
                    let (answers, wrong) = answers(&tu.ast, &rows, &e, whole);
                    bad.extend(wrong.into_iter().map(|w| format!("{who}: {w}")));
                    for a in answers {
                        got.entry(a).or_default().push(version);
                    }
                }
                (Err(e), _) => bad.push(format!("{who}: rejected by kiln: {e:?}")),
                (_, Err(e)) => bad.push(format!("{who}: {e}")),
            }
        }
    }
    let all: Vec<u32> = gnus.iter().map(|g| g.compiler.version).collect();
    let bless = std::env::var_os("KILN_BLESS").is_some() && all == [13, 14, 16];
    for (p, got) in programs.iter().zip(&got) {
        let mut now = String::new();
        for ((line, answer), by) in got {
            let by = if *by == all { String::new() } else { format!(" {by:?}") };
            writeln!(now, "{line}{by}: {answer}").expect("a string");
        }
        if bless {
            std::fs::write(dir.join(format!("{}.txt", p.name)), &now).expect("write the answers");
        }
        // With fewer versions than wrote them, only what those say.
        let written = read(&p.name, "txt");
        let written: String = written.lines().filter_map(|l| of_versions(l, &all)).collect();
        if written != now {
            let (old, new): (BTreeSet<_>, BTreeSet<_>) =
                (written.lines().collect(), now.lines().collect());
            bad.extend(old.difference(&new).map(|l| format!("{}: no longer: {l}", p.name)));
            bad.extend(new.difference(&old).map(|l| format!("{}: new: {l}", p.name)));
        }
    }
    bad
}

/// Written line `l` as the versions `installed` alone would write it.
fn of_versions(l: &str, installed: &[u32]) -> Option<String> {
    let Some((line, rest)) = l.split_once(" [") else { return Some(format!("{l}\n")) };
    let (by, answer) = rest.split_once("]: ")?;
    let by: Vec<u32> =
        by.split(", ").filter_map(|v| v.parse().ok()).filter(|v| installed.contains(v)).collect();
    match by.len() {
        0 => None,
        n if n == installed.len() => Some(format!("{line}: {answer}\n")),
        _ => Some(format!("{line} {by:?}: {answer}\n")),
    }
}
