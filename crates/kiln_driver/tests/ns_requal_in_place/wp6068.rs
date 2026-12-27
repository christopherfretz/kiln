//! A new root whose name already names a namespace in the enclosing scope
//! (WP-6068): the split road and the in-place road, each spelling the session
//! returns, and the edited unit.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{QualLink, REF_BUILTIN};
use kiln_driver::{
    MemberDeclaratorForm, OpeningWrapSegment, PlacementOptions, SplitDirectivePair,
    SplitDirectiveRespelling, SplitGuardedImport, SplitSide, rename_rule_plan, respell_admissible,
    respell_admissible_projected, respell_member_declarator_admissible,
    respell_member_declarator_in_place, respell_namespace_declarator_admissible,
    respell_namespace_declarator_in_place,
};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::*;

/// A program of several files, the rename rule, and the units to parse, each
/// with its extra arguments.
#[derive(Clone)]
struct Program {
    files: BTreeMap<String, String>,
    rule: (String, String),
    units: Vec<(String, Vec<String>)>,
}

/// One edit of a file: the bytes replaced and the new text.
type Edits = BTreeMap<(String, usize, usize), Vec<String>>;

/// What the two roads said about one unit.
#[derive(Default)]
struct Outcome {
    log: String,
    session_refused: bool,
    /// Each written name that does not keep its meaning, with its new
    /// qualifier or the reason there is none.
    answers: Vec<String>,
    /// The same for the qualified declarators, on the in-place road.
    in_place: Vec<String>,
    edits: Edits,
}

fn site(fe: &FrontEnd<'_, '_>, loc: Loc) -> Option<(String, usize)> {
    let (file, offset) = fe.sm.offset_of(fe.sm.spelling_loc(loc))?;
    let name = Path::new(fe.sm.file_name(file)).file_name()?.to_string_lossy().into_owned();
    Some((name, usize::try_from(offset).ok()?))
}

/// The qualifier components of `row`, outermost first, and whether a `::`
/// is written before them.
fn components(fe: &FrontEnd<'_, '_>, row: WrittenRefId) -> (Vec<WrittenRefId>, bool) {
    let refs = &fe.ast.written_refs;
    let mut chain = Vec::new();
    let mut at = row;
    loop {
        match refs.get(at).qualifier.link() {
            QualLink::Entry(next) => {
                chain.push(next);
                at = next;
            }
            link => {
                chain.reverse();
                return (chain, link == QualLink::Global);
            }
        }
    }
}

fn spelled(fe: &FrontEnd<'_, '_>, path: &[Symbol]) -> String {
    path.iter().map(|s| fe.ast.symbols().as_str(*s)).collect::<Vec<_>>().join("::")
}

#[allow(clippy::too_many_lines)]
fn judge(fe: &FrontEnd<'_, '_>, program: &Program) -> Outcome {
    let mut out = Outcome::default();
    let ast = fe.ast;
    let syms = |p: &str| p.split("::").map(|n| ast.symbols().intern(n)).collect::<Vec<_>>();
    let (from, to) = (syms(&program.rule.0), syms(&program.rule.1));
    let plan = rename_rule_plan(ast, fe.sm, &from, &to).expect("plan");
    let pp = fe.pp.record().unwrap();
    let refs = &ast.written_refs;
    let mut nns_used = std::collections::HashSet::new();
    for (_, r) in refs.iter() {
        if let QualLink::Entry(q) = r.qualifier.link() {
            nns_used.insert(q);
        }
    }
    // Each written name is judged at its innermost component that is a member
    // of a namespace: `legacy::X` in `legacy::X::m`.
    let is_namespace = |row: WrittenRefId| {
        refs.get(row).entity.is_some_and(|e| {
            matches!(ast.decls.get(e).kind(), DeclKind::Namespace | DeclKind::NamespaceAlias)
        })
    };
    let rows: Vec<_> = refs
        .iter()
        .filter(|(id, r)| {
            let namespace_qualifier = nns_used.contains(id) && is_namespace(*id);
            let declared_name = r.role == RefRole::Redecl && r.qualifier.link() == QualLink::None;
            let other_lookup = matches!(
                r.role,
                RefRole::Member | RefRole::MemInit | RefRole::Label | RefRole::Designator
            );
            let judged = !namespace_qualifier && !declared_name && !other_lookup;
            judged && components(fe, *id).0.iter().all(|&c| is_namespace(c))
        })
        .map(|(id, _)| id)
        .collect();
    let split = RequalSession::with_nested_split_segments(
        ast,
        fe.sm,
        pp,
        plan.root,
        &plan.edited_openings,
        &plan.segments,
        plan.new_name,
        &[],
    );
    match &split {
        Err(refusal) => {
            let at = refusal.boundary.and_then(|at| site(fe, at));
            writeln!(out.log, "SPLIT REFUSED {:?} at {at:?}", refusal.reason).unwrap();
            out.session_refused = true;
        }
        Ok(session) => {
            for header in session.renamed_headers() {
                let (file, at) = site(fe, header.site).unwrap();
                let old = ast.decls.get(plan.root).name().as_ident().unwrap();
                let end = at + ast.symbols().as_str(old).len();
                let new = ast.symbols().as_str(plan.new_name).to_owned();
                out.edits.entry((file, at, end)).or_default().push(new);
            }
            for &row in &rows {
                judge_row(fe, program, session, row, &mut out);
            }
            for (row, r) in refs.iter() {
                if r.role != RefRole::Redecl || r.qualifier.link() == QualLink::None {
                    continue;
                }
                let namespaces = components(fe, row).0.iter().filter(|&&c| is_namespace(c)).count();
                let namespaces = u8::try_from(namespaces).unwrap();
                let show = |r: Result<kiln_driver::MemberDeclaratorEdit, RequalReason>| match r {
                    Ok(edit) => format!("ok {}", spelled(fe, &edit.namespace_prefix)),
                    Err(reason) => format!("{reason:?}"),
                };
                let owner = r.entity.map(|e| session.projected_owner(e));
                let (ns, member) = match owner {
                    Some(Ok(target)) => {
                        let form = MemberDeclaratorForm::Unrooted;
                        (
                            show(respell_namespace_declarator_admissible(
                                session, row, namespaces, target, form,
                            )),
                            show(respell_member_declarator_admissible(
                                session, row, namespaces, target, form,
                            )),
                        )
                    }
                    other => (format!("no owner {other:?}"), String::new()),
                };
                let at = site(fe, r.range.lo);
                writeln!(out.log, "DECLARATOR {at:?}: namespace {ns}; member {member}").unwrap();
            }
        }
    }
    // The in-place road: each qualified declarator of a definition.
    let base = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
    for (row, r) in refs.iter() {
        if r.role != RefRole::Redecl || r.qualifier.link() == QualLink::None {
            continue;
        }
        let at = site(fe, r.range.lo);
        let ns = respell_namespace_declarator_in_place(
            &base,
            row,
            &plan.edited_openings,
            plan.new_name,
            MemberDeclaratorForm::Unrooted,
        );
        let member = respell_member_declarator_in_place(
            &base,
            row,
            &plan.edited_openings,
            plan.new_name,
            MemberDeclaratorForm::Unrooted,
        );
        let path = respell_out_of_line_in_place(&base, row, &plan.edited_openings, plan.new_name);
        let member_name = r
            .entity
            .is_some_and(|e| ast.decls.get(e).ctx().is_some_and(|c| ast.decls.record(c).is_some()));
        let best = if member_name { &member } else { &ns };
        out.in_place.push(match best {
            Ok(edit) => format!("ok {}", spelled(fe, &edit.declarator.namespace_prefix)),
            Err(reason) => format!("{reason:?}"),
        });
        let show = |r: Result<kiln_driver::InPlaceMemberDeclaratorEdit, RequalReason>| match r {
            Ok(edit) => format!("ok {}", spelled(fe, &edit.declarator.namespace_prefix)),
            Err(reason) => format!("{reason:?}"),
        };
        writeln!(
            out.log,
            "IN PLACE {at:?}: out-of-line {}; namespace {}; member {}",
            path.map_or_else(|e| format!("{e:?}"), |p| format!("ok {}", spelled(fe, &p))),
            show(ns),
            show(member)
        )
        .unwrap();
    }
    out
}

fn judge_row(
    fe: &FrontEnd<'_, '_>,
    program: &Program,
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
    out: &mut Outcome,
) {
    let ast = fe.ast;
    let refs = &ast.written_refs;
    let r = refs.get(row);
    let (chain, rooted) = components(fe, row);
    let first = chain.first().map_or(r.range.lo, |&c| refs.get(c).range.lo);
    let (Some((file, start)), Some((_, name)), Some((_, end))) =
        (site(fe, first), site(fe, r.range.lo), site(fe, r.range.hi))
    else {
        return;
    };
    let Some(text) = program.files.get(&file) else { return };
    let old = text.get(start..end).unwrap_or("?").to_owned();
    let line = text[..start].matches('\n').count() + 1;
    let builtin = if r.flags & REF_BUILTIN == 0 { "" } else { "builtin " };
    let label = format!("{file}:{line} {builtin}{:?} `{old}`", r.role);
    let Err(kept) = respell_admissible(session, row, 0, NsRef::Real(ast.tu), false) else {
        writeln!(out.log, "{label}: keep").unwrap();
        return;
    };
    let namespaces = chain
        .iter()
        .take_while(|&&c| {
            refs.get(c).entity.is_some_and(|e| {
                let kind = ast.decls.get(e).kind();
                matches!(kind, DeclKind::Namespace | DeclKind::NamespaceAlias)
            })
        })
        .count();
    let whole = matches!(r.role, RefRole::UsingDirective | RefRole::NamespaceAlias);
    let replaced = namespaces + usize::from(whole);
    let forms: &[bool] = if rooted { &[true] } else { &[false, true] };
    let mut last = kept;
    for &form in forms {
        match respell_admissible_projected(session, row, u8::try_from(replaced).unwrap(), form) {
            Ok(path) => {
                let mut new = spelled(fe, &path);
                if form && !rooted {
                    new.insert_str(0, "::");
                }
                let stop = if whole {
                    end
                } else {
                    if new != "::" {
                        new.push_str("::");
                    }
                    chain
                        .get(namespaces)
                        .and_then(|&c| site(fe, refs.get(c).range.lo))
                        .map_or(name, |(_, at)| at)
                };
                writeln!(out.log, "{label}: -> `{new}` ({kept:?} as written)").unwrap();
                out.answers.push(format!("{old} -> {new}"));
                out.edits.entry((file, start, stop)).or_default().push(new);
                return;
            }
            Err(reason) => last = reason,
        }
    }
    writeln!(out.log, "{label}: REFUSED {last:?} ({kept:?} as written)").unwrap();
    if builtin.is_empty() {
        out.answers.push(format!("{old} refused {last:?}"));
    }
}

fn run_unit(program: &Program, unit: usize, compat: &str, std: &str) -> Outcome {
    let (main, args) = &program.units[unit];
    let mut program = program.clone();
    program.files.insert("main.cpp".into(), program.files[main].clone());
    let program = &program;
    let sources = Sources::new("", "");
    for (name, text) in &program.files {
        std::fs::write(sources.0.join(name), text).unwrap();
    }
    let dir = sources.0.to_string_lossy().into_owned();
    let mut all = vec![std.to_owned(), format!("-I{dir}")];
    all.extend(args.iter().cloned());
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let mut out = Outcome::default();
    sources.check_with_args(compat, &all, |fe| out = judge(fe, program));
    out
}

/// The renamed unit: a macro that writes a using-declaration, and one that
/// opens the root.
const OWN: &str = "#define U() using ::legacy::D::g\n\
    namespace legacy { namespace D { constexpr int g() { return 7; } } U(); inline int f() { return g(); } }\n";
const OWN_MACRO: &str = "#define NS_BEGIN namespace legacy {\n#define NS_END }\n\
    NS_BEGIN namespace D { constexpr int g() { return 7; } } inline int f() { return D::g(); } NS_END\n";
const OWN_OUT_OF_LINE: &str = "namespace legacy { struct X { int m(); }; int k(X); inline int f() { return k(X{}); } }\n\
    int legacy::k(X) { return 7; }\nint legacy::X::m() { return 7; }\n";

/// What the dependency writes before or after the renamed code. None of it
/// competes with a name that the renamed code uses.
const OPENINGS: &[&str] = &[
    "namespace acme { }",
    "namespace acme { struct Z { }; }",
    "namespace acme { struct Z; } namespace acme { struct Z { }; }",
    "namespace acme { namespace E { int e(); } }",
    "namespace acme { namespace D { int e(); } }",
    "namespace acme { inline namespace v1 { int e(); } }",
    "#define OPEN namespace acme {\nOPEN struct Z { }; }",
];

/// How the unit gets the dependency's text.
#[derive(Clone, Copy, Debug)]
enum Place {
    Before,
    After,
    Forced,
}

fn program(own: &str, dependency: &str, place: Place) -> Program {
    let files = [
        ("pre.h", format!("{dependency}\n")),
        ("own.h", own.to_owned()),
        (
            "m.cpp",
            // Every place keeps the renamed code on the same lines.
            match place {
                Place::Before => "#include \"pre.h\"\n#include \"own.h\"\n\n",
                Place::After => "\n#include \"own.h\"\n#include \"pre.h\"\n",
                Place::Forced => "//-include pre.h\n#include \"own.h\"\n\n",
            }
            .to_owned()
                + "int main() { return legacy::f(); }\n",
        ),
    ];
    let args = match place {
        Place::Forced => vec!["-include".to_owned(), "pre.h".to_owned()],
        _ => Vec::new(),
    };
    Program {
        files: files.into_iter().map(|(name, text)| (name.to_owned(), text)).collect(),
        rule: ("legacy".into(), "acme".into()),
        units: vec![("m.cpp".into(), args)],
    }
}

/// `OWN` in a unit whose dependency opens the new root gets the answers it
/// gets without that opening, on both roads.
#[test]
fn an_opening_of_the_new_root_does_not_change_the_answers() {
    for own in [OWN, OWN_MACRO, OWN_OUT_OF_LINE] {
        for (compat, std) in
            [("22", "-std=c++17"), ("22", "-std=c++20"), ("22", "-std=c++23"), ("19", "-std=c++20")]
        {
            let absent = run_unit(&program(own, "", Place::Before), 0, compat, std);
            assert!(!absent.session_refused, "{}", absent.log);
            assert!(!absent.edits.is_empty(), "{}", absent.log);
            for dependency in OPENINGS {
                for place in [Place::Before, Place::After, Place::Forced] {
                    let opened = run_unit(&program(own, dependency, place), 0, compat, std);
                    let what = format!("{compat} {std} {place:?}\n{dependency}\n{own}");
                    assert_eq!(opened.log, absent.log, "{what}");
                    assert_eq!(opened.edits, absent.edits, "{what}");
                }
            }
        }
    }
}

/// A unit of three files: the dependency's `pre.h`, the renamed code and
/// `main`, which uses it from outside.
fn unit(dependency: &str, place: Place, own: &str, uses: &str) -> Program {
    let mut program = program(own, dependency, place);
    let main = program.files.get_mut("m.cpp").unwrap();
    *main = main.replace("int main() { return legacy::f(); }\n", uses);
    program
}

const BOTH_LEVELS: [(&str, &str); 2] = [("22", "-std=c++20"), ("19", "-std=c++17")];

/// The dependency's `acme` has a member that competes with a renamed one, or
/// makes `acme::D` something else than the renamed namespace. The names that
/// reach the twin get no answer. `legacy::f` always does, and so does every
/// name before the twin.
#[test]
fn a_twin_refuses_only_the_names_that_reach_it() {
    const OWN: &str = "namespace legacy { namespace D { constexpr int g() { return 7; } } \
        inline int f() { return D::g(); } }\n";
    const USES: &str = "int a = legacy::f();\nint b = legacy::D::g();\nint main() { }\n";
    let refused = &[
        "D::g refused QualifierUnstable",
        "legacy::f -> acme::",
        "legacy::D::g refused QualifierUnstable",
    ][..];
    let published = &["legacy::f -> acme::", "legacy::D::g -> acme::D::"][..];
    let later = &["legacy::f -> acme::", "legacy::D::g refused QualifierUnstable"][..];
    let cases: &[(&str, &[&str], &[&str])] = &[
        // The same signature, another one, a template.
        ("namespace acme { namespace D { constexpr int g() { return 1; } } }", refused, later),
        (
            "namespace acme { namespace D { constexpr int g(int = 0) { return 1; } } }",
            refused,
            later,
        ),
        ("namespace acme { namespace D { template<int = 0> int g(); } }", refused, later),
        // In an inline child, on either level.
        ("namespace acme { namespace D { inline namespace v1 { int g(); } } }", refused, later),
        // A qualified lookup that finds a direct member does not look into the
        // unnamed namespace.
        ("namespace acme { namespace D { namespace { int g(); } } }", published, published),
        // `D` is no namespace.
        ("namespace acme { struct D { static int g(); }; }", refused, later),
        ("namespace acme { using D = int; }", refused, later),
        ("namespace acme { template<class T> struct D; }", refused, later),
        ("namespace acme { enum class D { g }; }", refused, later),
        ("namespace E { int g(); } namespace acme { namespace D = E; }", refused, later),
        // The name comes from elsewhere: a using-declaration competes, a
        // using-directive is not read where the namespace itself has the name.
        (
            "int g(); namespace acme { namespace D { using ::g; } }",
            &["D::g refused NoEvidence", "legacy::f -> acme::", "legacy::D::g refused NoEvidence"],
            &["legacy::f -> acme::", "legacy::D::g refused NoEvidence"],
        ),
        (
            "namespace E { int g(); } namespace acme { namespace D { using namespace E; } }",
            published,
            published,
        ),
        (
            "namespace E { namespace D { int g(); } } namespace acme { using namespace E; }",
            published,
            published,
        ),
    ];
    for (compat, std) in BOTH_LEVELS {
        for (dependency, before, after) in cases {
            for (place, expected) in
                [(Place::Before, before), (Place::Forced, before), (Place::After, after)]
            {
                let out = run_unit(&unit(dependency, place, OWN, USES), 0, compat, std);
                assert_eq!(out.answers, *expected, "{compat} {place:?} {dependency}\n{}", out.log);
            }
        }
    }
}

/// One header in two units: the twin stands before it in the first and after
/// it in the second. Each unit answers for itself.
#[test]
fn a_twin_on_different_sides_of_one_header() {
    let mut program = unit(
        "namespace acme { namespace D { constexpr int g() { return 1; } } }",
        Place::Before,
        "#define CALL D::g()\nnamespace legacy { namespace D { constexpr int g() { return 7; } } \
         inline int f() { return CALL; } }\n",
        "int a = legacy::f();\nint main() { }\n",
    );
    program.files.insert(
        "n.cpp".into(),
        "#include \"own.h\"\n#include \"pre.h\"\nint a = legacy::f();\nint main() { }\n".into(),
    );
    program.units.push(("n.cpp".into(), Vec::new()));
    for (compat, std) in BOTH_LEVELS {
        let first = run_unit(&program, 0, compat, std);
        assert_eq!(
            first.answers,
            ["D::g refused QualifierUnstable", "legacy::f -> acme::"],
            "{}",
            first.log
        );
        let second = run_unit(&program, 1, compat, std);
        assert_eq!(second.answers, ["legacy::f -> acme::"], "{}", second.log);
    }
}

/// The new name may name nothing but an ordinary namespace that is a direct
/// member of the enclosing one.
#[test]
fn another_declaration_of_the_new_name_refuses_the_unit() {
    for (compat, std) in BOTH_LEVELS {
        for dependency in [
            "struct acme;",
            "template<class T> struct acme;",
            "using acme = int;",
            "template<class T> using acme = T;",
            "extern int acme;",
            "int acme();",
            "enum E { acme };",
            "namespace other { } namespace acme = other;",
            "struct Q { friend void acme(int); };",
            "inline void q() { extern int acme; }",
            "inline namespace acme { }",
            "inline namespace __attribute__((abi_tag(\"x\"))) acme { }",
            "inline namespace v1 { namespace acme { } }",
        ] {
            let out =
                run_unit(&program(OWN_OUT_OF_LINE, dependency, Place::Before), 0, compat, std);
            assert!(out.session_refused, "{compat} {dependency}\n{}", out.log);
            assert!(out.log.starts_with("SPLIT REFUSED QualifierUnstable"), "{}", out.log);
            assert_eq!(
                out.in_place, ["QualifierUnstable"; 2],
                "{compat} {dependency}\n{}",
                out.log
            );
        }
        // Attributes on the opening do not matter, and a namespace that is
        // only reached through a using-directive is another one.
        for (dependency, path) in [
            ("namespace [[deprecated]] acme { }", "acme::"),
            ("namespace acme __attribute__((visibility(\"hidden\"))) { }", "acme::"),
            ("namespace E { namespace acme { } } using namespace E;", "::acme::"),
        ] {
            let out = run_unit(&program(OWN_MACRO, dependency, Place::Before), 0, compat, std);
            assert_eq!(out.answers, [format!("legacy::f -> {path}")], "{dependency}\n{}", out.log);
        }
    }
}

/// An inline namespace is not renamed onto an ordinary one: the first check
/// refuses the unit, as it does where the new name is new.
#[test]
fn an_inline_root_does_not_reopen_a_namespace() {
    let own = "inline namespace legacy { inline int f() { return 7; } int k(); }\n\
        int legacy::k() { return 7; }\n";
    for (compat, std) in BOTH_LEVELS {
        for dependency in ["namespace acme { }", ""] {
            let sources = Sources::new("", &format!("{dependency}\n{own}int main() {{ }}\n"));
            sources.check_with_args(compat, &[std], |fe| {
                let refused = |session: Result<RequalSession<'_, '_>, RequalReason>| {
                    session.err().map(|reason| format!("{reason:?}"))
                };
                let legacy = opening(fe, "main.cpp", "legacy");
                let acme = fe.ast.symbols().intern("acme");
                let pp = fe.pp.record().unwrap();
                let split =
                    RequalSession::with_retained_openings(fe.ast, fe.sm, pp, &[legacy], acme, &[]);
                assert_eq!(refused(split).as_deref(), Some("UnsupportedForm"), "{dependency}");
            });
        }
    }
}

/// The root is opened by a macro, and the twin is reached from its body.
#[test]
fn a_macro_opened_root_meets_a_twin() {
    for (compat, std) in BOTH_LEVELS {
        let dependency = "namespace acme { namespace D { constexpr int g() { return 1; } } }";
        let out = run_unit(&program(OWN_MACRO, dependency, Place::Before), 0, compat, std);
        assert_eq!(
            out.answers,
            ["D::g refused QualifierUnstable", "legacy::f -> acme::"],
            "{compat}\n{}",
            out.log
        );
    }
}

/// Out-of-line definitions. Both roads refuse the one that would redeclare a
/// member of `acme`, and answer for the others.
#[test]
fn an_out_of_line_definition_beside_a_member_of_the_reopened_namespace() {
    const OWN: &str = "namespace legacy { struct X { int m(); }; int k(int); int n(); }\n\
        int legacy::X::m() { return 1; }\nint legacy::k(int) { return 1; }\nint legacy::n() { return 1; }\n";
    const USES: &str = "int main() { }\n";
    let (ok, no) = ("ok acme", "QualifierUnstable");
    for (compat, std) in BOTH_LEVELS {
        for (dependency, in_place) in [
            ("", [ok, ok, ok]),
            ("namespace acme { int z(); }", [ok, ok, ok]),
            // Only a declaration, which the definition would complete.
            ("namespace acme { struct X; }", [no, ok, ok]),
            ("namespace acme { struct X { }; }", [no, ok, ok]),
            ("namespace acme { int k(int); }", [ok, no, ok]),
            ("namespace acme { inline int k(int) { return 2; } }", [ok, no, ok]),
        ] {
            let out = run_unit(&unit(dependency, Place::Before, OWN, USES), 0, compat, std);
            assert_eq!(out.in_place, in_place, "{compat} {dependency}\n{}", out.log);
            let split: Vec<_> = out.answers.iter().map(|a| a.ends_with("-> acme::")).collect();
            assert_eq!(split, in_place.map(|a| a == ok), "{compat} {dependency}\n{}", out.log);
        }
    }
}

/// `namespace D {` in `acme` reopens the `D` of an inline namespace of
/// `acme`, which the projection does not join: the names through `D` get no
/// answer, the others do.
#[test]
fn a_child_that_merges_through_an_inline_namespace_refuses_only_its_names() {
    const USES: &str =
        "int a = legacy::D::g();\nint b = legacy::D::h();\nint c = legacy::k();\nint main() { }\n";
    for (compat, std) in BOTH_LEVELS {
        for (reason, dependency, own) in [
            (
                "NoEvidence",
                "namespace acme { namespace D { int z(); } }",
                "namespace legacy { inline namespace v1 { namespace D { int g(); } } \
                 namespace D { int h(); } int k(); }\n",
            ),
            (
                "QualifierUnstable",
                "namespace acme { inline namespace v1 { namespace D { int z(); } } }",
                "namespace legacy { namespace D { int g(); int h(); } int k(); }\n",
            ),
        ] {
            let out = run_unit(&unit(dependency, Place::Before, own, USES), 0, compat, std);
            assert_eq!(
                out.answers,
                [
                    format!("legacy::D::g refused {reason}"),
                    format!("legacy::D::h refused {reason}"),
                    "legacy::k -> acme::".to_owned(),
                ],
                "{compat} {dependency}\n{}",
                out.log
            );
        }
        // `inline` on one of two namespaces that become one.
        for (dependency, own) in [
            (
                "namespace acme { inline namespace v1 { int z(); } }",
                "namespace legacy { namespace v1 { int g(); } int k(); }\n",
            ),
            (
                "namespace acme { namespace v1 { int z(); } }",
                "namespace legacy { inline namespace v1 { int g(); } int k(); }\n",
            ),
        ] {
            let uses = "int a = legacy::v1::g();\nint c = legacy::k();\nint main() { }\n";
            let out = run_unit(&unit(dependency, Place::Before, own, uses), 0, compat, std);
            assert_eq!(
                out.answers,
                ["legacy::v1::g refused NoEvidence", "legacy::k refused NoEvidence"],
                "{compat} {dependency}\n{}",
                out.log
            );
        }
    }
}

/// `text` as one file, with `legacy` renamed to `acme`.
fn single(text: &str) -> Program {
    Program {
        files: [("main.cpp".to_owned(), text.to_owned())].into(),
        rule: ("legacy".into(), "acme".into()),
        units: vec![("main.cpp".into(), Vec::new())],
    }
}

/// The names of `text` that do not keep their meaning, at both levels.
fn assert_answers(text: &str, expected: &[&str]) {
    for (compat, std) in BOTH_LEVELS {
        let out = run_unit(&single(text), 0, compat, std);
        assert_eq!(out.answers, expected, "{compat}\n{text}\n{}", out.log);
    }
}

fn parsed(text: &str, check: impl Fn(&FrontEnd<'_, '_>) + Send + Sync) {
    let sources = Sources::new("", text);
    for (compat, std) in BOTH_LEVELS {
        sources.check_with_args(compat, &[std], &check);
    }
}

/// The location of `name` in the first `context` of `text`.
fn at(text: &str, context: &str, name: &str) -> u32 {
    let start = text.find(context).unwrap_or_else(|| panic!("no {context:?}"));
    u32::try_from(start + context.find(name).unwrap()).unwrap()
}

fn row_at(
    fe: &FrontEnd<'_, '_>,
    text: &str,
    (context, name): (&str, &str),
    role: RefRole,
) -> WrittenRefId {
    let want = Some((fe.main_file.unwrap(), at(text, context, name)));
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == role && fe.sm.offset_of(r.range.lo) == want).then_some(id))
        .unwrap_or_else(|| panic!("no {role:?} row {name:?} in {context:?}"))
}

fn decl_at(fe: &FrontEnd<'_, '_>, text: &str, (context, name): (&str, &str)) -> DeclId {
    let want = Some((fe.main_file.unwrap(), at(text, context, name)));
    let decls = &fe.ast.decls;
    decls
        .ids()
        .find(|&d| fe.sm.offset_of(decls.get(d).loc()) == want)
        .unwrap_or_else(|| panic!("no declaration {name:?} in {context:?}"))
}

/// Whether `row` keeps its meaning as written.
fn as_written(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    row: WrittenRefId,
) -> Result<(), RequalReason> {
    respell_admissible(session, row, 0, NsRef::Real(fe.ast.tu), false).map(|_| ())
}

/// The openings of `legacy`, in the order of the text.
fn openings(fe: &FrontEnd<'_, '_>) -> Vec<DeclId> {
    let legacy = fe.ast.symbols().intern("legacy");
    fe.ast
        .namespace_defs()
        .filter(|n| fe.ast.decls.get(n.decl).name().as_ident() == Some(legacy))
        .map(|n| n.decl)
        .collect()
}

/// The session that renames `openings` to `acme` and leaves the others.
fn renamed<'a>(fe: &'a FrontEnd<'a, '_>, openings: &[DeclId]) -> RequalSession<'a, 'static> {
    let acme = fe.ast.symbols().intern("acme");
    let pp = fe.pp.record().unwrap();
    RequalSession::with_retained_openings(fe.ast, fe.sm, pp, openings, acme, &[]).unwrap()
}

/// `namespace D {` in the renamed text reopens `acme::i::D`
/// ([namespace.def.general]/2): `S` as written would find `acme::i::D::S`.
#[test]
fn a_lookup_in_a_child_that_merges_through_an_inline_namespace_has_no_answer() {
    assert_answers(
        "namespace acme { inline namespace i { namespace D { struct S { int v = 1; }; } } }\n\
         struct S { int v = 7; };\n\
         namespace legacy { namespace D { inline int k() { return S{}.v; } } }\n\
         int main() { return legacy::D::k(); }\n",
        &["S -> ::", "legacy::D::k refused QualifierUnstable"],
    );
}

/// The same one level further down: `g(1)` as written would select
/// `acme::v1::D::E::g(int)`.
#[test]
fn a_lookup_below_a_child_that_merges_through_an_inline_namespace_has_no_answer() {
    assert_answers(
        "namespace acme { inline namespace v1 { namespace D { namespace E {\n\
         inline int g(int) { return 1; } } } } }\n\
         namespace legacy { namespace D { namespace E {\n\
         inline int g(long) { return 7; } inline int f() { return g(1); } } } }\n\
         int main() { return legacy::D::E::f(); }\n",
        &["g refused QualifierUnstable", "legacy::D::E::f refused QualifierUnstable"],
    );
}

/// The two halves of an inline namespace must agree about `abi_tag`: the tag
/// would otherwise reach the members of the other half.
#[test]
fn an_abi_tag_on_one_half_of_an_inline_namespace_refuses_the_names_of_its_parent() {
    const TAG: &str = "__attribute__((abi_tag(\"x\"))) ";
    for (acme, legacy, expected) in [
        ("", "", "legacy::g -> acme::v1::"),
        (TAG, TAG, "legacy::g -> acme::v1::"),
        ("", TAG, "legacy::g refused NoEvidence"),
        (TAG, "", "legacy::g refused NoEvidence"),
    ] {
        assert_answers(
            &format!(
                "namespace acme {{ inline namespace {acme}v1 {{ int z(); }} }}\n\
                 namespace legacy {{ inline namespace {legacy}v1 {{ inline int g() {{ return 7; }} }} }}\n\
                 int main() {{ return legacy::g(); }}\n"
            ),
            &[expected],
        );
    }
}

/// `acme` is declared where the dependency opens it, before the renamed text.
#[test]
fn a_name_through_the_reopened_namespace_is_read_before_the_renamed_text() {
    assert_answers(
        "namespace acme { inline int z() { return 3; } }\n\
         inline int u() { return acme::z(); }\n\
         namespace legacy { inline int f() { return 1; } }\n\
         int main() { return legacy::f() + u(); }\n",
        &["legacy::f -> acme::"],
    );
}

/// Both directives nominate the one namespace.
#[test]
fn a_directive_that_names_the_reopened_namespace_stays() {
    assert_answers(
        "namespace acme { inline int z() { return 3; } }\n\
         namespace legacy { inline int f() { return 1; } }\n\
         using namespace acme; using namespace legacy;\n\
         int main() { return f() + z(); }\n",
        &["legacy -> acme"],
    );
}

/// The rename of one of two openings: `acme::yaml` is the namespace that the
/// alias named before, with the renamed `yaml` in it.
#[test]
fn an_alias_through_the_reopened_namespace_stays() {
    let text = "namespace acme { namespace yaml { } using namespace yaml; }\n\
        namespace legacy { namespace yaml { struct Y; } } namespace legacy { inline int f() { return 3; } }\n\
        namespace m = acme::yaml; using namespace m;\n\
        int main() { return legacy::f(); }\n";
    parsed(text, |fe| {
        let all = openings(fe);
        for part in [&all[..], &all[..1], &all[1..]] {
            let session = renamed(fe, part);
            for (what, role) in [("acme", RefRole::Nns), ("yaml", RefRole::NamespaceAlias)] {
                let row = row_at(fe, text, ("acme::yaml;", what), role);
                assert_eq!(as_written(fe, &session, row), Ok(()), "{what} {}", part.len());
            }
        }
    });
}

/// The projected owners of the declarations of `members`, each a name and the
/// text around it, where every opening of `legacy` in `text` moves.
fn assert_owners(text: &str, members: &[(&str, &str)], expected: NsRef) {
    parsed(text, |fe| {
        let session = renamed(fe, &openings(fe));
        for &member in members {
            let owner = session.projected_owner(decl_at(fe, text, member));
            assert_eq!(owner, Ok(expected), "{member:?}");
        }
    });
}

/// A member of `acme` belongs to the one projected namespace.
#[test]
fn a_member_of_the_reopened_namespace_has_the_owner_of_the_renamed_ones() {
    assert_owners(
        "namespace acme { int z(); }\nnamespace legacy { int f(); }\nint main() { }\n",
        &[("f()", "f"), ("z()", "z")],
        NsRef::New(0),
    );
}

/// So does a specialization of a template of `acme`.
#[test]
fn a_specialization_in_the_reopened_namespace_has_the_owner_of_its_template() {
    assert_owners(
        "namespace acme { template<class T> int ft(T) { return 1; }\n\
         template<> inline int ft<int>(int) { return 2; } }\n\
         namespace legacy { inline int f() { return acme::ft(1); } }\n\
         int main() { return legacy::f(); }\n",
        &[("ft(T)", "ft"), ("ft<int>(int)", "ft")],
        NsRef::New(0),
    );
}

/// The unnamed namespaces of the two are one as well.
#[test]
fn the_unnamed_namespaces_of_the_two_halves_are_one() {
    assert_owners(
        "namespace acme { namespace { int a; } }\nnamespace legacy { namespace { int b; } }\n\
         int main() { }\n",
        &[("a;", "a"), ("b;", "b")],
        NsRef::New(1),
    );
}

/// `RequalSession::projected_namespace` gives one identity for both halves.
#[test]
fn the_reopened_namespace_has_the_identity_of_the_renamed_one() {
    let text = "namespace acme { int z(); }\nnamespace legacy { int f(); }\nint main() { }\n";
    parsed(text, |fe| {
        let session = renamed(fe, &openings(fe));
        let acme = fe.ast.enclosing_namespace_by_ctx(decl_at(fe, text, ("z()", "z")));
        for target in [NsRef::Real(acme), NsRef::New(0)] {
            let namespace = session.projected_namespace(target).unwrap();
            assert_eq!(namespace.namespace, NsRef::New(0), "{target:?}");
        }
    });
}

/// It is inline there if either half is.
#[test]
fn a_joined_namespace_is_inline_if_either_half_is() {
    for (acme, legacy) in [("inline ", ""), ("", "inline "), ("inline ", "inline "), ("", "")] {
        let text = format!(
            "namespace acme {{ {acme}namespace v1 {{ int z(); }} }}\n\
             namespace legacy {{ {legacy}namespace v1 {{ int g(); }} }}\nint main() {{ }}\n"
        );
        parsed(&text, |fe| {
            let session = renamed(fe, &openings(fe));
            let v1 = session.projected_owner(decl_at(fe, &text, ("g()", "g"))).unwrap();
            let v1 = session.projected_namespace(v1).unwrap();
            assert_eq!(v1.inline, !(acme.is_empty() && legacy.is_empty()), "{text}");
        });
    }
}

/// A client may respell a directive that names the reopened namespace.
#[test]
fn a_directive_that_names_the_reopened_namespace_can_be_respelled() {
    let text = "namespace acme { inline int z() { return 3; } }\n\
        namespace legacy { inline int f() { return 1; } }\n\
        using namespace acme;\n\
        int main() { return z(); }\n";
    parsed(text, |fe| {
        let acme = [fe.ast.symbols().intern("acme")];
        let row = row_at(fe, text, ("using namespace acme", "acme"), RefRole::UsingDirective);
        let directive = fe.ast.written_refs.get(row).enclosing.unwrap();
        let openings = openings(fe);
        let session = RequalSession::with_respelled_split_segments(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            (&openings, &[segment(openings[0], SplitSide::Moved)]),
            acme[0],
            &[],
            &[SplitDirectiveRespelling { directive, written: &acme, rooted: true, target: &acme }],
            &PlacementOptions::default(),
        )
        .unwrap();
        assert_eq!(session.respelled_directives(), [row]);
        let z = row_at(fe, text, ("return z()", "z"), RefRole::Expr);
        assert_eq!(as_written(fe, &session, z), Ok(()));
    });
}

fn segment(opening: DeclId, side: SplitSide) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start: None, end: None, side }
}

/// A directive pair whose guarded import names the joined namespace: `acme`
/// followed by `tail`, with `open` and `close` around the members of each half.
fn assert_guarded_pair(tail: &[&str], (open, close): (&str, &str)) {
    let path = ["legacy"].iter().chain(tail).copied().collect::<Vec<_>>().join("::");
    let text = format!(
        "namespace acme {{ {open}int z();{close} }}\n\
         namespace legacy {{ {open}inline int f() {{ return 1; }}{close} }}\n\
         namespace legacy {{ {open}inline int s() {{ return 2; }}{close} }}\n\
         using namespace {path};\nint after;\n\
         int main() {{ return f() + s(); }}\n"
    );
    parsed(&text, |fe| {
        let names = |root| {
            let names = std::iter::once(root).chain(tail.iter().copied());
            names.map(|n| fe.ast.symbols().intern(n)).collect::<Vec<_>>()
        };
        let (retained, target) = (names("legacy"), names("acme"));
        let last = *tail.last().unwrap_or(&"legacy");
        let context = format!("using namespace {path}");
        let row = row_at(fe, &text, (&context, last), RefRole::UsingDirective);
        let openings = openings(fe);
        let segments =
            [segment(openings[0], SplitSide::Moved), segment(openings[1], SplitSide::Retained)];
        let guard = SplitGuardedImport {
            at: fe.sm.loc(fe.main_file.unwrap(), at(&text, "int after;", "int")),
            target: &target,
            id: 0x6068,
        };
        let session = RequalSession::with_split_directive_pairs(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            (&openings, &segments),
            target[0],
            &[],
            &[SplitDirectivePair {
                retained_directive: fe.ast.written_refs.get(row).enclosing.unwrap(),
                retained: &retained,
                guard: Some(guard),
            }],
        )
        .unwrap_or_else(|e| panic!("{e:?}\n{text}"));
        for name in ["f", "s"] {
            let row = row_at(fe, &text, ("return f() + s()", name), RefRole::Expr);
            assert_eq!(as_written(fe, &session, row), Ok(()), "{name}\n{text}");
        }
    });
}

/// The root is found as a member of the unit and as the destination root, but
/// it is one namespace.
#[test]
fn a_guarded_directive_pair_names_the_joined_root() {
    assert_guarded_pair(&[], ("", ""));
}

/// Each half of the root declares the child.
#[test]
fn a_guarded_directive_pair_names_a_joined_child() {
    assert_guarded_pair(&["D"], ("namespace D { ", " }"));
}
