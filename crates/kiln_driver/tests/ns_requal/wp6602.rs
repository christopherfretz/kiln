//! WP-6602: the type named in `preferred_type(E)` on a bit-field is a
//! written reference like any other ([dcl.attr.grammar]/6 leaves the
//! argument to the implementation, clang reads a type-id), so a rename of
//! the enumeration and a move of it to another namespace both have a place
//! to edit there, in the attribute itself and in a macro's argument.

use std::process::Command;

use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::{RefRole, WrittenRef, WrittenRefId};
use kiln_driver::front_end::FrontEnd;

use super::{RequalSession, Scratch, lookup, ns, parse_at_compat, respell_admissible, spell};

/// The program with `@` for the attribute with its argument `kind`.
const PROGRAM: &str = "\
#define PREFERRED(T) __attribute__((preferred_type(T)))
namespace target { }
namespace lib::sys {
enum class kind { a, b };
struct holder { @ unsigned bits : 3; };
}
int main() { lib::sys::holder h{}; h.bits = unsigned(lib::sys::kind::b); return h.bits - 1; }
";

const ATTRIBUTES: [&str; 3] =
    ["__attribute__((preferred_type(kind)))", "[[clang::preferred_type(kind)]]", "PREFERRED(kind)"];

/// Compiles `src` with kiln at `compat` and with the clang of that release.
fn compiles(compat: u8, src: &str) {
    let scratch = Scratch::new();
    let path = scratch.write("edited.cpp", src);
    parse_at_compat(&path, src, compat, |_, _, _| {});
    let out = Command::new(format!("clang++-{compat}"))
        .args(["-std=c++20", "-fsyntax-only"])
        .arg(&path)
        .output()
        .expect("clang++ of the level");
    assert!(out.status.success(), "{}\n{src}", String::from_utf8_lossy(&out.stderr));
}

/// `src` with each `(offset, length, text)` replaced.
fn edit(src: &str, mut edits: Vec<(usize, usize, String)>) -> String {
    edits.sort_unstable();
    let mut out = src.to_owned();
    for (at, len, text) in edits.into_iter().rev() {
        out.replace_range(at..at + len, &text);
    }
    out
}

/// The row whose name is spelled at `at`, also in a macro's argument.
fn spelled_at(fe: &FrontEnd<'_, '_>, at: usize, role: RefRole) -> WrittenRefId {
    let lo = |r: &WrittenRef| fe.sm.offset_of(fe.sm.spelling_loc(r.range.lo)).unwrap().1;
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == role && usize::try_from(lo(r)).unwrap() == at).then_some(id))
        .expect("the argument's row")
}

/// A rename that edits the declaration and every row of the enumeration.
#[test]
fn a_rename_reaches_the_attribute() {
    for compat in [19, 22] {
        for attribute in ATTRIBUTES {
            let src = PROGRAM.replace('@', attribute);
            let scratch = Scratch::new();
            let path = scratch.write("test.cpp", &src);
            let edits = parse_at_compat(&path, &src, compat, |fe, _, _| {
                let kind = lookup(fe.ast, ns(fe.ast, &["lib", "sys"]), "kind");
                let offset = |at| usize::try_from(fe.sm.offset_of(at).unwrap().1).unwrap();
                let mut at: Vec<usize> = fe
                    .ast
                    .written_refs
                    .iter()
                    .filter(|(_, r)| r.entity == Some(kind))
                    .map(|(_, r)| offset(fe.sm.spelling_loc(r.range.lo)))
                    .collect();
                at.push(offset(fe.ast.decls.get(kind).loc()));
                at.into_iter().map(|at| (at, "kind".len(), "flavor".to_owned())).collect::<Vec<_>>()
            });
            assert_eq!(edits.len(), 3, "the declaration, the attribute, the body: {src}");
            let edited = edit(&src, edits);
            assert!(!edited.contains("kind"), "{edited}");
            compiles(compat, &edited);
        }
    }
}

/// A move of the enumeration alone to another namespace: the name in the
/// attribute is offered the qualified spelling, and needs it.
#[test]
fn a_move_respells_the_attribute() {
    for compat in [19, 22] {
        for attribute in ATTRIBUTES {
            let src = PROGRAM.replace('@', attribute);
            let scratch = Scratch::new();
            let path = scratch.write("test.cpp", &src);
            let at = src.find(attribute).unwrap() + attribute.find("kind").unwrap();
            let prefix = parse_at_compat(&path, &src, compat, |fe, _, _| {
                let (from, to) = (ns(fe.ast, &["lib", "sys"]), ns(fe.ast, &["target"]));
                let kind = lookup(fe.ast, from, "kind");
                let (add, remove) = ([(NsRef::Real(to), kind)], [(NsRef::Real(from), kind)]);
                let cf = NsCounterfactual { add: &add, remove: &remove, ..NsCounterfactual::NONE };
                let paste = src.find("namespace target { ").unwrap() + "namespace target { ".len();
                let places =
                    [(kind, fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste).unwrap()))];
                let record = fe.pp.record().unwrap();
                let session =
                    RequalSession::with_placements(fe.ast, fe.sm, record, &cf, &places).unwrap();
                let r = spelled_at(fe, at, RefRole::Type);
                let path = respell_admissible(&session, r, 0, NsRef::Real(to), true).unwrap();
                spell(fe.ast, &path, true)
            });
            assert_eq!(prefix, "::target::");
            let moved = src
                .replace("enum class kind { a, b };\n", "")
                .replace("namespace target { }", "namespace target { enum class kind { a, b }; }")
                .replace("lib::sys::kind::b", "target::kind::b");
            compiles(
                compat,
                &moved.replace(attribute, &attribute.replace("kind", "::target::kind")),
            );
        }
    }
}

/// A move of the whole outer namespace: a qualified name in the attribute
/// is offered the new path, and an unqualified one stays as written.
#[test]
fn a_namespace_move_respells_a_qualified_argument() {
    for compat in [19, 22] {
        for attribute in ATTRIBUTES {
            let qualified = attribute.replace("kind", "lib::sys::kind");
            let src = PROGRAM.replace('@', &qualified);
            let scratch = Scratch::new();
            let path = scratch.write("test.cpp", &src);
            let at = src.find(&qualified).unwrap() + qualified.find("kind").unwrap();
            let prefix = parse_at_compat(&path, &src, compat, |fe, _, _| {
                let to = [fe.ast.symbols().intern("mason")];
                let rename = [(ns(fe.ast, &["lib"]), &to[..])];
                let cf = NsCounterfactual { rename_ns: &rename, ..NsCounterfactual::NONE };
                let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
                let r = spelled_at(fe, at, RefRole::Type);
                let sys = NsRef::Real(ns(fe.ast, &["lib", "sys"]));
                let path = respell_admissible(&session, r, 2, sys, false).unwrap();
                spell(fe.ast, &path, false)
            });
            assert_eq!(prefix, "mason::sys::");
            for argument in ["kind".to_owned(), format!("{prefix}kind")] {
                let moved = PROGRAM.replace("lib::sys", "mason::sys");
                compiles(compat, &moved.replace('@', &attribute.replace("kind", &argument)));
            }
        }
    }
}
