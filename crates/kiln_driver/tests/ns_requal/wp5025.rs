//! Placement certificates (KM-3; spec/ast.md "Namespace qualifier edits at
//! a written site", macro-received names): an edit whose bytes are one
//! written run in argument text or a replacement list is admitted when the
//! boundary rules hold at the site and at every landing of those bytes, and
//! refused whole, with a named reason, otherwise ([cpp.subst], [cpp.rescan],
//! [lex.pptoken], [basic.lookup.qual]).

use kiln_driver::{
    Before, LandingReason, placement_certificate, respell_stringized_argument_admissible,
};
use kiln_lex::TokKind;
use kiln_pp::{Carried, DefIx, Fate, MadeKind, Origin, PpRecordScope};
use kiln_source::Loc;

use super::*;

fn session<'s, 'a>(fe: &'s FrontEnd<'a, '_>) -> RequalSession<'s, 'a> {
    RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE)
}

/// The rows of `role` whose first token is spelled at byte `offset` of the
/// main file (argument text or a replacement list), in received order.
fn spelled(fe: &FrontEnd<'_, '_>, offset: usize, role: RefRole) -> Vec<WrittenRefId> {
    let at = Some((fe.main_file.unwrap(), u32::try_from(offset).unwrap()));
    let mut rows: Vec<_> = fe
        .ast
        .written_refs
        .iter()
        .filter(|(_, r)| {
            r.role == role
                && !r.range.lo.is_file()
                && fe.sm.offset_of(fe.sm.spelling_loc(r.range.lo)) == at
        })
        .map(|(id, r)| (r.range.lo, id))
        .collect();
    rows.sort_unstable();
    rows.into_iter().map(|(_, id)| id).collect()
}

fn find(src: &str, needle: &str) -> usize {
    src.find(needle).unwrap_or_else(|| panic!("no {needle:?}"))
}

fn landing(reason: LandingReason) -> Result<Vec<Symbol>, RequalReason> {
    Err(RequalReason::Landing(reason))
}

fn verdicts(cert: &kiln_driver::PlacementCertificate) -> Vec<Result<(), RequalReason>> {
    cert.landings.iter().map(|l| l.verdict.clone()).collect()
}

/// The plain case: a declarator qualifier written in argument text and
/// received once after `void` is admitted, rooted or not, through the
/// namespace and member-declarator entries alike.
#[test]
fn argument_qualifier_with_a_plain_landing_is_admitted() {
    let src = concat!(
        "namespace N { struct C { void f(); }; }\n",
        "#define DEF(K) void K::f() {}\n",
        "namespace N { DEF(C) }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session = session(fe);
        let n = NsRef::Real(ns(ast, &["N"]));
        let [c] = spelled(fe, find(src, "DEF(C)") + 4, RefRole::Nns)[..] else { panic!() };
        for rooted in [false, true] {
            let path = respell_admissible(&session, c, 0, n, rooted).unwrap();
            assert_eq!(spell(ast, &path, rooted), if rooted { "::N::" } else { "N::" });
            let cert = placement_certificate(&session, c, 0, n, rooted).unwrap();
            assert!(cert.admissible().is_ok(), "{cert:?}");
            assert_eq!(cert.landings.len(), 1);
            let before = cert.landings[0].before.unwrap();
            assert!(
                matches!(before, Before::Token { kind: TokKind::Identifier(w), .. }
                    if ast.symbols().as_str(w) == "void"),
                "{before:?}"
            );
        }
        let [f] = spelled(fe, find(src, "f() {}"), RefRole::Redecl)[..] else { panic!() };
        let edit =
            respell_member_declarator_admissible(&session, f, 0, n, MemberDeclaratorForm::Unrooted)
                .unwrap();
        assert_eq!(spell(ast, &edit.namespace_prefix, false), "N::");
    });
}

/// One argument, two landings: after `void` (fine) and after the body's
/// `::` (the edit would join `Outer::` to the inserted qualifier). The
/// second landing refuses by name and the row is refused whole.
#[test]
fn argument_qualifier_landing_after_body_colons_is_refused() {
    let src = concat!(
        "namespace N { struct C { void f(); }; namespace Outer { struct C { void g(); }; } }\n",
        "#define DEFS(K) void K::f() {} void Outer::K::g() {}\n",
        "namespace N { DEFS(C) }\n",
    );
    parse(src, |fe, _, _| {
        let session = session(fe);
        let n = NsRef::Real(ns(fe.ast, &["N"]));
        let rows = spelled(fe, find(src, "DEFS(C)") + 5, RefRole::Nns);
        assert_eq!(rows.len(), 2, "{rows:?}");
        for rooted in [false, true] {
            let cert = placement_certificate(&session, rows[0], 0, n, rooted).unwrap();
            assert_eq!(verdicts(&cert), [Ok(()), Err(RequalReason::QualifierGlues)], "{cert:?}");
            assert!(matches!(
                cert.landings[1].before,
                Some(Before::Token { kind: TokKind::Punct(kiln_lex::Punct::ColonColon), .. })
            ));
            assert_eq!(
                respell_admissible(&session, rows[0], 0, n, rooted),
                Err(RequalReason::QualifierGlues)
            );
        }
        // The second copy's chain starts at the body's `Outer`: inserting
        // before it edits the body only (one landing, after `void`), while
        // replacing `Outer::` straddles the body and the argument.
        let path = respell_admissible(&session, rows[1], 0, n, false).unwrap();
        assert_eq!(spell(fe.ast, &path, false), "N::");
        assert_eq!(
            respell_admissible(&session, rows[1], 1, n, false),
            Err(RequalReason::InsideMacroInvocation)
        );
    });
}

/// A qualifier written in a replacement list lands once per expansion.
/// Rooting it is fine after `void` but glues after the identifier `Ret`
/// the other invocation substitutes before it: refused as a whole.
#[test]
fn body_qualifier_with_one_gluing_expansion_is_refused_whole() {
    let src = concat!(
        "namespace N { struct Ret {}; struct Foo { void get(); Ret get2(); }; }\n",
        "#define DEF(R, name) R Foo::name() { return R(); }\n",
        "namespace N { DEF(void, get) DEF(Ret, get2) }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session = session(fe);
        let n = NsRef::Real(ns(ast, &["N"]));
        let rows = spelled(fe, find(src, "Foo::name"), RefRole::Nns);
        assert_eq!(rows.len(), 2, "{rows:?}");
        for &row in &rows {
            let path = respell_admissible(&session, row, 0, n, false).unwrap();
            assert_eq!(spell(ast, &path, false), "N::");
            let cert = placement_certificate(&session, row, 0, n, true).unwrap();
            assert_eq!(verdicts(&cert), [Ok(()), Err(RequalReason::QualifierGlues)], "{cert:?}");
            assert_eq!(
                respell_admissible(&session, row, 0, n, true),
                Err(RequalReason::QualifierGlues)
            );
        }
    });
}

/// The transparent operand-accessor shape: `CLASS::op_iterator
/// CLASS::op_begin()` with `CLASS` from the argument. Inserting `N::` is
/// admitted at both landings; rooting glues the second landing to the
/// `op_iterator` before it (the parser would read one qualified name).
#[test]
fn operand_accessors_shape_is_admitted_unrooted_and_refused_rooted() {
    let src = concat!(
        "namespace N { struct Foo { using op_iterator = int*; op_iterator op_begin(); }; }\n",
        "#define OPERAND_ACCESSORS(CLASS) \\\n",
        "  CLASS::op_iterator CLASS::op_begin() { return nullptr; }\n",
        "namespace N { OPERAND_ACCESSORS(Foo) }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session = session(fe);
        let n = NsRef::Real(ns(ast, &["N"]));
        let rows = spelled(fe, find(src, "(Foo)") + 1, RefRole::Nns);
        assert_eq!(rows.len(), 2, "{rows:?}");
        for &row in &rows {
            let path = respell_admissible(&session, row, 0, n, false).unwrap();
            assert_eq!(spell(ast, &path, false), "N::");
            assert_eq!(
                respell_admissible(&session, row, 0, n, true),
                Err(RequalReason::QualifierGlues)
            );
        }
        let cert = placement_certificate(&session, rows[0], 0, n, false).unwrap();
        assert_eq!(verdicts(&cert), [Ok(()), Ok(())], "{cert:?}");
        assert_eq!(
            cert.landings.iter().map(|l| l.row).collect::<Vec<_>>(),
            [Some(rows[0]), Some(rows[1])]
        );
        let cert = placement_certificate(&session, rows[0], 0, n, true).unwrap();
        assert_eq!(verdicts(&cert), [Ok(()), Err(RequalReason::QualifierGlues)], "{cert:?}");
        assert!(matches!(
            cert.landings[1].before,
            Some(Before::Token { kind: TokKind::Identifier(w), .. })
                if ast.symbols().as_str(w) == "op_iterator"
        ));
        let [op_begin] = spelled(fe, find(src, "op_begin() {"), RefRole::Redecl)[..] else {
            panic!()
        };
        let edit = respell_member_declarator_admissible(
            &session,
            op_begin,
            0,
            n,
            MemberDeclaratorForm::Unrooted,
        )
        .unwrap();
        assert_eq!(spell(ast, &edit.namespace_prefix, false), "N::");
    });
}

/// An argument forwarded through an inner invocation is followed to its
/// landing (KM-1 walks every forward), and admitted there.
#[test]
fn forwarded_argument_is_followed_to_its_landing() {
    let src = concat!(
        "namespace N { struct C { void f(); }; }\n",
        "#define INNER(K) void K::f() {}\n",
        "#define OUTER(K) INNER(K)\n",
        "namespace N { OUTER(C) }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session = session(fe);
        let n = NsRef::Real(ns(ast, &["N"]));
        let [c] = spelled(fe, find(src, "OUTER(C)") + 6, RefRole::Nns)[..] else { panic!() };
        let path = respell_admissible(&session, c, 0, n, false).unwrap();
        assert_eq!(spell(ast, &path, false), "N::");
    });
}

/// Every copy that is not delivered as a token refuses the row by name.
#[test]
fn undelivered_copies_refuse_by_name() {
    let cases = [
        ("#define M(K) int K##_v; void K::f() {}\n", LandingReason::Pasted),
        ("#define M(K) void K::f() {} const char *s = #K;\n", LandingReason::Stringized),
        ("#define DROP(x)\n#define M(K) void K::f() {} DROP(K)\n", LandingReason::Dropped),
    ];
    for (def, reason) in cases {
        let src =
            format!("namespace N {{ struct C {{ void f(); }}; }}\n{def}namespace N {{ M(C) }}\n");
        parse(&src, |fe, _, _| {
            let session = session(fe);
            let n = NsRef::Real(ns(fe.ast, &["N"]));
            let [c] = spelled(fe, find(&src, "M(C)") + 2, RefRole::Nns)[..] else {
                panic!("{src}")
            };
            assert_eq!(
                respell_admissible(&session, c, 0, n, false),
                landing(reason.clone()),
                "{src}"
            );
            let cert = placement_certificate(&session, c, 0, n, false).unwrap();
            assert_eq!(cert.admissible(), Err(RequalReason::Landing(reason)), "{cert:?}");
        });
    }
}

/// [cpp.subst], [cpp.stringize]: the expression landing proves the
/// argument edit, while the caller checks the new string literal.
#[test]
fn stringized_arguments_preserve_separate_expression_and_literal_evidence() {
    for (macros, invocation, expected_copies, expect_forwarded_literal) in [
        ("#define CHECK(c) report((c), #c)\n", "CHECK(legacy::x)", 1, false),
        (
            concat!(
                "#define PASS(s) s\n",
                "#define CHECK2(c) (report((c), PASS(#c)), report((c), #c))\n",
                "#define OUTER(c) CHECK2(c)\n",
            ),
            "OUTER(legacy::x)",
            2,
            true,
        ),
    ] {
        let src = format!(
            "bool seen; const char *text;\n\
             void report(bool value, const char *s) {{ seen = value; text = s; }}\n\
             {macros}namespace legacy {{ inline bool x = true; }}\n\
             void check() {{ {invocation}; }}\n"
        );
        let scratch = Scratch::new();
        let path = scratch.write("test.cpp", &src);
        for compat in [19, 22] {
            let edited = parse_at_compat(&path, &src, compat, |fe, _, _| {
                let opening = ns(fe.ast, &["legacy"]);
                let pp = fe.pp.record().unwrap();
                let acme = fe.ast.symbols().intern("acme");
                let session =
                    RequalSession::with_retained_openings(fe.ast, fe.sm, pp, &[opening], acme, &[])
                        .unwrap();
                let rows = spelled(fe, find(&src, "legacy::x") + "legacy::".len(), RefRole::Expr);
                assert_eq!(rows.len(), expected_copies);
                let row = rows[0];
                let target = session.projected_ref_owner(row).unwrap();
                let strict = placement_certificate(&session, row, 1, target, false).unwrap();
                assert_eq!(
                    strict.admissible(),
                    Err(RequalReason::Landing(LandingReason::Stringized))
                );
                let (path, cert) =
                    respell_stringized_argument_admissible(&session, row, 1, target, false)
                        .unwrap();
                assert_eq!(path, [acme]);
                assert_eq!(cert.admissible(), Ok(()));
                assert_eq!(cert.site, strict.site);
                let delivered: Vec<_> = cert.landings.iter().filter_map(|l| l.row).collect();
                assert_eq!(delivered, rows);
                let mut expected = Vec::new();
                let mut forwarded_literal = false;
                for made in strict.landings.iter().filter_map(|l| l.stringized_at) {
                    assert!(matches!(
                        pp.origin(fe.sm, made),
                        Origin::Made { kind: MadeKind::Stringize, .. }
                    ));
                    let fates: Vec<_> = pp.fates_of_made(fe.sm, made).collect();
                    let [Fate::Delivered { at }] = fates[..] else { panic!("{fates:?}") };
                    forwarded_literal |= at != made;
                    expected.push(at);
                }
                assert_eq!(forwarded_literal, expect_forwarded_literal);
                let received: Vec<_> =
                    cert.landings.iter().filter_map(|l| l.stringized_at).collect();
                assert_eq!(received, expected);
                expected.sort_unstable();
                expected.dedup();
                assert_eq!(expected.len(), expected_copies);
                assert_eq!(
                    respell_admissible(&session, row, 1, target, false),
                    landing(LandingReason::Stringized)
                );

                let extent = cert.site.lo as usize..cert.site.hi as usize;
                assert_eq!(&src[extent.clone()], "legacy::x");
                let mut edited = src.clone();
                edited.replace_range(extent, &format!("{}x", spell(fe.ast, &path, false)));
                edited.replacen("namespace legacy", "namespace acme", 1)
            });

            let program = format!(
                "{edited}\nint main() {{ check(); if (!seen || !text) return 1;\n\
                 const char *expected = \"acme::x\";\n\
                 while (*expected && *text == *expected) {{ ++expected; ++text; }}\n\
                 return *expected != *text; }}\n"
            );
            let input = scratch.write("applied.cpp", &program);
            let exe = input.with_extension("run");
            let compiler = format!("clang++-{compat}");
            let output = match std::process::Command::new(&compiler)
                .arg("-std=c++20")
                .arg(&input)
                .arg("-o")
                .arg(&exe)
                .output()
            {
                Ok(output) => output,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => panic!("{compiler}: {e}"),
            };
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            assert!(std::process::Command::new(&exe).status().unwrap().success(), "{program}");
        }
    }
}

/// [cpp.concat], [cpp.stringize]: opting in for literals does not bypass
/// a paste of the same argument.
#[test]
fn stringized_argument_opt_in_still_refuses_a_pasted_copy() {
    let src = concat!(
        "namespace N { struct C { void f(); }; }\n",
        "#define M(K) const char *s = #K; int K##_v; void K::f() {}\n",
        "namespace N { M(C) }\n"
    );
    let scratch = Scratch::new();
    let path = scratch.write("test.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let session = session(fe);
            let target = NsRef::Real(ns(fe.ast, &["N"]));
            let [row] = spelled(fe, find(src, "M(C)") + 2, RefRole::Nns)[..] else { panic!() };
            assert_eq!(
                respell_stringized_argument_admissible(&session, row, 0, target, false),
                Err(RequalReason::Landing(LandingReason::Pasted))
            );
        });
    }
}

/// [cpp.concat], [cpp.pragma.op], [cpp.subst]: the made literal must
/// itself reach the client unchanged exactly once.
#[test]
fn transformed_stringized_copies_still_refuse() {
    for (replacement, reason) in [
        ("wide((c), L ## #c)", LandingReason::Pasted),
        ("udl((c), #c ## _q)", LandingReason::Pasted),
        // The #c literal reaches [cpp.pragma.op] destringizing, so it is a
        // directive operand (WP-4972), not an unrecorded copy.
        ("plain((c), \"\"); _Pragma(#c)", LandingReason::Directive),
        ("twice((c), COPY(#c))", LandingReason::Unrecorded),
    ] {
        let src = format!(
            "void wide(bool, const wchar_t *);\n\
             void udl(bool, int);\n\
             int operator\"\"_q(const char *, __SIZE_TYPE__);\n\
             void plain(bool, const char *);\n\
             void twice(bool, const char *, const char *);\n\
             #define COPY(s) s, s\n\
             #define CHECK(c) {replacement}\n\
             namespace legacy {{ inline bool x = true; }}\n\
             void check() {{ CHECK(legacy::x); }}\n"
        );
        let scratch = Scratch::new();
        let path = scratch.write("test.cpp", &src);
        for compat in [19, 22] {
            parse_at_compat(&path, &src, compat, |fe, _, _| {
                let opening = ns(fe.ast, &["legacy"]);
                let pp = fe.pp.record().unwrap();
                let acme = fe.ast.symbols().intern("acme");
                let session =
                    RequalSession::with_retained_openings(fe.ast, fe.sm, pp, &[opening], acme, &[])
                        .unwrap();
                let [row] =
                    spelled(fe, find(&src, "legacy::x") + "legacy::".len(), RefRole::Expr)[..]
                else {
                    panic!("{src}")
                };
                let target = session.projected_ref_owner(row).unwrap();
                assert_eq!(
                    respell_admissible(&session, row, 1, target, false),
                    landing(LandingReason::Stringized),
                    "{replacement}, compat {compat}"
                );
                assert_eq!(
                    respell_stringized_argument_admissible(&session, row, 1, target, false),
                    Err(RequalReason::Landing(reason.clone())),
                    "{replacement}, compat {compat}"
                );
            });
        }
    }
}

/// An edit whose bytes straddle the body (`N::`) and the argument (`K`)
/// is no single written run.
#[test]
fn edit_straddling_body_and_argument_is_refused() {
    let src = concat!(
        "namespace N { struct C { void f(); }; }\n",
        "namespace M { }\n",
        "#define SD(K) void N::K::f() {}\n",
        "SD(C)\n",
    );
    parse(src, |fe, _, _| {
        let session = session(fe);
        let m = NsRef::Real(ns(fe.ast, &["M"]));
        let [f] = spelled(fe, find(src, "f() {}"), RefRole::Redecl)[..] else { panic!() };
        assert_eq!(
            respell_admissible(&session, f, 1, m, false),
            Err(RequalReason::InsideMacroInvocation)
        );
        assert_eq!(
            placement_certificate(&session, f, 1, m, false).unwrap_err(),
            RequalReason::InsideMacroInvocation
        );
    });
}

/// Without a full preprocessing record there are no landings to certify.
#[test]
fn structure_record_refuses_with_no_record() {
    let src = concat!(
        "namespace N { struct C { void f(); }; }\n",
        "#define DEF(K) void K::f() {}\n",
        "namespace N { DEF(C) }\n",
    );
    let scratch = Scratch::new();
    let path = scratch.write("test.cpp", src);
    let args = ["-std=c++20", "-fsyntax-only", path.to_str().unwrap()].map(str::to_owned);
    let mut opts = options();
    opts.pp_record_scope = PpRecordScope::Structure;
    let report = run_front_end("kiln++", &args, opts, |fe| {
        let session = session(fe);
        let n = NsRef::Real(ns(fe.ast, &["N"]));
        let [c] = spelled(fe, find(src, "DEF(C)") + 4, RefRole::Nns)[..] else { panic!() };
        assert_eq!(respell_admissible(&session, c, 0, n, false), landing(LandingReason::NoRecord));
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
}

/// A `Full` record carried with a PCH snapshot comes with the prefix's
/// fate logs, so it is not `RESTORED` and requal answers through it exactly
/// as through the live record (the library entry refuses `-include-pch`, so
/// the record is carried through the snapshot calls a PCH uses). The live
/// answer comes from a parse of its own: a unit's placement index is built
/// for the first record queried.
#[test]
fn pch_carried_record_answers_as_the_live_record() {
    let src = concat!(
        "namespace N { struct C { void f(); }; }\n",
        "#define DEF(K) void K::f() {}\n",
        "namespace N { DEF(C) }\n",
    );
    let answers = |fe: &FrontEnd<'_, '_>, session: &RequalSession<'_, '_>| {
        let n = NsRef::Real(ns(fe.ast, &["N"]));
        let [c] = spelled(fe, find(src, "DEF(C)") + 4, RefRole::Nns)[..] else { panic!() };
        [false, true].map(|rooted| {
            respell_admissible(session, c, 0, n, rooted).map(|path| spell(fe.ast, &path, rooted))
        })
    };
    let live = parse(src, |fe, _, _| answers(fe, &session(fe)));
    assert_eq!(live, [Ok("N::".to_owned()), Ok("::N::".to_owned())]);
    let carried = parse(src, |fe, _, _| {
        // Only the record: the main file is still open here.
        let mut w = kiln_snap::Writer::new();
        fe.pp.snap_put_record(&mut w);
        let bytes = w.into_bytes();
        let mut opts = kiln_pp::PpOptions::new(kiln_lex::Std::Cxx20);
        opts.pp_record = true;
        let diags = kiln_diag::DiagEngine::new(
            fe.sm,
            &kiln_diag::DiagOptions::default(),
            kiln_diag::MemorySink::new(),
        );
        let mut pp = kiln_pp::Preprocessor::new(fe.sm, &diags, fe.ast.symbols(), opts);
        let mut r = kiln_snap::Reader::new(&bytes);
        assert_eq!(pp.snap_restore_record(&mut r).unwrap(), kiln_pp::RecordCarry::Restored);
        let record = pp.record().unwrap();
        assert!(!record.gaps().contains(kiln_pp::RecordFlags::RESTORED), "{:?}", record.gaps());
        assert!(record.restored_why().is_empty(), "{:?}", record.restored_why());
        answers(fe, &RequalSession::new(fe.ast, fe.sm, record, &NsCounterfactual::NONE))
    });
    assert_eq!(carried, live);
}

/// A PCH built without recording carries no record: the consumer's record
/// lacks the prefix's delivery logs, is `RESTORED` (`not-carried`), and
/// requal refuses with `Restored`.
#[test]
fn pch_not_carried_record_refuses_with_restored() {
    let src = concat!(
        "namespace N { struct C { void f(); }; }\n",
        "#define DEF(K) void K::f() {}\n",
        "namespace N { DEF(C) }\n",
    );
    parse(src, |fe, _, _| {
        // The producer records nothing, so it writes no record.
        let bytes: Vec<u8> = Vec::new();
        let mut opts = kiln_pp::PpOptions::new(kiln_lex::Std::Cxx20);
        opts.pp_record = true;
        let diags = kiln_diag::DiagEngine::new(
            fe.sm,
            &kiln_diag::DiagOptions::default(),
            kiln_diag::MemorySink::new(),
        );
        let mut pp = kiln_pp::Preprocessor::new(fe.sm, &diags, fe.ast.symbols(), opts);
        let mut r = kiln_snap::Reader::new(&bytes);
        assert_eq!(pp.snap_restore_record(&mut r).unwrap(), kiln_pp::RecordCarry::NotCarried);
        let record = pp.record().unwrap();
        assert!(record.gaps().contains(kiln_pp::RecordFlags::RESTORED));
        assert_eq!(record.restored_why(), kiln_pp::RestoredWhy::NOT_CARRIED);
        let session = RequalSession::new(fe.ast, fe.sm, record, &NsCounterfactual::NONE);
        let n = NsRef::Real(ns(fe.ast, &["N"]));
        let [c] = spelled(fe, find(src, "DEF(C)") + 4, RefRole::Nns)[..] else { panic!() };
        assert_eq!(respell_admissible(&session, c, 0, n, false), landing(LandingReason::Restored));
    });
}

/// C2 (KM-3 Q1): KM-1 `fates` of an argument's first written token and
/// KM-4 `carried` of the parameter use agree on where it was received.
#[test]
fn km1_fates_and_km4_carried_agree_on_an_arguments_first_token() {
    let src = concat!(
        "#define ONE(x) int x;\n",
        "#define TWO(x, y) x y; x y##2;\n",
        "ONE(a) ONE(b) TWO(int, d) TWO(long, e)\n",
    );
    let scratch = Scratch::new();
    let path = scratch.write("test.cpp", src);
    let args = ["-std=c++20", "-fsyntax-only", path.to_str().unwrap()].map(str::to_owned);
    let report = run_front_end("kiln++", &args, options(), |fe| {
        let sm = fe.sm;
        let pp = fe.pp.record().unwrap();
        let def = |name: &str| {
            DefIx::from_index(
                pp.defs()
                    .iter()
                    .rposition(|d| fe.ast.symbols().as_str(d.def.name()) == name)
                    .unwrap(),
            )
        };
        let file =
            |needle: &str| sm.loc(fe.main_file.unwrap(), u32::try_from(find(src, needle)).unwrap());
        let mut checked = 0;
        for (name, p, firsts) in [
            ("ONE", 0, &["ONE(a)", "ONE(b)"][..]),
            ("TWO", 0, &["int, d", "long, e"][..]),
            ("TWO", 1, &["d)", "e)"][..]),
        ] {
            let d = def(name);
            for u in pp.param_uses(d, p) {
                let carried: Vec<_> = pp.carried(sm, d, u.tok).collect();
                assert_eq!(carried.len(), firsts.len());
                for (&(_, c), needle) in carried.iter().zip(firsts) {
                    let mut w = file(needle);
                    if needle.starts_with(name) {
                        w = w.with_offset(u32::try_from(name.len()).unwrap() + 1);
                    }
                    let delivered: Vec<Loc> = pp
                        .fates(sm, w)
                        .filter_map(|(_, f)| match f {
                            Fate::Delivered { at } => Some(at),
                            _ => None,
                        })
                        .collect();
                    match c {
                        Carried::Delivered { first, .. } => {
                            assert!(
                                delivered.contains(&first),
                                "{name} {needle}: {c:?} {delivered:?}"
                            );
                            checked += 1;
                        }
                        // `y##2`: KM-1 names the paste for that copy.
                        Carried::Pasted { .. } => assert!(
                            pp.fates(sm, w).any(|(_, f)| matches!(f, Fate::Pasted { .. })),
                            "{name} {needle}"
                        ),
                        other => panic!("{name} {needle}: {other:?}"),
                    }
                }
            }
        }
        assert_eq!(checked, 8);
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
}

/// F1 (r2): an added component spelled like a parameter of the macro that
/// holds the site would be replaced by the argument in every expansion
/// (`N::g()` in `CALL(N)` becomes `0::g()`): refused at the site, rooted or
/// not, for an expression row and a nested-name-specifier row.
#[test]
fn added_component_spelling_a_parameter_is_refused() {
    let src = concat!(
        "namespace N { void g(); }\n",
        "namespace N {\n",
        "#define CALL(N) ((void)(N), g())\n",
        "void h() { CALL(0); }\n",
        "}\n",
    );
    parse(src, |fe, _, _| {
        let session = session(fe);
        let n = NsRef::Real(ns(fe.ast, &["N"]));
        let [g] = spelled(fe, find(src, "g())"), RefRole::Expr)[..] else { panic!() };
        for rooted in [false, true] {
            assert_eq!(
                requal_admissible(&session, g, n, rooted),
                landing(LandingReason::QualifierIsParameter),
                "rooted {rooted}"
            );
            assert_eq!(
                placement_certificate(&session, g, 0, n, rooted).unwrap_err(),
                RequalReason::Landing(LandingReason::QualifierIsParameter)
            );
        }
    });
    let src = concat!(
        "namespace N { struct C { void f(); }; }\n",
        "#define DEF(N) void C::f() { (void)N; }\n",
        "namespace N { DEF(0) }\n",
    );
    parse(src, |fe, _, _| {
        let session = session(fe);
        let n = NsRef::Real(ns(fe.ast, &["N"]));
        let [c] = spelled(fe, find(src, "C::f"), RefRole::Nns)[..] else { panic!() };
        for rooted in [false, true] {
            assert_eq!(
                respell_admissible(&session, c, 0, n, rooted),
                landing(LandingReason::QualifierIsParameter),
                "rooted {rooted}"
            );
        }
    });
}

/// F1 (r2): `__VA_ARGS__` and `__VA_OPT__` are parameters of a variadic
/// definition's replacement list too; a component spelled like a parameter
/// of another macro, or like none, is admitted.
#[test]
fn added_component_spelling_va_args_is_refused() {
    for (outer, reason) in [
        ("__VA_ARGS__", Some(LandingReason::QualifierIsParameter)),
        ("__VA_OPT__", Some(LandingReason::QualifierIsParameter)),
        ("P", None),
    ] {
        let src = format!(
            "namespace {outer} {{ void g(); }}\n\
             #define OTHER(P) P\n\
             #define CALL(...) ((void)0, g())\n\
             namespace {outer} {{ void h() {{ CALL(1); }} }}\n",
        );
        // `__VA_ARGS__` and `__VA_OPT__` outside a variadic replacement
        // list only warn.
        let scratch = Scratch::new();
        let path = scratch.write("test.cpp", &src);
        let args = ["-std=c++20", "-fsyntax-only", "-w", path.to_str().unwrap()].map(str::to_owned);
        let report = run_front_end("kiln++", &args, options(), |fe| {
            let session = session(fe);
            let target = fe.ast.first(lookup(fe.ast, fe.ast.tu, outer));
            let [g] = spelled(fe, find(&src, "g())"), RefRole::Expr)[..] else { panic!("{src}") };
            let got = requal_admissible(&session, g, NsRef::Real(target), false);
            match reason {
                Some(reason) => assert_eq!(got, landing(reason), "{src}"),
                None => assert_eq!(spell(fe.ast, &got.unwrap(), false), format!("{outer}::")),
            }
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?}\n{src}", report.first_error);
        report.value.expect("checked");
    }
}

/// F2 (r2): a name received from a macro expansion is looked up at its
/// outermost invocation, where declarations and using-directives written
/// earlier in the same expansion are not yet visible. Such a lookup is
/// refused (the file-text control sees them and refuses for its own
/// reason).
#[test]
fn declarations_earlier_in_the_same_expansion_refuse_the_lookup() {
    let body = "namespace B { namespace A { void f(); } void use() { f(); } }";
    let pre = "namespace A { void f(); }\nusing namespace A;\n";
    let src = format!("{pre}#define M {body}\nM\n");
    parse(&src, |fe, _, _| {
        let session = session(fe);
        let a = NsRef::Real(ns(fe.ast, &["A"]));
        let [f] = spelled(fe, find(&src, "f(); } }"), RefRole::Expr)[..] else { panic!() };
        assert_eq!(
            requal_admissible(&session, f, a, false),
            landing(LandingReason::EarlierInExpansion)
        );
    });
    let file = format!("{pre}{body}\n");
    parse(&file, |fe, _, _| {
        let session = session(fe);
        let a = NsRef::Real(ns(fe.ast, &["A"]));
        let f = row(fe, find(&file, "f(); } }"), RefRole::Expr);
        assert_eq!(requal_admissible(&session, f, a, false), Err(RequalReason::QualifierUnstable));
    });

    let pre = concat!(
        "namespace A { void f(); }\n",
        "namespace B { namespace A { void f(); } }\n",
        "using namespace A;\n",
    );
    let body = "void use() { using namespace B; f(); }";
    let src = format!("{pre}#define U {body}\nU\n");
    parse(&src, |fe, _, _| {
        let session = session(fe);
        let a = NsRef::Real(ns(fe.ast, &["A"]));
        let [f] = spelled(fe, src.rfind("f(); }").unwrap(), RefRole::Expr)[..] else { panic!() };
        assert_eq!(
            requal_admissible(&session, f, a, false),
            landing(LandingReason::EarlierInExpansion)
        );
    });
    let file = format!("{pre}{body}\n");
    parse(&file, |fe, _, _| {
        let session = session(fe);
        let a = NsRef::Real(ns(fe.ast, &["A"]));
        let f = row(fe, file.rfind("f(); }").unwrap(), RefRole::Expr);
        assert_eq!(requal_admissible(&session, f, a, false), Err(RequalReason::NoEvidence));
    });
}

/// F2 (r2): what the same expansion declares after the name, or under
/// other names, leaves the lookup alone.
#[test]
fn declarations_later_in_the_expansion_or_of_other_names_are_admitted() {
    let src = concat!(
        "namespace A { void f(); }\n",
        "#define M void use() { int x = 0; (void)x; f(); } namespace A { void later(); }\n",
        "namespace A { M }\n",
    );
    parse(src, |fe, _, _| {
        let session = session(fe);
        let a = NsRef::Real(ns(fe.ast, &["A"]));
        let [f] = spelled(fe, src.rfind("f(); }").unwrap(), RefRole::Expr)[..] else { panic!() };
        let path = requal_admissible(&session, f, a, false).unwrap();
        assert_eq!(spell(fe.ast, &path, false), "A::");
    });
}

/// F3 (r2): a definition that redefines the macro, or that a later
/// definition redefines, must keep its replacement list identical to the
/// other's ([cpp.replace.general]/2): editing one is refused.
#[test]
fn editing_an_identically_redefined_macro_is_refused() {
    let src = concat!(
        "namespace N { void f(); }\n",
        "#define CALLEE f\n",
        "#define CALLEE f\n",
        "namespace N { void h() { CALLEE(); } }\n",
    );
    parse(src, |fe, _, _| {
        let session = session(fe);
        let n = NsRef::Real(ns(fe.ast, &["N"]));
        let [f] = spelled(fe, src.rfind("CALLEE f").unwrap() + 7, RefRole::Expr)[..] else {
            panic!()
        };
        for rooted in [false, true] {
            assert_eq!(
                requal_admissible(&session, f, n, rooted),
                landing(LandingReason::MacroRedefined)
            );
        }
    });
    // The first of two identical definitions, expanded before the second.
    let src = concat!(
        "namespace N { void f(); }\n",
        "#define CALLEE f\n",
        "namespace N { void h() { CALLEE(); } }\n",
        "#define CALLEE f\n",
    );
    parse(src, |fe, _, _| {
        let session = session(fe);
        let n = NsRef::Real(ns(fe.ast, &["N"]));
        let [f] = spelled(fe, find(src, "CALLEE f") + 7, RefRole::Expr)[..] else { panic!() };
        assert_eq!(
            requal_admissible(&session, f, n, false),
            landing(LandingReason::MacroRedefined)
        );
    });
    // After `#undef`, a redefinition need not be identical: admitted.
    let src = concat!(
        "namespace N { void f(); }\n",
        "#define CALLEE f\n",
        "#undef CALLEE\n",
        "#define CALLEE f\n",
        "namespace N { void h() { CALLEE(); } }\n",
    );
    parse(src, |fe, _, _| {
        let session = session(fe);
        let n = NsRef::Real(ns(fe.ast, &["N"]));
        let [f] = spelled(fe, src.rfind("CALLEE f").unwrap() + 7, RefRole::Expr)[..] else {
            panic!()
        };
        let path = requal_admissible(&session, f, n, false).unwrap();
        assert_eq!(spell(fe.ast, &path, false), "N::");
    });
}

/// Requalifies `CALLEE`'s `f` (the definition spelled at `offset`) under
/// `N`, rooted and not: the results, unrooted first.
fn requal_callee(src: &str, offset: usize) -> Vec<Result<String, RequalReason>> {
    parse(src, |fe, _, _| {
        let session = session(fe);
        let n = NsRef::Real(ns(fe.ast, &["N"]));
        let [f] = spelled(fe, offset, RefRole::Expr)[..] else { panic!() };
        [false, true]
            .map(|rooted| {
                requal_admissible(&session, f, n, rooted).map(|p| spell(fe.ast, &p, rooted))
            })
            .to_vec()
    })
}

fn redefined() -> Vec<Result<String, RequalReason>> {
    vec![Err(RequalReason::Landing(LandingReason::MacroRedefined)); 2]
}

/// F5 (r3): a definition made while its macro is pushed, and the pushed
/// definition a `pop_macro` restores, are linked like a redefinition
/// ([cpp.replace.general]/2): editing either is refused, whether the use
/// comes after the pop (the restored list) or before it (the pushed-over
/// one).
#[test]
fn a_redefinition_across_push_and_pop_macro_is_refused() {
    let after_pop = concat!(
        "namespace N { void f(); }\n",
        "#define CALLEE f\n",
        "#pragma push_macro(\"CALLEE\")\n",
        "#define CALLEE f\n",
        "#pragma pop_macro(\"CALLEE\")\n",
        "namespace N { void h() { CALLEE(); } }\n",
    );
    assert_eq!(requal_callee(after_pop, find(after_pop, "CALLEE f") + 7), redefined());
    let before_pop = concat!(
        "namespace N { void f(); }\n",
        "#define CALLEE f\n",
        "#pragma push_macro(\"CALLEE\")\n",
        "#define CALLEE f\n",
        "namespace N { void h() { CALLEE(); } }\n",
        "#pragma pop_macro(\"CALLEE\")\n",
    );
    assert_eq!(requal_callee(before_pop, before_pop.rfind("CALLEE f").unwrap() + 7), redefined());
}

/// F5 (r3), fail-closed edges: an `#undef` while pushed does not unlink a
/// later definition from the one the pop restores; a redefinition that is
/// itself undefined before the pop stays linked; nested pushes link the
/// definition restored by each pop.
#[test]
fn push_macro_redefinition_edges_are_refused() {
    // `#undef` then `#define` while pushed: the pop brings the first back.
    let undef_then_define = concat!(
        "namespace N { void f(); }\n",
        "#define CALLEE f\n",
        "#pragma push_macro(\"CALLEE\")\n",
        "#undef CALLEE\n",
        "#define CALLEE f\n",
        "namespace N { void g() { CALLEE(); } }\n",
        "#pragma pop_macro(\"CALLEE\")\n",
        "namespace N { void h() { CALLEE(); } }\n",
    );
    let src = undef_then_define;
    assert_eq!(requal_callee(src, find(src, "CALLEE f") + 7), redefined());
    assert_eq!(requal_callee(src, src.rfind("CALLEE f").unwrap() + 7), redefined());
    // A redefinition of the pushed macro, undefined before the pop: the pop
    // ends no definition, yet both are linked.
    let define_then_undef = concat!(
        "namespace N { void f(); }\n",
        "#define CALLEE f\n",
        "#pragma push_macro(\"CALLEE\")\n",
        "#define CALLEE f\n",
        "namespace N { void g() { CALLEE(); } }\n",
        "#undef CALLEE\n",
        "#pragma pop_macro(\"CALLEE\")\n",
        "namespace N { void h() { CALLEE(); } }\n",
    );
    let src = define_then_undef;
    assert_eq!(requal_callee(src, find(src, "CALLEE f") + 7), redefined());
    assert_eq!(requal_callee(src, src.rfind("CALLEE f").unwrap() + 7), redefined());
    // Nested: push, push, redefine, pop, pop.
    let nested = concat!(
        "namespace N { void f(); }\n",
        "#define CALLEE f\n",
        "#pragma push_macro(\"CALLEE\")\n",
        "#pragma push_macro(\"CALLEE\")\n",
        "#define CALLEE f\n",
        "namespace N { void g() { CALLEE(); } }\n",
        "#pragma pop_macro(\"CALLEE\")\n",
        "#pragma pop_macro(\"CALLEE\")\n",
        "namespace N { void h() { CALLEE(); } }\n",
    );
    let src = nested;
    assert_eq!(requal_callee(src, find(src, "CALLEE f") + 7), redefined());
    assert_eq!(requal_callee(src, src.rfind("CALLEE f").unwrap() + 7), redefined());
}

/// F5 (r3) controls: a push and pop with no definition between (with or
/// without an `#undef` there), and a definition made while the pushed
/// macro was undefined, link nothing: admitted as before.
#[test]
fn push_and_pop_without_a_redefinition_are_admitted() {
    let admitted = || vec![Ok("N::".to_string()), Ok("::N::".to_string())];
    let plain = concat!(
        "namespace N { void f(); }\n",
        "#define CALLEE f\n",
        "#pragma push_macro(\"CALLEE\")\n",
        "#pragma pop_macro(\"CALLEE\")\n",
        "namespace N { void h() { CALLEE(); } }\n",
    );
    assert_eq!(requal_callee(plain, find(plain, "CALLEE f") + 7), admitted());
    let undef_only = concat!(
        "namespace N { void f(); }\n",
        "#define CALLEE f\n",
        "#pragma push_macro(\"CALLEE\")\n",
        "#undef CALLEE\n",
        "#pragma pop_macro(\"CALLEE\")\n",
        "namespace N { void h() { CALLEE(); } }\n",
    );
    assert_eq!(requal_callee(undef_only, find(undef_only, "CALLEE f") + 7), admitted());
    let pushed_undefined = concat!(
        "namespace N { void f(); }\n",
        "#pragma push_macro(\"CALLEE\")\n",
        "#define CALLEE f\n",
        "namespace N { void h() { CALLEE(); } }\n",
        "#pragma pop_macro(\"CALLEE\")\n",
    );
    let src = pushed_undefined;
    assert_eq!(requal_callee(src, find(src, "CALLEE f") + 7), admitted());
}

/// F2 (r2): the operand-accessor shape defines several members in one
/// expansion; the earlier definitions declare other names than the class
/// and namespace looked up, so every `CLASS` copy stays admitted.
#[test]
fn operand_accessors_with_several_definitions_stay_admitted() {
    let src = concat!(
        "namespace N { struct Foo {\n",
        "  using op_iterator = int*; using const_op_iterator = const int*;\n",
        "  op_iterator op_begin(); const_op_iterator op_begin() const; unsigned getNumOperands() const;\n",
        "}; }\n",
        "#define OPERAND_ACCESSORS(CLASS) \\\n",
        "  CLASS::op_iterator CLASS::op_begin() { return nullptr; } \\\n",
        "  CLASS::const_op_iterator CLASS::op_begin() const { return nullptr; } \\\n",
        "  unsigned CLASS::getNumOperands() const { unsigned i = 0; return i; }\n",
        "namespace N { OPERAND_ACCESSORS(Foo) }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session = session(fe);
        let n = NsRef::Real(ns(ast, &["N"]));
        let rows = spelled(fe, find(src, "(Foo)") + 1, RefRole::Nns);
        assert_eq!(rows.len(), 5, "{rows:?}");
        for &row in &rows {
            let path = respell_admissible(&session, row, 0, n, false).unwrap();
            assert_eq!(spell(ast, &path, false), "N::");
        }
        let cert = placement_certificate(&session, rows[0], 0, n, false).unwrap();
        assert_eq!(verdicts(&cert), [const { Ok(()) }; 5], "{cert:?}");
    });
}

/// F2 (r2): a namespace opened earlier in the same expansion and still
/// open at the name encloses it, but the query finds lexical openings by
/// file position, at the invocation: refused whatever its name (here
/// conservatively: `A::f` would still find `::A`). One already closed
/// there is not.
#[test]
fn namespace_opened_earlier_in_the_expansion_refuses_the_lookup() {
    let src = concat!(
        "namespace A { void f(); }\n",
        "#define M namespace B { void use() { f(); } }\n",
        "namespace A { M }\n",
    );
    parse(src, |fe, _, _| {
        let session = session(fe);
        let a = NsRef::Real(ns(fe.ast, &["A"]));
        let [f] = spelled(fe, src.rfind("f(); }").unwrap(), RefRole::Expr)[..] else { panic!() };
        assert_eq!(
            requal_admissible(&session, f, a, false),
            landing(LandingReason::EarlierInExpansion)
        );
    });
    let src = concat!(
        "namespace A { void f(); }\n",
        "#define M namespace B { } void use() { f(); }\n",
        "namespace A { M }\n",
    );
    parse(src, |fe, _, _| {
        let session = session(fe);
        let a = NsRef::Real(ns(fe.ast, &["A"]));
        let [f] = spelled(fe, src.rfind("f(); }").unwrap(), RefRole::Expr)[..] else { panic!() };
        let path = requal_admissible(&session, f, a, false).unwrap();
        assert_eq!(spell(fe.ast, &path, false), "A::");
    });
}
