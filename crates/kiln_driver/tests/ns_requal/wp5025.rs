//! Placement certificates (KM-3; spec/ast.md "Namespace qualifier edits at
//! a written site", macro-received names): an edit whose bytes are one
//! written run in argument text or a replacement list is admitted when the
//! boundary rules hold at the site and at every landing of those bytes, and
//! refused whole, with a named reason, otherwise ([cpp.subst], [cpp.rescan],
//! [lex.pptoken], [basic.lookup.qual]).

use kiln_driver::{Before, LandingReason, placement_certificate};
use kiln_lex::TokKind;
use kiln_pp::{Carried, DefIx, Fate, PpRecordScope};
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
    cert.landings.iter().map(|l| l.verdict).collect()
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
            assert_eq!(respell_admissible(&session, c, 0, n, false), landing(reason), "{src}");
            let cert = placement_certificate(&session, c, 0, n, false).unwrap();
            assert_eq!(cert.admissible(), Err(RequalReason::Landing(reason)), "{cert:?}");
        });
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

/// A record restored from a PCH snapshot lacks the prefix's delivery logs
/// (the library entry refuses `-include-pch`, so the record is carried
/// through the snapshot calls a PCH uses).
#[test]
fn pch_restored_record_refuses_with_restored() {
    let src = concat!(
        "namespace N { struct C { void f(); }; }\n",
        "#define DEF(K) void K::f() {}\n",
        "namespace N { DEF(C) }\n",
    );
    parse(src, |fe, _, _| {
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
        assert!(record.gaps().contains(kiln_pp::RecordFlags::RESTORED));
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
