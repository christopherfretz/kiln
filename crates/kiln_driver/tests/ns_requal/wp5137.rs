//! Questions a refactoring client asked about macros next to namespace
//! members (WP-5137), pinned on the real APIs at both clang compatibility
//! levels: K-6, which declaration a replacement-list name's fates land on
//! (KM-1 `fates`, KM-4 `carried`); K-7, what the paste check and the KM-3
//! placement certificate say at a member whose first token starts a macro
//! invocation or whose last token ends one ([cpp.replace], [cpp.rescan],
//! [namespace.def], [dcl.attr.grammar]).

use kiln_driver::{Before, Placement, PlacementOptions, PlacementReason, placement_certificate};
use kiln_lex::{Punct, TokKind};
use kiln_pp::{Carried, DefIx, Fate};
use kiln_source::Loc;

use super::*;

fn find(src: &str, needle: &str) -> usize {
    src.find(needle).unwrap_or_else(|| panic!("no {needle:?}"))
}

fn decl_name(ast: &Ast, d: DeclId) -> &str {
    ast.decls.get(d).name().as_ident().map_or("", |s| ast.symbols().as_str(s))
}

/// The declarations whose name is the token received at `at`.
fn named_at(ast: &Ast, at: Loc) -> Vec<(DeclKind, String)> {
    let named = ast.decls.ids().filter(|&d| ast.decls.get(d).loc() == at);
    named.map(|d| (ast.decls.get(d).kind(), decl_name(ast, d).to_owned())).collect()
}

/// K-6, the role half: the record has no syntactic roles, so a client
/// joins each `Delivered` location with the declaration named there. Every
/// expansion of `NS_BEGIN` delivers its own copy of `llvm` and `d`, and
/// each copy is the name of its own namespace opening; an object-like
/// `NAME` used after `namespace` and after `int` names a namespace once
/// and a field once; `OPEN(n)`'s carried parameter use is the namespace's
/// name. (`crates/kiln_pp/tests/pp_record_carried.rs` pins the fates and
/// `check_fates` on the received tokens.)
#[test]
fn k6_delivered_body_names_are_the_namespace_names() {
    let src = concat!(
        "#define NS_BEGIN namespace llvm { namespace d {\n",
        "#define NS_END } }\n",
        "#define NAME d\n",
        "#define OPEN(n) namespace n {\n",
        "NS_BEGIN int a; NS_END\n",
        "NS_BEGIN int b; NS_END\n",
        "NS_BEGIN int c; NS_END\n",
        "namespace NAME { int e; }\n",
        "struct Q { int NAME; };\n",
        "OPEN(d) int f; }\n",
    );
    let scratch = Scratch::new();
    let path = scratch.write("test.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let (ast, sm) = (fe.ast, fe.sm);
            let pp = fe.pp.record().unwrap();
            let def = |name: &str| {
                let mut defs = pp.defs().iter();
                DefIx::from_index(
                    defs.rposition(|d| ast.symbols().as_str(d.def.name()) == name).unwrap(),
                )
            };
            let delivered = |name: &str, tok: u32| -> Vec<Loc> {
                let w = pp.body_tokens(sm, def(name), tok, tok).unwrap();
                pp.fates(sm, sm.loc(w.file, w.lo))
                    .map(|(e, f)| match f {
                        Fate::Delivered { at } if e.is_some() => at,
                        other => panic!("{name} t{tok}: {other:?}"),
                    })
                    .collect()
            };
            assert!(pp.carried_positions(def("NS_BEGIN")).is_empty());
            for (tok, name) in [(1, "llvm"), (4, "d")] {
                let ats = delivered("NS_BEGIN", tok);
                assert_eq!(ats.len(), 3, "compat {compat}: one fate per expansion");
                for at in ats {
                    assert_eq!(
                        named_at(ast, at),
                        [(DeclKind::Namespace, name.to_owned())],
                        "compat {compat}"
                    );
                }
            }
            let roles: Vec<_> =
                delivered("NAME", 0).into_iter().flat_map(|at| named_at(ast, at)).collect();
            assert_eq!(
                roles,
                [(DeclKind::Namespace, "d".to_owned()), (DeclKind::Field, "d".to_owned())],
                "compat {compat}"
            );
            let carried: Vec<_> = pp.carried(sm, def("OPEN"), 1).collect();
            let [(_, Carried::Delivered { first, count: 1 })] = carried[..] else {
                panic!("{carried:?}")
            };
            assert_eq!(named_at(ast, first), [(DeclKind::Namespace, "d".to_owned())]);
        });
    }
}

/// The rows of `role` whose name starts at byte `offset` of the main file,
/// written there (file text or macro argument text).
fn rows_spelled_at(fe: &FrontEnd<'_, '_>, offset: usize, role: RefRole) -> Vec<WrittenRefId> {
    let at = Some((fe.main_file.unwrap(), u32::try_from(offset).unwrap()));
    let rows = fe.ast.written_refs.iter();
    rows.filter(|(_, r)| r.role == role && fe.sm.offset_of(fe.sm.spelling_loc(r.range.lo)) == at)
        .map(|(id, _)| id)
        .collect()
}

/// K-7. Pastes between namespace members are certified by
/// `placement_admissible` (spec/ast.md §4.3.1): a member boundary right
/// before a macro invocation that starts a member, or right after one
/// that ends a member, is admitted with that member as `next` / `prev`;
/// one byte into the invocation is `InsideMacroInvocation`; inside a
/// member, an attribute macro (empty or not) included, is
/// `NotMemberBoundary`. The KM-3 `placement_certificate` is not a paste
/// check: it certifies respelling a name written in macro argument or
/// replacement-list text. For a name in file text after `ATTR` it is
/// `UnsupportedForm` (the file-text path answers, refusing a rooted
/// insertion after the identifier `ATTR`); for `T` in `RET(T)`
/// it has one landing, whose predecessor is the delivered token before
/// the invocation: the file's `;` after a file-text member, the body's
/// `;` after `DECL(v)`.
#[test]
fn k7_pastes_and_certificates_next_to_member_edge_macros() {
    // `struct S {} [[deprecated]];` is ill-formed (an attribute there
    // appertains to the type), so `ATTR2` follows a declarator-id.
    for attr2 in ["", "[[maybe_unused]]"] {
        let src = format!(
            "#define ATTR [[nodiscard]]\n#define ATTR2 {attr2}\n#define E\n{}",
            concat!(
                "#define RET(t) t\n#define DECL(n) int n;\n",
                "namespace llvm { struct T {}; }\n",
                "namespace llvm { ATTR T f(); struct S {} E; int s ATTR2; ",
                "RET(T) g(); DECL(v) RET(T) h(); }\n",
            )
        );
        let src = src.as_str();
        let scratch = Scratch::new();
        let path = scratch.write("test.cpp", src);
        for compat in [19, 22] {
            parse_at_compat(&path, src, compat, |fe, _, _| {
                let ast = fe.ast;
                let main = fe.main_file.unwrap();
                let at = |offset: usize| {
                    let off = u32::try_from(offset).unwrap();
                    let res = fe.placement_admissible(main, off);
                    let rep = fe.placement_hazards(main, off, &PlacementOptions::off());
                    assert_eq!(rep.verdict.as_ref().map(|e| e.placement).map_err(|&r| r), res);
                    match res {
                        Ok(_) => assert_eq!(rep.blocking_hazards().count(), 0),
                        Err(r) => assert_eq!(rep.blocking_hazards().next().unwrap().reason, r),
                    }
                    res
                };
                let names = |p: Placement| {
                    (p.prev.map(|d| decl_name(ast, d)), p.next.map(|d| decl_name(ast, d)))
                };
                let llvm = ns(ast, &["llvm"]);
                let what = format!("ATTR2 {attr2:?}, compat {compat}");
                let line = find(src, "namespace llvm { ATTR");
                let tail = |needle: &str| line + find(&src[line..], needle);
                let tail_end = |needle: &str| tail(needle) + needle.len();
                for (offset, want) in [
                    // Before a member whose first token starts `ATTR`.
                    (tail("ATTR T f"), (None, Some("f"))),
                    // Between members, either side of the white space.
                    (tail_end("f();"), (Some("f"), Some("S"))),
                    (tail("struct S"), (Some("f"), Some("S"))),
                    // After a member with the empty `E` before its `;`.
                    (tail_end("{} E;"), (Some("S"), Some("s"))),
                    (tail("int s"), (Some("S"), Some("s"))),
                    // After the member `ATTR2` sits in, before one that
                    // starts with the function-like `RET(T)`.
                    (tail_end("ATTR2;"), (Some("s"), Some("g"))),
                    (tail("RET(T) g"), (Some("s"), Some("g"))),
                    // Around `DECL(v)`, whose first and last tokens are
                    // the invocation's.
                    (tail("DECL(v)"), (Some("g"), Some("v"))),
                    (tail_end("DECL(v)"), (Some("v"), Some("h"))),
                    (tail("RET(T) h"), (Some("v"), Some("h"))),
                    (tail("}\n"), (Some("h"), None)),
                ] {
                    let p = at(offset).unwrap_or_else(|e| panic!("{what} @{offset}: {e:?}"));
                    // The second opening of `llvm`, the one written there.
                    assert_eq!(ast.first(p.opening), llvm, "{what} @{offset}");
                    assert_ne!(p.opening, llvm, "{what} @{offset}");
                    assert_eq!(names(p), want, "{what} @{offset}");
                }
                for offset in [tail("ATTR T f") + 1, tail("RET(T) g") + 1, tail("DECL(v)") + 1] {
                    assert_eq!(
                        at(offset),
                        Err(PlacementReason::InsideMacroInvocation),
                        "{what} @{offset}"
                    );
                }
                let inside = [tail("T f"), tail_end("{}"), tail("E;"), tail("ATTR2;")];
                for offset in inside {
                    assert_eq!(
                        at(offset),
                        Err(PlacementReason::NotMemberBoundary),
                        "{what} @{offset}"
                    );
                }
                k7_certificates(fe, llvm, &tail, &what);
            });
        }
    }
}

/// K-7, the KM-3 half: the certificate at the file-text `T` after `ATTR`
/// and at the argument-text `T` of each `RET(T)`.
fn k7_certificates(fe: &FrontEnd<'_, '_>, llvm: DeclId, tail: &dyn Fn(&str) -> usize, what: &str) {
    let ast = fe.ast;
    let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
    let target = NsRef::Real(llvm);
    let [file_t] = rows_spelled_at(fe, tail("T f"), RefRole::Type)[..] else {
        panic!("{what}: one row for the file-text T")
    };
    for rooted in [false, true] {
        assert_eq!(
            placement_certificate(&session, file_t, 0, target, rooted),
            Err(RequalReason::UnsupportedForm),
            "{what}: file text keeps the file-text path"
        );
    }
    // That path checks the preceding token in the file, the
    // invocation name `ATTR`, not the `]` received before `T`:
    // inserting `llvm::` is admitted, rooting it glues.
    let path = respell_admissible(&session, file_t, 0, target, false).unwrap();
    assert_eq!(spell(ast, &path, false), "llvm::", "{what}");
    assert_eq!(
        respell_admissible(&session, file_t, 0, target, true),
        Err(RequalReason::QualifierGlues),
        "{what}"
    );
    for (needle, before_in_body) in [("RET(T) g", false), ("RET(T) h", true)] {
        let [t] = rows_spelled_at(fe, tail(needle) + 4, RefRole::Type)[..] else {
            panic!("{what}: one row for the T of {needle}")
        };
        for rooted in [false, true] {
            let cert = placement_certificate(&session, t, 0, target, rooted).unwrap();
            assert!(cert.admissible().is_ok(), "{what} {needle}: {cert:?}");
            let [landing] = &cert.landings[..] else { panic!("{cert:?}") };
            let Some(Before::Token { at: semi, kind }) = landing.before else {
                panic!("{what} {needle}: {landing:?}")
            };
            assert_eq!(kind, TokKind::Punct(Punct::Semi), "{what} {needle}");
            assert_eq!(semi.is_macro(), before_in_body, "{what} {needle}: {semi:?}");
        }
    }
}
