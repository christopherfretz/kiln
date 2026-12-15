//! A7 receipts on every session constructor with embedded placement checks.

use std::process::Command;

use kiln_ast::names::DeclName;
use kiln_driver::{
    AddedUsingDirective, AssumedExternalMacros, AssumedPasteName, AssumedPasteProducts,
    OpeningWrapSegment, PasteNameRole, PlacementAssumptions, PlacementOptions, SplitDirectivePair,
    SplitGuardedImport, SplitSide,
};
use kiln_pp::PpRecordScope;
use kiln_source::Loc;

use super::*;

const LOG: &str = "#ifndef LOG\n#define LOG(x) GTEST_##x\n#endif\n";
const PREFIX: &str = "int LOG(FATAL);\n";

fn sessions(header: &str, body: &str, check: impl Fn(&FrontEnd<'_, '_>, &str) + Sync) {
    let source = format!("{LOG}{body}");
    let sources = Sources::new(header, &source);
    for compat in ["19", "22"] {
        let path = sources.0.join("main.cpp");
        let native = Command::new(format!("clang++-{compat}"))
            .args(["-std=c++20", "-fsyntax-only"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(native.status.success(), "{}", String::from_utf8_lossy(&native.stderr));
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            let mut opts = FrontEndOptions::default();
            opts.pp_record = true;
            opts.pp_record_scope = scope;
            opts.written_refs = true;
            opts.decl_extents = true;
            opts.token_table = true;
            opts.record_lookups = true;
            let args = [
                "-std=c++20".into(),
                "-fsyntax-only".into(),
                format!("-fclang-compat={compat}"),
                path.to_str().unwrap().to_owned(),
            ];
            let result = run_front_end("kiln++", &args, opts, |fe| {
                assert_eq!(fe.pp.record().unwrap().scope(), scope);
                check(fe, &source);
            })
            .unwrap();
            assert_eq!(result.errors, 0, "{:?}", result.first_error);
            assert!(result.value.is_some());
        }
    }
}

fn at(fe: &FrontEnd<'_, '_>, source: &str, marker: &str) -> Loc {
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(source.find(marker).unwrap()).unwrap())
}

/// Discovery and replay use independent A5 and A7 policies. A plain
/// placement contributes to the union but is neither a cut nor a directive.
fn roundtrip<'a, 'c>(
    cut: bool,
    directive: bool,
    make: impl Fn(&PlacementOptions) -> Result<RequalSession<'a, 'c>, RequalReason>,
) {
    let base = PlacementOptions::with_a5_allowlist(["LOG"]);
    assert!(make(&base).is_err());
    assert!(make(&base.clone().with_a7_allowlist(["unrelated"])).is_err());
    assert!(make(&PlacementOptions::off().with_a7_discover_all()).is_err());
    let products = AssumedPasteProducts::Known(
        [AssumedPasteName { name: "GTEST_FATAL".to_owned(), role: PasteNameRole::Product }].into(),
    );
    let group = |applies| if applies { &products } else { &AssumedPasteProducts::None };
    let mut bits = None;
    for options in [
        base.clone().with_a7_discover_all(),
        base.clone().with_a7_allowlist(["GTEST_FATAL"]),
        base.with_a7_allowlist(["GTEST_FATAL", "unrelated"]),
    ] {
        let session = make(&options).unwrap_or_else(|err| panic!("{options:?}: {err:?}"));
        assert_eq!(session.placement_options(), &options);
        let a7 = PlacementAssumptions::A7_PASTE_PRODUCTS;
        let actual = session.placement_assumptions();
        assert!(actual.contains(a7));
        assert_eq!(*bits.get_or_insert(actual), actual);
        assert_eq!(session.split_cut_placement_assumptions().contains(a7), cut);
        assert_eq!(session.directive_placement_assumptions().contains(a7), directive);
        assert_eq!(session.assumed_paste_products(), products);
        assert_eq!(session.split_cut_assumed_paste_products(), group(cut));
        assert_eq!(session.directive_assumed_paste_products(), group(directive));
        assert_eq!(
            session.assumed_external_macros(),
            AssumedExternalMacros::Known(["LOG".to_owned()].into())
        );
    }
}

#[test]
fn wp5315_explicit_placements() {
    let body =
        format!("{PREFIX}namespace origin {{ int moved(); }}\nnamespace dest {{ int stay(); }}\n");
    sessions("", &body, |fe, source| {
        let from = opening(fe, "main.cpp", "origin");
        let to = opening(fe, "main.cpp", "dest");
        let moved = fe
            .ast
            .lookup_local(from, DeclName::ident(fe.ast.symbols().intern("moved")))
            .single()
            .unwrap();
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(to), moved)],
            remove: &[(NsRef::Real(from), moved)],
            ..NsCounterfactual::NONE
        };
        let placements = [(moved, at(fe, source, "int stay();"))];
        let pp = fe.pp.record().unwrap();
        let plain = RequalSession::new(fe.ast, fe.sm, pp, &cf);
        assert_eq!(plain.assumed_paste_products(), AssumedPasteProducts::None);
        roundtrip(false, false, |opt| {
            RequalSession::with_placements_options(fe.ast, fe.sm, pp, &cf, &placements, opt)
        });
    });
}

#[test]
fn wp5315_split_nested_and_retained_openings() {
    let body = format!("{PREFIX}namespace legacy {{\n  int move();\n  int stay();\n}}\n");
    sessions("", &body, |fe, source| {
        let pp = fe.pp.record().unwrap();
        let legacy = opening(fe, "main.cpp", "legacy");
        let new = fe.ast.symbols().intern("moved_ns");
        let cut = at(fe, source, "  int stay();");
        let segments = [
            OpeningWrapSegment {
                opening: legacy,
                start: None,
                end: Some(cut),
                side: SplitSide::Moved,
            },
            OpeningWrapSegment {
                opening: legacy,
                start: Some(cut),
                end: None,
                side: SplitSide::Retained,
            },
        ];
        let added = [AddedUsingDirective {
            at: at(fe, source, "  int move();"),
            written: &[new],
            rooted: true,
            target: &[new],
            at_boundary: None,
        }];
        roundtrip(true, false, |opt| {
            RequalSession::with_nested_split_segments_options(
                fe.ast,
                fe.sm,
                pp,
                legacy,
                &[legacy],
                &segments,
                new,
                &[],
                opt,
            )
            .map_err(|e| e.reason)
        });
        roundtrip(true, true, |opt| {
            RequalSession::with_split_segments_options(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                &segments,
                new,
                &added,
                opt,
            )
            .map_err(|e| e.reason)
        });
        roundtrip(false, true, |opt| {
            RequalSession::with_retained_openings_options(
                fe.ast,
                fe.sm,
                pp,
                &[legacy],
                new,
                &added,
                opt,
            )
        });
    });
}

#[test]
fn wp5315_directive_pair_guard() {
    // The paste is after the added directive. Only the guard can contribute
    // its receipt, so forgetting to merge guard evidence would lose the name.
    let header = "namespace legacy { namespace cl { void keep(); } }\n";
    let body = "#include \"lookup.h\"\nnamespace legacy { struct Moved {}; }\n\
                using namespace legacy;\nusing namespace cl;\nint LOG(FATAL);\nvoid cl::keep() {}\n";
    sessions(header, body, |fe, source| {
        let pp = fe.pp.record().unwrap();
        let legacy = opening(fe, "main.cpp", "legacy");
        let sym = |name| fe.ast.symbols().intern(name);
        let new = sym("mason");
        let segments = [OpeningWrapSegment {
            opening: legacy,
            start: None,
            end: None,
            side: SplitSide::Moved,
        }];
        let token = at(fe, source, "cl;");
        let retained = fe
            .ast
            .written_refs
            .iter()
            .find(|(_, r)| r.role == RefRole::UsingDirective && r.range.lo == token)
            .unwrap()
            .1
            .enclosing
            .unwrap();
        let added = [AddedUsingDirective {
            at: at(fe, source, "using namespace cl;"),
            written: &[new],
            rooted: true,
            target: &[new],
            at_boundary: None,
        }];
        roundtrip(false, true, |opt| {
            RequalSession::with_split_directive_pair_options(
                fe.ast,
                fe.sm,
                pp,
                (&[legacy], &segments),
                new,
                &added,
                SplitDirectivePair {
                    retained_directive: retained,
                    retained: &[sym("legacy"), sym("cl")],
                    guard: Some(SplitGuardedImport {
                        at: at(fe, source, "void cl::keep()"),
                        target: &[new, sym("cl")],
                        id: 0x5315,
                    }),
                },
                opt,
            )
            .map_err(|e| e.reason)
        });
    });
}
