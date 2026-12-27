//! Programs with their answers written down beside them, judged by the same
//! evidence. `KILN_BLESS=1` writes the answers anew.
//!
//! They have several subjects to a line, and some that g++ has no use for.
//! So a name that is not defined at a line of its entity is a fault when it is
//! defined at another one. When it is not defined at all, or g++ has no line
//! for it, that is written down with it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;

use kiln_abi::unit_symbols::{Role, Subject};
use kiln_ast::Ast;

use super::{Cell, Evidence, Row, closure_member, derived_prefix, evidence, gnus, rows, text};

const PROGRAMS: [&str; 12] = [
    "array_initializers",
    "closure_bodies",
    "closure_members",
    "closure_places",
    "closure_variables",
    "default_argument_lambda",
    "extended_temporaries",
    "guards",
    "initializers",
    "member_closures",
    "reference_guards",
    "shifted_closures",
];

/// What is written down of the rows of a program: those of variables and of
/// the call operators of closure types, each with its first line.
fn answers(ast: &Ast, rows: &[Row], e: &Evidence) -> (BTreeSet<(u32, String)>, Vec<String>) {
    let (mut out, mut bad) = (BTreeSet::new(), Vec::new());
    let has_a_line = |n: &String| e.at.values().any(|at| at.contains(n));
    let is_here = |lines: &BTreeSet<u32>, n: &String| {
        lines.iter().any(|l| e.at.get(l).is_some_and(|at| at.contains(n)))
    };
    let paired: BTreeSet<_> = rows
        .iter()
        .filter_map(|(lines, (s, role, name))| {
            let own = matches!(role, Role::Declaration | Role::StaticLocal);
            let Subject::Decl(d) = *s else { return None };
            (own && is_here(lines, &text(name.as_ref().ok()?))).then_some(d)
        })
        .collect();
    for (lines, (s, role, name)) in rows {
        let (Subject::Decl(d), Some(&line)) = (*s, lines.first()) else { continue };
        let is_call = closure_member(ast, d).is_some_and(|(_, call)| call);
        if ast.decls.var(d).is_none() && !is_call || matches!(role, Role::ReferenceTemporary { .. })
        {
            continue;
        }
        let answer = match name {
            Err(r) => format!("{r:?}"),
            Ok(n) => {
                let n = text(n);
                let defined = e.defined.contains(&n);
                let derived = derived_prefix(role).is_some();
                let wrong = if derived {
                    !defined && paired.contains(&d)
                } else {
                    !is_here(lines, &n) && has_a_line(&n)
                };
                if wrong {
                    bad.push(format!("line {line}: {role:?} is Ok({n})"));
                }
                match defined {
                    false => format!("{n} (unused)"),
                    true if !derived && !has_a_line(&n) => format!("{n} (without a line)"),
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
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/unit_symbols_pairing/programs");
    let read = |name: &str, ext: &str| {
        std::fs::read_to_string(dir.join(format!("{name}.{ext}"))).unwrap_or_default()
    };
    let gnus = gnus();
    let programs = PROGRAMS.map(|n| Cell { name: n.to_owned(), src: read(n, "cpp") });
    // By program and answer, the versions that give it.
    let mut got: Vec<BTreeMap<(u32, String), Vec<u32>>> = PROGRAMS.map(|_| BTreeMap::new()).into();
    let mut bad = Vec::new();
    for g in &gnus {
        let version = g.compiler.version;
        for ((p, got), e) in programs.iter().zip(&mut got).zip(evidence(g, &programs)) {
            let who = format!("g++-{version} {}", p.name);
            match (rows(&p.src, g.compiler), e) {
                (Ok((tu, rows)), Ok(e)) => {
                    let (answers, wrong) = answers(&tu.ast, &rows, &e);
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
    assert!(bad.is_empty(), "{} differ:\n{}", bad.len(), bad.join("\n"));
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
