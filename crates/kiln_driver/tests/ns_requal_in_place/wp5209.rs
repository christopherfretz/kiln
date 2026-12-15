//! Split-session certification of the definition-time unqualified candidate set
//! and concrete projected lookup path for dependent operator expressions
//! (`[temp.dep.candidate]/1`, `[over.match.oper]/3-4`, `[namespace.udir]/2`;
//! WP-5209).

#![allow(clippy::too_many_lines)]

use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::names::{DeclName, OverloadedOperator as OO};
use kiln_ast::written_refs::REF_DEPENDENT;
use kiln_driver::{
    AddedUsingDirective, DependentOperatorLookupRefusal, OpeningWrapSegment, SplitDirectiveId,
    SplitDirectivePair, SplitGuardedImport, SplitNomination, SplitSide, respell_admissible,
};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::*;

use DependentOperatorLookupRefusal as R;

const COMPATS: [&str; 2] = ["19", "22"];

fn clang_syntax(dir: &Path, compat: &str, std_flag: &str, file: &str, content: Option<&str>) {
    let path = dir.join(file);
    if let Some(code) = content {
        std::fs::write(&path, code).unwrap();
    }
    let compiler = format!("clang++-{compat}");
    let output = match Command::new(&compiler)
        .arg(std_flag)
        .arg("-fsyntax-only")
        .arg("-I")
        .arg(dir)
        .arg(&path)
        .output()
    {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipping oracle {compiler}: {err}");
            return;
        }
        Err(err) => panic!("could not run {compiler}: {err}"),
    };
    assert!(
        output.status.success(),
        "{compiler} {std_flag} failed on {file}:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn openings(fe: &FrontEnd<'_, '_>, file: &str, name: &str) -> Vec<DeclId> {
    fe.ast
        .namespace_defs()
        .filter(|n| {
            let Some((id, _)) = fe.sm.offset_of(n.namespace_kw) else { return false };
            Path::new(fe.sm.file_name(id)).file_name().is_some_and(|f| f == file)
                && fe
                    .ast
                    .decls
                    .get(n.decl)
                    .name()
                    .as_ident()
                    .is_some_and(|s| fe.ast.symbols().as_str(s) == name)
        })
        .map(|n| n.decl)
        .collect()
}

fn main_loc(fe: &FrontEnd<'_, '_>, source: &str, needle: &str) -> Loc {
    let off =
        u32::try_from(source.rfind(needle).unwrap_or_else(|| panic!("missing {needle:?}"))).unwrap();
    fe.sm.loc(fe.main_file.unwrap(), off)
}

fn file_loc(fe: &FrontEnd<'_, '_>, file: &str, source: &str, needle: &str) -> Loc {
    let off =
        u32::try_from(source.rfind(needle).unwrap_or_else(|| panic!("missing {needle:?}"))).unwrap();
    let file_id = fe
        .ast
        .decls
        .ids()
        .filter_map(|d| fe.sm.offset_of(fe.ast.decls.get(d).loc()).map(|(f, _)| f))
        .find(|&fid| Path::new(fe.sm.file_name(fid)).file_name().is_some_and(|f| f == file))
        .unwrap_or_else(|| panic!("missing file {file:?} in SourceManager"));
    fe.sm.loc(file_id, off)
}

fn dep_op_row(
    fe: &FrontEnd<'_, '_>,
    file: &str,
    source: &str,
    needle: &str,
    op_tok: &str,
) -> WrittenRefId {
    let base_off = source.rfind(needle).unwrap_or_else(|| panic!("missing {needle:?}"));
    let tok_off =
        base_off + needle.find(op_tok).unwrap_or_else(|| panic!("missing {op_tok:?} in {needle:?}"));
    let want_off = u32::try_from(tok_off).unwrap();
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, row)| {
            if row.role != RefRole::Operator || row.flags & REF_DEPENDENT == 0 {
                return None;
            }
            let (fid, off) = fe.sm.offset_of(row.range.lo)?;
            let matches_file =
                Path::new(fe.sm.file_name(fid)).file_name().is_some_and(|f| f == file);
            (matches_file && off == want_off).then_some(id)
        })
        .unwrap_or_else(|| {
            panic!("missing dependent Operator row for {op_tok:?} in {needle:?} ({file})")
        })
}

fn first_op_in(fe: &FrontEnd<'_, '_>, file: &str, source: &str, needle: &str, op: OO) -> DeclId {
    let lo =
        u32::try_from(source.rfind(needle).unwrap_or_else(|| panic!("missing {needle:?}"))).unwrap();
    let hi = lo + u32::try_from(needle.len()).unwrap();
    let want = DeclName::operator(op);
    let decl = fe
        .ast
        .decls
        .ids()
        .find(|&d| {
            let r = fe.ast.decls.get(d);
            r.name() == want
                && matches!(r.kind(), DeclKind::Function | DeclKind::FunctionTemplate)
                && fe.sm.offset_of(r.loc()).is_some_and(|(fid, off)| {
                    Path::new(fe.sm.file_name(fid)).file_name().is_some_and(|f| f == file)
                        && off >= lo
                        && off < hi
                })
        })
        .unwrap_or_else(|| panic!("missing {op:?} decl in {needle:?} ({file})"));
    fe.ast.first(decl)
}

fn directive_at(
    fe: &FrontEnd<'_, '_>,
    file: &str,
    source: &str,
    needle: &str,
    tok: &str,
) -> DeclId {
    let base_off = source.rfind(needle).unwrap_or_else(|| panic!("missing {needle:?}"));
    let want_off = u32::try_from(base_off + needle.find(tok).unwrap()).unwrap();
    fe.ast
        .written_refs
        .iter()
        .find_map(|(_, row)| {
            if row.role != RefRole::UsingDirective {
                return None;
            }
            let (fid, off) = fe.sm.offset_of(row.range.lo)?;
            let matches_file =
                Path::new(fe.sm.file_name(fid)).file_name().is_some_and(|f| f == file);
            (matches_file && off == want_off).then_some(row.enclosing).flatten()
        })
        .unwrap_or_else(|| panic!("missing UsingDirective for {needle:?} ({file})"))
}

fn added_rooted(at: Loc, target: &[Symbol]) -> AddedUsingDirective<'_> {
    AddedUsingDirective { at, written: target, rooted: true, target, at_boundary: None }
}

/// Main repro: moving opening 1 of `legacy` (holding `operator==`) to `acme`
/// while retaining opening 2 (`Anchor`). Certifies with early paired
/// `using namespace ::acme;` before `fits`, refuses with late pair after `fits`
/// and without pair, while `projected_ref_owner` and as-written
/// `respell_admissible` continue to return `DependentName`.
#[test]
fn main_repro_early_pair_certifies_and_late_pair_refuses() {
    let pre = "\
namespace legacy { struct Big { unsigned long v; }; bool operator==(unsigned long, const Big &); }
namespace legacy { struct Anchor {}; }
using namespace legacy;
template<class T> bool fits(T n) { return n == static_cast<unsigned>(n); }
int use() { return fits(1UL); }
";
    let early_edited = "\
namespace acme { struct Big { unsigned long v; }; bool operator==(unsigned long, const Big &); }
namespace legacy { struct Anchor {}; }
using namespace legacy;
using namespace ::acme;
template<class T> bool fits(T n) { return n == static_cast<unsigned>(n); }
int use() { return fits(1UL); }
";
    let late_edited = "\
namespace acme { struct Big { unsigned long v; }; bool operator==(unsigned long, const Big &); }
namespace legacy { struct Anchor {}; }
using namespace legacy;
template<class T> bool fits(T n) { return n == static_cast<unsigned>(n); }
using namespace ::acme;
int use() { return fits(1UL); }
";
    let sources = Sources::new("", pre);
    for compat in COMPATS {
        clang_syntax(&sources.0, compat, "-std=c++20", "main.cpp", None);
        clang_syntax(&sources.0, compat, "-std=c++20", "early.cpp", Some(early_edited));
        clang_syntax(&sources.0, compat, "-std=c++20", "late.cpp", Some(late_edited));

        sources.check_with_args(compat, &["-std=c++20"], |fe| {
            let pp = fe.pp.record().unwrap();
            let ops = openings(fe, "main.cpp", "legacy");
            assert_eq!(ops.len(), 2);
            let acme = fe.ast.symbols().intern("acme");
            let op_row = dep_op_row(fe, "main.cpp", pre, "n == static_cast", "==");
            let op_decl = first_op_in(fe, "main.cpp", pre, "bool operator==(", OO::EqualEqual);
            let before_fits = main_loc(fe, pre, "template<class T> bool fits");
            let after_fits = main_loc(fe, pre, "int use()");
            let tu = NsRef::Real(fe.ast.tu);

            // Early pair: certifies with exact projected route through Inserted(0).
            let early = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(before_fits, &[acme])],
            )
            .unwrap();
            let cert = early.dependent_operator_definition_lookup(op_row).unwrap();
            assert_eq!(cert.written_op, OO::EqualEqual);
            assert_eq!(cert.searches.len(), 1);
            let s0 = &cert.searches[0];
            assert_eq!(s0.op, OO::EqualEqual);
            assert!(!s0.rewritten);
            assert!(s0.reversible);
            assert_eq!(s0.scope, Some(tu));
            assert_eq!(s0.candidates.len(), 1);
            let c0 = &s0.candidates[0];
            assert_eq!(c0.decl, op_decl);
            assert!(!c0.direct);
            assert!(matches!(c0.owner, NsRef::New(_)));
            assert_eq!(
                c0.nominations,
                vec![SplitNomination {
                    scope: tu,
                    directive: SplitDirectiveId::Inserted(0),
                    target: c0.owner,
                }]
            );
            assert!(cert.uses_directive(SplitDirectiveId::Inserted(0)));

            // Late pair: added directive appears AFTER `fits`, so candidate is lost.
            let late = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(after_fits, &[acme])],
            )
            .unwrap();
            assert_eq!(
                late.dependent_operator_definition_lookup(op_row),
                Err(R::CandidateLost { op: OO::EqualEqual, decl: op_decl, found: op_decl })
            );

            // No pair: candidate is lost.
            let unpaired =
                RequalSession::with_retained_openings(fe.ast, fe.sm, pp, &[ops[0]], acme, &[])
                    .unwrap();
            assert_eq!(
                unpaired.dependent_operator_definition_lookup(op_row),
                Err(R::CandidateLost { op: OO::EqualEqual, decl: op_decl, found: op_decl })
            );

            // Existing spelling/ownership queries continue to refuse dependent sites
            // with `DependentName` under early, late, and unpaired sessions.
            for session in [&early, &late, &unpaired] {
                assert_eq!(session.projected_ref_owner(op_row), Err(RequalReason::DependentName));
                assert_eq!(
                    respell_admissible(session, op_row, 0, tu, false),
                    Err(RequalReason::DependentName)
                );
            }
        });
    }
}

/// Binary (`+`, `==`), unary (`-`, `!`, `~`, `*`, `++`), and compound-assignment
/// (`+=`) dependent operator forms all certify with early pair and refuse with
/// late pair.
#[test]
fn binary_unary_and_compound_assignment_operators() {
    let pre = "\
namespace legacy {
  struct Big { int v; };
  Big operator+(const Big &, int);
  Big operator-(const Big &);
  bool operator!(const Big &);
  Big operator~(const Big &);
  int operator*(const Big &);
  Big &operator++(Big &);
  Big &operator+=(Big &, int);
}
namespace legacy { struct Anchor {}; }
using namespace legacy;
template<class T> auto add(T x) { return x + 1; }
template<class T> auto neg(T x) { return -x; }
template<class T> auto lnot(T x) { return !x; }
template<class T> auto bnot(T x) { return ~x; }
template<class T> auto deref(T x) { return *x; }
template<class T> auto inc(T x) { return ++x; }
template<class T> auto add_assign(T x) { x += 1; return x; }
int use() {
  int a = 1;
  int *p = &a;
  return add(a) + neg(a) + lnot(a) + bnot(a) + deref(p) + inc(a) + add_assign(a);
}
";
    let edited = pre
        .replacen("namespace legacy {", "namespace acme {", 1)
        .replace(
            "using namespace legacy;\n",
            "using namespace legacy;\nusing namespace ::acme;\n",
        );
    let sources = Sources::new("", pre);
    for compat in COMPATS {
        clang_syntax(&sources.0, compat, "-std=c++20", "main.cpp", None);
        clang_syntax(&sources.0, compat, "-std=c++20", "edited.cpp", Some(&edited));

        sources.check_with_args(compat, &["-std=c++20"], |fe| {
            let pp = fe.pp.record().unwrap();
            let ops = openings(fe, "main.cpp", "legacy");
            let acme = fe.ast.symbols().intern("acme");
            let before_all = main_loc(fe, pre, "template<class T> auto add");
            let after_all = main_loc(fe, pre, "int use()");

            let early = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(before_all, &[acme])],
            )
            .unwrap();
            let late = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(after_all, &[acme])],
            )
            .unwrap();

            let cases = [
                ("return x + 1;", "+", "Big operator+(", OO::Plus),
                ("return -x;", "-", "Big operator-(", OO::Minus),
                ("return !x;", "!", "bool operator!(", OO::Exclaim),
                ("return ~x;", "~", "Big operator~(", OO::Tilde),
                ("return *x;", "*", "int operator*(", OO::Star),
                ("return ++x;", "++", "Big &operator++(", OO::PlusPlus),
                ("x += 1;", "+=", "Big &operator+=(", OO::PlusEqual),
            ];
            for (expr_needle, tok, decl_needle, oo) in cases {
                let row = dep_op_row(fe, "main.cpp", pre, expr_needle, tok);
                let decl = first_op_in(fe, "main.cpp", pre, decl_needle, oo);
                let cert = early.dependent_operator_definition_lookup(row).unwrap();
                assert_eq!(cert.written_op, oo);
                assert_eq!(cert.searches.len(), 1);
                assert_eq!(cert.searches[0].op, oo);
                assert_eq!(cert.searches[0].candidates.len(), 1);
                assert_eq!(cert.searches[0].candidates[0].decl, decl);
                assert!(!cert.searches[0].candidates[0].direct);
                assert!(cert.uses_directive(SplitDirectiveId::Inserted(0)));

                assert_eq!(
                    late.dependent_operator_definition_lookup(row),
                    Err(R::CandidateLost { op: oo, decl, found: decl })
                );
            }
        });
    }
}

/// C++20 rewritten `!=` (with empty `operator!=` lookup and `operator==` as
/// candidate) and `<=>`-synthesized relational operators (`<`, `<=`, `>`, `>=`),
/// compared against C++17 mode where rewrite targets are not searched.
#[test]
fn rewritten_not_equal_and_spaceship_relational_cpp20_vs_cpp17() {
    let ne_pre = "\
namespace legacy { struct Big { unsigned long v; }; bool operator==(unsigned long, const Big &); }
namespace legacy { struct Anchor {}; }
using namespace legacy;
template<class T> bool differs(T n) { return n != static_cast<unsigned>(n); }
int use() { return differs(1UL); }
";
    let ne_early = ne_pre
        .replacen("namespace legacy {", "namespace acme {", 1)
        .replace(
            "using namespace legacy;\n",
            "using namespace legacy;\nusing namespace ::acme;\n",
        );
    let ne_sources = Sources::new("", ne_pre);
    for compat in COMPATS {
        clang_syntax(&ne_sources.0, compat, "-std=c++20", "main.cpp", None);
        clang_syntax(&ne_sources.0, compat, "-std=c++20", "edited20.cpp", Some(&ne_early));
        clang_syntax(&ne_sources.0, compat, "-std=c++17", "main.cpp", None);
        clang_syntax(&ne_sources.0, compat, "-std=c++17", "edited17.cpp", Some(&ne_early));

        // C++20: `!=` searches BOTH `operator!=` (empty) and rewritten `operator==`.
        ne_sources.check_with_args(compat, &["-std=c++20"], |fe| {
            let pp = fe.pp.record().unwrap();
            let ops = openings(fe, "main.cpp", "legacy");
            let acme = fe.ast.symbols().intern("acme");
            let row = dep_op_row(fe, "main.cpp", ne_pre, "n != static_cast", "!=");
            let eq_decl = first_op_in(fe, "main.cpp", ne_pre, "bool operator==(", OO::EqualEqual);
            let before_fn = main_loc(fe, ne_pre, "template<class T> bool differs");
            let after_fn = main_loc(fe, ne_pre, "int use()");

            let early = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(before_fn, &[acme])],
            )
            .unwrap();
            let cert = early.dependent_operator_definition_lookup(row).unwrap();
            assert_eq!(cert.written_op, OO::ExclaimEqual);
            assert_eq!(cert.searches.len(), 2);
            assert_eq!(cert.searches[0].op, OO::ExclaimEqual);
            assert!(!cert.searches[0].rewritten);
            assert!(!cert.searches[0].reversible);
            assert!(cert.searches[0].candidates.is_empty());
            assert_eq!(cert.searches[0].scope, None);

            assert_eq!(cert.searches[1].op, OO::EqualEqual);
            assert!(cert.searches[1].rewritten);
            assert!(cert.searches[1].reversible);
            assert_eq!(cert.searches[1].candidates.len(), 1);
            assert_eq!(cert.searches[1].candidates[0].decl, eq_decl);
            assert!(cert.uses_directive(SplitDirectiveId::Inserted(0)));

            let late = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(after_fn, &[acme])],
            )
            .unwrap();
            assert_eq!(
                late.dependent_operator_definition_lookup(row),
                Err(R::CandidateLost { op: OO::EqualEqual, decl: eq_decl, found: eq_decl })
            );
        });

        // C++17: `!=` searches ONLY `operator!=` (empty); no rewritten `operator==`.
        ne_sources.check_with_args(compat, &["-std=c++17"], |fe| {
            let pp = fe.pp.record().unwrap();
            let ops = openings(fe, "main.cpp", "legacy");
            let acme = fe.ast.symbols().intern("acme");
            let row = dep_op_row(fe, "main.cpp", ne_pre, "n != static_cast", "!=");

            let unpaired =
                RequalSession::with_retained_openings(fe.ast, fe.sm, pp, &[ops[0]], acme, &[])
                    .unwrap();
            let cert = unpaired.dependent_operator_definition_lookup(row).unwrap();
            assert_eq!(cert.written_op, OO::ExclaimEqual);
            assert_eq!(cert.searches.len(), 1);
            assert_eq!(cert.searches[0].op, OO::ExclaimEqual);
            assert!(!cert.searches[0].rewritten);
            assert!(!cert.searches[0].reversible);
            assert!(cert.searches[0].candidates.is_empty());
        });
    }

    // C++20 `<=>`-synthesized relational operators (`<`, `<=`, `>`, `>=`),
    // including a primary `operator<` from another namespace alongside moved `operator<=>`.
    let rel_pre = "\
namespace other { struct Tag {}; bool operator<(unsigned long, const Tag &); }
namespace legacy { struct Big { unsigned long v; }; int operator<=>(unsigned long, const Big &); }
namespace legacy { struct Anchor {}; }
using namespace other;
using namespace legacy;
template<class T> bool lt(T n) { return n < static_cast<unsigned>(n); }
template<class T> bool le(T n) { return n <= static_cast<unsigned>(n); }
template<class T> bool gt(T n) { return n > static_cast<unsigned>(n); }
template<class T> bool ge(T n) { return n >= static_cast<unsigned>(n); }
int use() { return lt(1UL) + le(1UL) + gt(1UL) + ge(1UL); }
";
    let rel_early = rel_pre
        .replacen("namespace legacy {", "namespace acme {", 1)
        .replace(
            "using namespace legacy;\n",
            "using namespace legacy;\nusing namespace ::acme;\n",
        );
    let rel_sources = Sources::new("", rel_pre);
    for compat in COMPATS {
        clang_syntax(&rel_sources.0, compat, "-std=c++20", "main.cpp", None);
        clang_syntax(&rel_sources.0, compat, "-std=c++20", "edited.cpp", Some(&rel_early));

        rel_sources.check_with_args(compat, &["-std=c++20"], |fe| {
            let pp = fe.pp.record().unwrap();
            let ops = openings(fe, "main.cpp", "legacy");
            let acme = fe.ast.symbols().intern("acme");
            let lt_decl = first_op_in(fe, "main.cpp", rel_pre, "bool operator<(", OO::Less);
            let sp_decl = first_op_in(fe, "main.cpp", rel_pre, "int operator<=>(", OO::Spaceship);
            let other_dir = directive_at(fe, "main.cpp", rel_pre, "using namespace other;", "other");
            let before_fn = main_loc(fe, rel_pre, "template<class T> bool lt");
            let after_fn = main_loc(fe, rel_pre, "int use()");

            let early = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(before_fn, &[acme])],
            )
            .unwrap();
            let late = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(after_fn, &[acme])],
            )
            .unwrap();

            for (needle, tok, oo, has_primary) in [
                ("n < static_cast", "<", OO::Less, true),
                ("n <= static_cast", "<=", OO::LessEqual, false),
                ("n > static_cast", ">", OO::Greater, false),
                ("n >= static_cast", ">=", OO::GreaterEqual, false),
            ] {
                let row = dep_op_row(fe, "main.cpp", rel_pre, needle, tok);
                let cert = early.dependent_operator_definition_lookup(row).unwrap();
                assert_eq!(cert.written_op, oo);
                assert_eq!(cert.searches.len(), 2);
                assert_eq!(cert.searches[0].op, oo);
                assert!(!cert.searches[0].rewritten);
                if has_primary {
                    assert_eq!(cert.searches[0].candidates.len(), 1);
                    assert_eq!(cert.searches[0].candidates[0].decl, lt_decl);
                    assert_eq!(
                        cert.searches[0].candidates[0].nominations[0].directive,
                        SplitDirectiveId::Written(other_dir)
                    );
                } else {
                    assert!(cert.searches[0].candidates.is_empty());
                }
                assert_eq!(cert.searches[1].op, OO::Spaceship);
                assert!(cert.searches[1].rewritten);
                assert!(cert.searches[1].reversible);
                assert_eq!(cert.searches[1].candidates.len(), 1);
                assert_eq!(cert.searches[1].candidates[0].decl, sp_decl);
                assert_eq!(
                    cert.searches[1].candidates[0].nominations[0].directive,
                    SplitDirectiveId::Inserted(0)
                );

                assert_eq!(
                    late.dependent_operator_definition_lookup(row),
                    Err(R::CandidateLost { op: OO::Spaceship, decl: sp_decl, found: sp_decl })
                );
            }
        });
    }
}

/// C++20 `[over.match.oper]/4` rewrite-target suppression: splitting
/// `operator==` away from a corresponding `operator!=` in the same namespace
/// changes whether `operator==` is a rewrite target and refuses with
/// `RewriteTargetChanged` in C++20 (while C++17 has no rewrites and certifies).
#[test]
fn cpp20_rewrite_target_suppression_change_refuses() {
    let pre = "\
namespace legacy {
  struct Big { unsigned long v; };
  bool operator==(unsigned long, const Big &);
}
namespace legacy {
  bool operator!=(unsigned long, const Big &);
}
using namespace legacy;
template<class T> bool cmp(T n) { return n == static_cast<unsigned>(n); }
int use() { return cmp(1UL); }
";
    let sources = Sources::new("", pre);
    for compat in COMPATS {
        clang_syntax(&sources.0, compat, "-std=c++20", "main.cpp", None);
        clang_syntax(&sources.0, compat, "-std=c++17", "main.cpp", None);

        sources.check_with_args(compat, &["-std=c++20"], |fe| {
            let pp = fe.pp.record().unwrap();
            let ops = openings(fe, "main.cpp", "legacy");
            let acme = fe.ast.symbols().intern("acme");
            let row = dep_op_row(fe, "main.cpp", pre, "n == static_cast", "==");
            let eq_decl = first_op_in(fe, "main.cpp", pre, "bool operator==(", OO::EqualEqual);
            let before_fn = main_loc(fe, pre, "template<class T> bool cmp");

            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(before_fn, &[acme])],
            )
            .unwrap();
            assert_eq!(
                session.dependent_operator_definition_lookup(row),
                Err(R::RewriteTargetChanged { eq: eq_decl })
            );
        });

        sources.check_with_args(compat, &["-std=c++17"], |fe| {
            let pp = fe.pp.record().unwrap();
            let ops = openings(fe, "main.cpp", "legacy");
            let acme = fe.ast.symbols().intern("acme");
            let row = dep_op_row(fe, "main.cpp", pre, "n == static_cast", "==");
            let before_fn = main_loc(fe, pre, "template<class T> bool cmp");

            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(before_fn, &[acme])],
            )
            .unwrap();
            let cert = session.dependent_operator_definition_lookup(row).unwrap();
            assert!(!cert.searches[0].reversible);
            assert_eq!(cert.searches[0].candidates.len(), 1);
        });
    }
}

/// Candidate set with two candidates from different namespaces (both two
/// directives `Written` + `Inserted`, and direct-in-TU + `Inserted`), proving
/// independent per-candidate provenance.
#[test]
fn two_candidates_from_different_namespaces_keep_distinct_provenance() {
    let pre = "\
struct GlobalTag {};
int operator+(int, GlobalTag);
namespace other { struct OtherTag {}; int operator+(int, OtherTag); }
namespace legacy { struct Big {}; int operator+(int, Big); }
namespace legacy { struct Anchor {}; }
using namespace other;
using namespace legacy;
template<class T> auto sum(T x) { return x + 1; }
int use() { return sum(1); }
";
    let edited = pre
        .replacen("namespace legacy {", "namespace acme {", 1)
        .replace(
            "using namespace legacy;\n",
            "using namespace legacy;\nusing namespace ::acme;\n",
        );
    let sources = Sources::new("", pre);
    for compat in COMPATS {
        clang_syntax(&sources.0, compat, "-std=c++20", "main.cpp", None);
        clang_syntax(&sources.0, compat, "-std=c++20", "edited.cpp", Some(&edited));

        sources.check_with_args(compat, &["-std=c++20"], |fe| {
            let pp = fe.pp.record().unwrap();
            let ops = openings(fe, "main.cpp", "legacy");
            let acme = fe.ast.symbols().intern("acme");
            let row = dep_op_row(fe, "main.cpp", pre, "x + 1", "+");
            let global_op = first_op_in(fe, "main.cpp", pre, "int operator+(int, GlobalTag)", OO::Plus);
            let other_op = first_op_in(fe, "main.cpp", pre, "int operator+(int, OtherTag)", OO::Plus);
            let legacy_op = first_op_in(fe, "main.cpp", pre, "int operator+(int, Big)", OO::Plus);
            let other_dir = directive_at(fe, "main.cpp", pre, "using namespace other;", "other");
            let before_fn = main_loc(fe, pre, "template<class T> auto sum");
            let tu = NsRef::Real(fe.ast.tu);

            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(before_fn, &[acme])],
            )
            .unwrap();
            let cert = session.dependent_operator_definition_lookup(row).unwrap();
            assert_eq!(cert.searches.len(), 1);
            let cands = &cert.searches[0].candidates;
            assert_eq!(cands.len(), 3);

            let c_global = cands.iter().find(|c| c.decl == global_op).unwrap();
            assert!(c_global.direct);
            assert_eq!(c_global.owner, tu);
            assert!(c_global.nominations.is_empty());

            let c_other = cands.iter().find(|c| c.decl == other_op).unwrap();
            assert!(!c_other.direct);
            assert!(matches!(c_other.owner, NsRef::Real(_)));
            assert_eq!(
                c_other.nominations,
                vec![SplitNomination {
                    scope: tu,
                    directive: SplitDirectiveId::Written(other_dir),
                    target: c_other.owner,
                }]
            );

            let c_moved = cands.iter().find(|c| c.decl == legacy_op).unwrap();
            assert!(!c_moved.direct);
            assert!(matches!(c_moved.owner, NsRef::New(_)));
            assert_eq!(
                c_moved.nominations,
                vec![SplitNomination {
                    scope: tu,
                    directive: SplitDirectiveId::Inserted(0),
                    target: c_moved.owner,
                }]
            );
        });
    }
}

/// Refuses when the projection drops a candidate (`CandidateLost`, including
/// `[namespace.udir]/2` hiding when a retained sibling shadows the moved
/// candidate) OR gains a candidate (`CandidateGained`).
#[test]
fn dropped_and_gained_candidates_refuse() {
    let gain_pre = "\
namespace legacy { struct Big { unsigned long v; }; bool operator==(unsigned long, const Big &); }
namespace legacy { struct Anchor {}; }
namespace extra { struct Extra {}; bool operator==(unsigned long, const Extra &); }
using namespace legacy;
template<class T> bool fits(T n) { return n == static_cast<unsigned>(n); }
int use() { return fits(1UL); }
";
    let gain_sources = Sources::new("", gain_pre);
    for compat in COMPATS {
        clang_syntax(&gain_sources.0, compat, "-std=c++20", "main.cpp", None);

        gain_sources.check_with_args(compat, &["-std=c++20"], |fe| {
            let pp = fe.pp.record().unwrap();
            let ops = openings(fe, "main.cpp", "legacy");
            let acme = fe.ast.symbols().intern("acme");
            let extra = fe.ast.symbols().intern("extra");
            let row = dep_op_row(fe, "main.cpp", gain_pre, "n == static_cast", "==");
            let legacy_op =
                first_op_in(fe, "main.cpp", gain_pre, "bool operator==(unsigned long, const Big &)", OO::EqualEqual);
            let extra_op =
                first_op_in(fe, "main.cpp", gain_pre, "bool operator==(unsigned long, const Extra &)", OO::EqualEqual);
            let before_fn = main_loc(fe, gain_pre, "template<class T> bool fits");

            // Dropped candidate (no pair): CandidateLost.
            let dropped =
                RequalSession::with_retained_openings(fe.ast, fe.sm, pp, &[ops[0]], acme, &[])
                    .unwrap();
            assert_eq!(
                dropped.dependent_operator_definition_lookup(row),
                Err(R::CandidateLost { op: OO::EqualEqual, decl: legacy_op, found: legacy_op })
            );

            // Gained candidate (early pair + extra directive exposing `extra::operator==`): CandidateGained.
            let gained = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(before_fn, &[acme]), added_rooted(before_fn, &[extra])],
            )
            .unwrap();
            assert_eq!(
                gained.dependent_operator_definition_lookup(row),
                Err(R::CandidateGained { op: OO::EqualEqual, decl: extra_op, found: extra_op })
            );
        });
    }

    // `[namespace.udir]/2` hiding: template inside retained `legacy` opening 2,
    // which keeps `operator==(Stay)` while opening 1's `operator==(Moved)` moves
    // to `acme`. Even with `using namespace ::acme;` inside `legacy` before
    // `fits`, `acme` is nominated at global scope (nearest common ancestor) and
    // is shadowed by `legacy::operator==(Stay)` -> `CandidateLost`.
    let hide_pre = "\
namespace legacy { struct Moved {}; bool operator==(unsigned long, const Moved &); }
namespace legacy {
  struct Stay {};
  bool operator==(unsigned long, const Stay &);
  template<class T> bool fits(T n) { return n == static_cast<unsigned>(n); }
}
int use() { return legacy::fits(1UL); }
";
    let hide_sources = Sources::new("", hide_pre);
    for compat in COMPATS {
        clang_syntax(&hide_sources.0, compat, "-std=c++20", "main.cpp", None);

        hide_sources.check_with_args(compat, &["-std=c++20"], |fe| {
            let pp = fe.pp.record().unwrap();
            let ops = openings(fe, "main.cpp", "legacy");
            let acme = fe.ast.symbols().intern("acme");
            let row = dep_op_row(fe, "main.cpp", hide_pre, "n == static_cast", "==");
            let moved_op =
                first_op_in(fe, "main.cpp", hide_pre, "bool operator==(unsigned long, const Moved &)", OO::EqualEqual);
            let before_fn = main_loc(fe, hide_pre, "template<class T> bool fits");

            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(before_fn, &[acme])],
            )
            .unwrap();
            assert_eq!(
                session.dependent_operator_definition_lookup(row),
                Err(R::CandidateLost { op: OO::EqualEqual, decl: moved_op, found: moved_op })
            );
        });
    }
}

/// Cross-TU late-include control: two observer TUs share `legacy_op.h`,
/// `fixed.h`, `route.h`, and `fits.h`. `tu_early.cpp` includes `route.h`
/// before `fits.h` and certifies; `tu_late.cpp` includes `route.h` after
/// `fits.h` and refuses with `CandidateLost`.
#[test]
fn cross_tu_per_observer_inclusion_order_certifies_early_and_refuses_late() {
    let legacy_op_h = "\
namespace legacy { struct Big { unsigned long v; }; bool operator==(unsigned long, const Big &); }
namespace legacy { struct Anchor {}; }
";
    let fixed_h = "\
#include \"legacy_op.h\"
using namespace legacy;
";
    let route_h = "\
struct RouteAnchor {};
";
    let fits_h = "\
template<class T> bool fits(T n) { return n == static_cast<unsigned>(n); }
";
    let tu_early = "\
#include \"fixed.h\"
#include \"route.h\"
#include \"fits.h\"
int use_early() { return fits(1UL); }
";
    let tu_late = "\
#include \"fixed.h\"
#include \"fits.h\"
#include \"route.h\"
int use_late() { return fits(1UL); }
";

    let early_sources = Sources::new("", tu_early);
    std::fs::write(early_sources.0.join("legacy_op.h"), legacy_op_h).unwrap();
    std::fs::write(early_sources.0.join("fixed.h"), fixed_h).unwrap();
    std::fs::write(early_sources.0.join("route.h"), route_h).unwrap();
    std::fs::write(early_sources.0.join("fits.h"), fits_h).unwrap();

    let late_sources = Sources::new("", tu_late);
    std::fs::write(late_sources.0.join("legacy_op.h"), legacy_op_h).unwrap();
    std::fs::write(late_sources.0.join("fixed.h"), fixed_h).unwrap();
    std::fs::write(late_sources.0.join("route.h"), route_h).unwrap();
    std::fs::write(late_sources.0.join("fits.h"), fits_h).unwrap();

    // Edited headers for clang compile checks (both TUs compile cleanly).
    let edited_early = Sources::new("", tu_early);
    let legacy_op_edited = legacy_op_h.replacen("namespace legacy {", "namespace acme {", 1);
    let route_edited = "using namespace ::acme;\nstruct RouteAnchor {};\n";
    std::fs::write(edited_early.0.join("legacy_op.h"), &legacy_op_edited).unwrap();
    std::fs::write(edited_early.0.join("fixed.h"), fixed_h).unwrap();
    std::fs::write(edited_early.0.join("route.h"), route_edited).unwrap();
    std::fs::write(edited_early.0.join("fits.h"), fits_h).unwrap();
    std::fs::write(edited_early.0.join("late.cpp"), tu_late).unwrap();

    for compat in COMPATS {
        clang_syntax(&early_sources.0, compat, "-std=c++20", "main.cpp", None);
        clang_syntax(&late_sources.0, compat, "-std=c++20", "main.cpp", None);
        clang_syntax(&edited_early.0, compat, "-std=c++20", "main.cpp", None);
        clang_syntax(&edited_early.0, compat, "-std=c++20", "late.cpp", None);

        // Observer TU 1 (`route.h` before `fits.h`): certifies!
        early_sources.check_with_args(compat, &["-std=c++20"], |fe| {
            let pp = fe.pp.record().unwrap();
            let ops = openings(fe, "legacy_op.h", "legacy");
            assert_eq!(ops.len(), 2);
            let acme = fe.ast.symbols().intern("acme");
            let route_at = file_loc(fe, "route.h", route_h, "struct RouteAnchor");
            let op_row = dep_op_row(fe, "fits.h", fits_h, "n == static_cast", "==");
            let op_decl = first_op_in(fe, "legacy_op.h", legacy_op_h, "bool operator==(", OO::EqualEqual);

            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(route_at, &[acme])],
            )
            .unwrap();
            let cert = session.dependent_operator_definition_lookup(op_row).unwrap();
            assert_eq!(cert.searches.len(), 1);
            assert_eq!(cert.searches[0].candidates.len(), 1);
            assert_eq!(cert.searches[0].candidates[0].decl, op_decl);
            assert!(cert.uses_directive(SplitDirectiveId::Inserted(0)));
        });

        // Observer TU 2 (`route.h` after `fits.h`): refuses CandidateLost!
        late_sources.check_with_args(compat, &["-std=c++20"], |fe| {
            let pp = fe.pp.record().unwrap();
            let ops = openings(fe, "legacy_op.h", "legacy");
            assert_eq!(ops.len(), 2);
            let acme = fe.ast.symbols().intern("acme");
            let route_at = file_loc(fe, "route.h", route_h, "struct RouteAnchor");
            let op_row = dep_op_row(fe, "fits.h", fits_h, "n == static_cast", "==");
            let op_decl = first_op_in(fe, "legacy_op.h", legacy_op_h, "bool operator==(", OO::EqualEqual);

            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(route_at, &[acme])],
            )
            .unwrap();
            assert_eq!(
                session.dependent_operator_definition_lookup(op_row),
                Err(R::CandidateLost { op: OO::EqualEqual, decl: op_decl, found: op_decl })
            );
        });
    }
}

/// `[over.match.oper]/3.2` ignores member functions in non-member unqualified
/// operator lookup, including a shadowing member `operator==` in an enclosing
/// class and a dependent base class.
#[test]
fn enclosing_member_operator_and_dependent_base_are_ignored() {
    let pre = "\
namespace legacy { struct Big { unsigned long v; }; bool operator==(unsigned long, const Big &); }
namespace legacy { struct Anchor {}; }
using namespace legacy;
struct Holder {
  bool operator==(const Holder &) const;
  template<class T> bool check(T n) { return n == static_cast<unsigned>(n); }
};
template<class B>
struct Derived : B {
  bool operator==(const Derived &) const;
  template<class T> bool check_dep(T n) { return n == static_cast<unsigned>(n); }
};
struct EmptyBase {};
int use(Holder h, Derived<EmptyBase> d) { return h.check(1UL) + d.check_dep(1UL); }
";
    let edited = pre
        .replacen("namespace legacy {", "namespace acme {", 1)
        .replace(
            "using namespace legacy;\n",
            "using namespace legacy;\nusing namespace ::acme;\n",
        );
    let sources = Sources::new("", pre);
    for compat in COMPATS {
        clang_syntax(&sources.0, compat, "-std=c++20", "main.cpp", None);
        clang_syntax(&sources.0, compat, "-std=c++20", "edited.cpp", Some(&edited));

        sources.check_with_args(compat, &["-std=c++20"], |fe| {
            let pp = fe.pp.record().unwrap();
            let ops = openings(fe, "main.cpp", "legacy");
            let acme = fe.ast.symbols().intern("acme");
            let op_decl = first_op_in(
                fe,
                "main.cpp",
                pre,
                "bool operator==(unsigned long, const Big &)",
                OO::EqualEqual,
            );
            let before_holder = main_loc(fe, pre, "struct Holder");
            let after_all = main_loc(fe, pre, "struct EmptyBase");
            let row_holder =
                dep_op_row(fe, "main.cpp", pre, "check(T n) { return n == static_cast", "==");
            let row_dep =
                dep_op_row(fe, "main.cpp", pre, "check_dep(T n) { return n == static_cast", "==");

            let early = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(before_holder, &[acme])],
            )
            .unwrap();
            let late = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(after_all, &[acme])],
            )
            .unwrap();

            for row in [row_holder, row_dep] {
                let cert = early.dependent_operator_definition_lookup(row).unwrap();
                assert_eq!(cert.searches.len(), 1);
                assert_eq!(cert.searches[0].candidates.len(), 1);
                assert_eq!(cert.searches[0].candidates[0].decl, op_decl);
                assert!(cert.uses_directive(SplitDirectiveId::Inserted(0)));

                assert_eq!(
                    late.dependent_operator_definition_lookup(row),
                    Err(R::CandidateLost { op: OO::EqualEqual, decl: op_decl, found: op_decl })
                );
            }
        });
    }
}

/// Guarded directive pair (`with_split_directive_pair` / `SplitGuardedImport`),
/// non-split session, non-dependent / member-only / invalid rows, macro site,
/// and split-redeclaration refusals.
#[test]
fn guarded_pair_and_typed_eligibility_refusals() {
    let pre = "\
#define DEP_EQ(a, b) ((a) == (b))
namespace legacy::sub { struct Big { unsigned long v; }; bool operator==(unsigned long, const Big &); }
namespace legacy::sub { struct Anchor {}; }
using namespace legacy;
using namespace sub;
struct Box { int x; };
template<class T> bool fits(T n) { return n == static_cast<unsigned>(n); }
template<class T> bool assign_only(T &a, T b) { a = b; return true; }
template<class T> bool macro_fits(T n) { return DEP_EQ(n, static_cast<unsigned>(n)); }
bool nondep(unsigned long a, const legacy::sub::Big &b) { return a == b; }
int use(int a) { return fits(1UL) + assign_only(a, a) + macro_fits(1UL); }
";
    let sources = Sources::new("", pre);
    for compat in COMPATS {
        clang_syntax(&sources.0, compat, "-std=c++20", "main.cpp", None);

        sources.check_with_args(compat, &["-std=c++20"], |fe| {
            let pp = fe.pp.record().unwrap();
            let legacy_ops = openings(fe, "main.cpp", "legacy");
            assert_eq!(legacy_ops.len(), 2);
            let legacy_sym = fe.ast.symbols().intern("legacy");
            let sub_sym = fe.ast.symbols().intern("sub");
            let acme_sym = fe.ast.symbols().intern("acme");
            let sub_dir = directive_at(fe, "main.cpp", pre, "using namespace sub;", "sub");
            let op_decl = first_op_in(fe, "main.cpp", pre, "bool operator==(", OO::EqualEqual);
            let fits_row = dep_op_row(fe, "main.cpp", pre, "return n == static_cast", "==");
            let assign_row = dep_op_row(fe, "main.cpp", pre, "a = b;", "=");
            let before_fits = main_loc(fe, pre, "template<class T> bool fits");
            let after_fits = main_loc(fe, pre, "int use(");

            // 1. Non-split session refuses with `NotSplitSession`.
            let plain = RequalSession::new(fe.ast, fe.sm, pp, &NsCounterfactual::NONE);
            assert_eq!(plain.dependent_operator_definition_lookup(fits_row), Err(R::NotSplitSession));

            // 2. `with_split_directive_pair` with early `SplitGuardedImport` certifies
            //    and records `SplitDirectiveId::Guarded(guard_id)`.
            let guard_id: u64 = 0x5209;
            let segs = [OpeningWrapSegment {
                opening: legacy_ops[0],
                start: None,
                end: None,
                side: SplitSide::Moved,
            }];
            let early_guarded = RequalSession::with_split_directive_pair(
                fe.ast,
                fe.sm,
                pp,
                (&[legacy_ops[0]], &segs),
                acme_sym,
                &[],
                SplitDirectivePair {
                    retained_directive: sub_dir,
                    retained: &[legacy_sym, sub_sym],
                    guard: Some(SplitGuardedImport {
                        at: before_fits,
                        target: &[acme_sym, sub_sym],
                        id: guard_id,
                    }),
                },
            )
            .unwrap();
            let cert = early_guarded.dependent_operator_definition_lookup(fits_row).unwrap();
            assert_eq!(cert.searches.len(), 1);
            assert_eq!(cert.searches[0].candidates.len(), 1);
            assert_eq!(cert.searches[0].candidates[0].decl, op_decl);
            assert!(cert.uses_directive(SplitDirectiveId::Guarded(guard_id)));

            // Late `SplitGuardedImport` refuses `CandidateLost`.
            let late_guarded = RequalSession::with_split_directive_pair(
                fe.ast,
                fe.sm,
                pp,
                (&[legacy_ops[0]], &segs),
                acme_sym,
                &[],
                SplitDirectivePair {
                    retained_directive: sub_dir,
                    retained: &[legacy_sym, sub_sym],
                    guard: Some(SplitGuardedImport {
                        at: after_fits,
                        target: &[acme_sym, sub_sym],
                        id: guard_id,
                    }),
                },
            )
            .unwrap();
            assert_eq!(
                late_guarded.dependent_operator_definition_lookup(fits_row),
                Err(R::CandidateLost { op: OO::EqualEqual, decl: op_decl, found: op_decl })
            );

            // 3. Member-only dependent operator (`=`) refuses `NotDependentOperator`.
            assert_eq!(
                early_guarded.dependent_operator_definition_lookup(assign_row),
                Err(R::NotDependentOperator)
            );

            // 4. Non-operator WrittenRefId (e.g. a UsingDirective row) refuses `NotDependentOperator`.
            let non_op_row = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, row)| (row.role == RefRole::UsingDirective).then_some(id))
                .unwrap();
            assert_eq!(
                early_guarded.dependent_operator_definition_lookup(non_op_row),
                Err(R::NotDependentOperator)
            );

            // 5. Non-dependent operator row refuses `NotDependentOperator`.
            let nondep_off =
                u32::try_from(pre.rfind("return a == b;").unwrap() + "return a ".len()).unwrap();
            let nondep_row = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, row)| {
                    (row.role == RefRole::Operator
                        && row.flags & REF_DEPENDENT == 0
                        && fe.sm.offset_of(row.range.lo).is_some_and(|(_, o)| o == nondep_off))
                    .then_some(id)
                })
                .unwrap();
            assert_eq!(
                early_guarded.dependent_operator_definition_lookup(nondep_row),
                Err(R::NotDependentOperator)
            );

            // 6. Macro-expanded dependent operator refuses `NoEvidence(InsideMacroInvocation)`.
            let macro_row = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, row)| {
                    (row.role == RefRole::Operator
                        && row.flags & REF_DEPENDENT != 0
                        && !row.range.lo.is_file())
                    .then_some(id)
                })
                .unwrap();
            assert_eq!(
                early_guarded.dependent_operator_definition_lookup(macro_row),
                Err(R::NoEvidence(RequalReason::InsideMacroInvocation))
            );
        });
    }

    // 7. Split redeclaration of the operator function across `Retained` and `Moved`
    //    refuses with `NoEvidence(QualifierUnstable)`.
    let split_redecl_pre = "\
namespace legacy { struct Big { unsigned long v; }; bool operator==(unsigned long, const Big &); }
namespace legacy { bool operator==(unsigned long, const Big &) { return false; } }
using namespace legacy;
template<class T> bool fits(T n) { return n == static_cast<unsigned>(n); }
int use() { return fits(1UL); }
";
    let sr_sources = Sources::new("", split_redecl_pre);
    for compat in COMPATS {
        clang_syntax(&sr_sources.0, compat, "-std=c++20", "main.cpp", None);
        sr_sources.check_with_args(compat, &["-std=c++20"], |fe| {
            let pp = fe.pp.record().unwrap();
            let ops = openings(fe, "main.cpp", "legacy");
            let acme = fe.ast.symbols().intern("acme");
            let row = dep_op_row(fe, "main.cpp", split_redecl_pre, "n == static_cast", "==");
            let before_fn = main_loc(fe, split_redecl_pre, "template<class T> bool fits");

            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                pp,
                &[ops[0]],
                acme,
                &[added_rooted(before_fn, &[acme])],
            )
            .unwrap();
            assert_eq!(
                session.dependent_operator_definition_lookup(row),
                Err(R::NoEvidence(RequalReason::QualifierUnstable))
            );
        });
    }
}
