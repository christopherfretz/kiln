//! A namespace root supplied by a macro is edited at its one written site.

use kiln_driver::{
    LandingReason as L, OpeningWrapSegment, RenamedHeader, SplitSegmentRefusal, SplitSide,
    placement_certificate, respell_admissible,
};
use kiln_pp::IncOutcome;
use kiln_source::{FileId, Loc};

use super::member::clang;
use super::*;
use crate::macro_witness::expected;

use RequalReason as R;
use SplitSide::{Moved, Retained};

fn legacy_openings(fe: &FrontEnd<'_, '_>) -> Vec<DeclId> {
    let legacy = fe.interner.intern("legacy");
    fe.ast
        .namespace_defs()
        .filter(|d| {
            d.parent == fe.ast.tu && fe.ast.decls.get(d.decl).name().as_ident() == Some(legacy)
        })
        .map(|d| d.decl)
        .collect()
}

fn loc(fe: &FrontEnd<'_, '_>, source: &str, needle: &str) -> Loc {
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(source.rfind(needle).unwrap()).unwrap())
}

fn whole(opening: DeclId, side: SplitSide) -> OpeningWrapSegment {
    OpeningWrapSegment { opening, start: None, end: None, side }
}

fn split<'a>(
    fe: &'a FrontEnd<'_, '_>,
    openings: &[DeclId],
    segments: &[OpeningWrapSegment],
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        openings,
        segments,
        fe.interner.intern("acme"),
        &[],
    )
}

fn apply_main_renames(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    session: &RequalSession<'_, '_>,
) -> String {
    let mut offsets: Vec<_> = session
        .renamed_headers()
        .iter()
        .map(|header| {
            let (file, offset) = fe.sm.offset_of(header.site).expect("file rename site");
            assert_eq!(Some(file), fe.main_file);
            offset as usize
        })
        .collect();
    offsets.sort_unstable();
    offsets.dedup();
    let mut edited = source.to_owned();
    for at in offsets.into_iter().rev() {
        assert_eq!(&edited[at..at + "legacy".len()], "legacy");
        edited.replace_range(at..at + "legacy".len(), "acme");
    }
    edited
}

#[test]
fn closed_header_sites_apply_one_edit_per_spelling() {
    let certified = [
        ("#define OPEN namespace legacy {\n#define CLOSE }\nOPEN int a = 3; CLOSE\n", "acme::a"),
        (
            "#define OPEN namespace legacy {\n#define CLOSE }\nOPEN int a = 1; CLOSE\nOPEN int b = 2; CLOSE\n",
            "acme::a + acme::b",
        ),
        ("#define BEGIN(n) namespace n {\nBEGIN(legacy) int a = 3; }\n", "acme::a"),
        (
            "#define INNER(n) namespace n {\n#define OUTER(x) INNER(x)\nOUTER(legacy) int a = 3; }\n",
            "acme::a",
        ),
        ("#define OPEN namespace legacy::sub {\nOPEN int a = 3; }\n", "acme::sub::a"),
        ("#define NAME legacy\nnamespace NAME { int a = 3; }\n", "acme::a"),
        (
            "#define IN(...) namespace legacy { __VA_ARGS__ }\nIN(int a = 1; int b = 2;)\n",
            "acme::a + acme::b",
        ),
        ("namespace legacy { int a = 3; }\n", "acme::a"),
        (
            "#define acme junk\n#define NAME legacy\n#undef acme\nnamespace NAME { int a = 3; }\n",
            "acme::a",
        ),
    ];
    for compat in ["19", "22"] {
        for (source, value) in certified {
            let sources = Sources::new("", source);
            let mut edited = String::new();
            sources.check(compat, |fe| {
                let openings = legacy_openings(fe);
                let segments: Vec<_> = openings.iter().map(|&op| whole(op, Moved)).collect();
                let session =
                    split(fe, &openings, &segments).unwrap_or_else(|e| panic!("{e:?}\n{source}"));
                let at = loc(fe, source, "legacy");
                let definition =
                    expected(&sources.0.join("main.cpp"), source, source.rfind("legacy").unwrap());
                assert_eq!(
                    definition.is_some(),
                    !source.starts_with("namespace") && !source.contains("(legacy)")
                );
                let expected: Vec<_> = openings
                    .iter()
                    .map(|&opening| RenamedHeader {
                        opening,
                        site: at,
                        definition: definition.clone(),
                    })
                    .collect();
                assert!(!expected.is_empty());
                assert_eq!(session.renamed_headers(), expected, "{source}");
                let query = if source.starts_with("namespace") {
                    Err(R::UnsupportedForm)
                } else {
                    Ok(openings.len())
                };
                assert_eq!(session.header_site(at), query, "{source}");
                let whole = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &openings,
                    fe.interner.intern("acme"),
                    &[],
                )
                .unwrap();
                assert_eq!(whole.renamed_headers(), expected);
                assert_eq!(whole.header_site(at), query);
                edited = apply_main_renames(fe, source, &session);
            });
            clang(
                &sources,
                compat,
                &format!("{edited}int main() {{ return ({value}) - 3; }}\n"),
                None,
            );
        }
    }
}

#[test]
fn the_first_segment_controls_a_macro_header_rename() {
    let source =
        "#define OPEN namespace legacy {\n#define CLOSE }\nOPEN\nint a = 1;\nint b = 2;\nCLOSE\n";
    let shared = "#define OPEN namespace legacy {\nOPEN\nint a = 1;\n}\nOPEN\nint b = 2;\n}\n";
    for compat in ["19", "22"] {
        let sources = Sources::new("", source);
        let mut edited = String::new();
        sources.check(compat, |fe| {
            let opening = legacy_openings(fe)[0];
            let cut = loc(fe, source, "int b");
            let segments = [
                OpeningWrapSegment { end: Some(cut), ..whole(opening, Moved) },
                OpeningWrapSegment { start: Some(cut), ..whole(opening, Retained) },
            ];
            let session = split(fe, &[opening], &segments).unwrap();
            assert_eq!(
                session.renamed_headers(),
                &[RenamedHeader {
                    opening,
                    site: loc(fe, source, "legacy"),
                    definition: expected(
                        &sources.0.join("main.cpp"),
                        source,
                        source.rfind("legacy").unwrap()
                    ),
                }]
            );
            let chain = session.split_reopen_chain(cut).unwrap();
            assert!(chain.groups[0].opener_macro.is_none());
            let reopen = chain.render(fe.ast.symbols());
            edited = apply_main_renames(fe, source, &session)
                .replace("int b", &format!("{reopen}\nint b"));
        });
        clang(
            &sources,
            compat,
            &format!("{edited}int main() {{ return acme::a + legacy::b - 3; }}"),
            None,
        );
        let sources = Sources::new("", shared);
        sources.check(compat, |fe| {
            let openings = legacy_openings(fe);
            let opening = openings[0];
            let cut = Some(loc(fe, shared, "int a"));
            let segments = [
                OpeningWrapSegment { end: cut, ..whole(opening, Retained) },
                OpeningWrapSegment { start: cut, ..whole(opening, Moved) },
            ];
            let session = split(fe, &[opening], &segments).unwrap();
            assert!(session.renamed_headers().is_empty());
            assert_eq!(
                session.header_site(loc(fe, shared, "legacy")),
                Err(R::Landing(L::LandingDiffers))
            );
            assert_eq!(
                RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening],
                    fe.interner.intern("acme"),
                    &[],
                )
                .unwrap_err(),
                R::Landing(L::LandingDiffers)
            );
        });
        let edited = shared.replace("int a", "} namespace acme {\nint a");
        clang(
            &sources,
            compat,
            &format!("{edited}int main() {{ return acme::a + legacy::b - 3; }}"),
            None,
        );
    }
}

struct Refused<'a> {
    source: &'a str,
    at: &'a str,
    reason: L,
    retained_copy: bool,
}

#[test]
fn a_header_refusal_names_the_failing_fate() {
    let cases = [
        Refused {
            source: "#define OPEN namespace legacy {\nOPEN int a; }\nOPEN int b; }\n",
            at: "OPEN int b",
            reason: L::LandingDiffers,
            retained_copy: true,
        },
        Refused {
            source: "#define NAME legacy\nnamespace NAME { int a; }\nint f() { return NAME::a; }\n",
            at: "NAME::a",
            reason: L::LandingDiffers,
            retained_copy: false,
        },
        // A replacement-list copy or argument can be stringized ([cpp.stringize]).
        Refused {
            source: "#define NAME legacy\n#define S2(x) #x\n#define S(x) S2(x)\nnamespace NAME { int a; }\nconst char *s = S(NAME);\n",
            at: "S(NAME)",
            reason: L::Stringized,
            retained_copy: false,
        },
        Refused {
            source: "#define BOTH(n) namespace n { const char *s = #n; }\nBOTH(legacy)\n",
            at: "BOTH(legacy)",
            reason: L::Stringized,
            retained_copy: false,
        },
        // Pasting consumes the argument's token ([cpp.concat]).
        Refused {
            source: "#define BOTH(n) namespace n { int a; } int n##_x;\nBOTH(legacy)\n",
            at: "BOTH(legacy)",
            reason: L::Pasted,
            retained_copy: false,
        },
        Refused {
            source: "#define DROP(x)\n#define BOTH(n) namespace n { int a; } DROP(n)\nBOTH(legacy)\n",
            at: "BOTH(legacy)",
            reason: L::Dropped,
            retained_copy: false,
        },
        Refused {
            source: "#define legacy() 7\n#define BOTH(n) namespace n { int a; } int i = n();\nBOTH(legacy)\n",
            at: "BOTH(legacy)",
            reason: L::Invoked,
            retained_copy: false,
        },
        Refused {
            source: "#define NAME legacy\nnamespace NAME { int a; }\n#if NAME\n#endif\n",
            at: "NAME\n#endif",
            reason: L::Directive,
            retained_copy: false,
        },
        // Changing a body token to a parameter changes substitution ([cpp.subst]).
        Refused {
            source: "#define BEGIN(acme) namespace legacy { int acme; }\nBEGIN(x)\n",
            at: "BEGIN(x)",
            reason: L::QualifierIsParameter,
            retained_copy: false,
        },
        // Both definitions must still agree ([cpp.replace.general]/2).
        Refused {
            source: "#define OPEN namespace legacy {\n#define OPEN namespace legacy {\nOPEN int a; }\n",
            at: "OPEN int a",
            reason: L::MacroRedefined,
            retained_copy: false,
        },
    ];
    for compat in ["19", "22"] {
        for case in &cases {
            Sources::new("", case.source).check(compat, |fe| {
                let openings = legacy_openings(fe);
                let op = openings[0];
                let refusal = split(fe, &[op], &[whole(op, Moved)]).unwrap_err();
                assert_eq!(refusal.reason, R::Landing(case.reason), "{}", case.source);
                assert_eq!(refusal.segment, Some(0));
                assert_eq!(refusal.opening, Some(op));
                assert_eq!(
                    refusal.boundary,
                    Some(loc(fe, case.source, case.at)),
                    "{}",
                    case.source
                );
                assert_eq!(refusal.decl, if case.retained_copy { Some(openings[1]) } else { None });
            });
        }
    }
}

/// A destination identifier must survive rescanning at the invocation ([cpp.rescan]).
#[test]
fn written_bytes_and_rescan_at_the_invocation_are_checked() {
    for compat in ["19", "22"] {
        let src = "#define OPEN namespace legacy {\n#define acme 1\nOPEN int a; }\n";
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let op = legacy_openings(fe)[0];
            let refusal = split(fe, &[op], &[whole(op, Moved)]).unwrap_err();
            assert_eq!(refusal.reason, R::QualifierIsMacro(fe.interner.intern("acme")));
            assert_eq!(refusal.opening, Some(op));
            assert_eq!(refusal.boundary, Some(loc(fe, src, "OPEN int")));
        });
        clang(
            &sources,
            compat,
            &src.replace("namespace legacy", "namespace acme"),
            Some("expected identifier or '{'"),
        );
        let src = "#define OPEN namespace le\\\ngacy {\nOPEN int a; }\n";
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let op = legacy_openings(fe)[0];
            let refusal = split(fe, &[op], &[whole(op, Moved)]).unwrap_err();
            assert_eq!(refusal.reason, R::UnsupportedForm);
            assert_eq!(refusal.opening, Some(op));
            assert_eq!(refusal.boundary, Some(loc(fe, src, "OPEN int")));
        });
    }
}

fn header_file(fe: &FrontEnd<'_, '_>) -> FileId {
    fe.sm
        .file_ids()
        .find(|&file| {
            Path::new(fe.sm.file_name(file)).file_name().is_some_and(|name| name == "lookup.h")
        })
        .unwrap()
}

/// The same bytes are active in one of two entered inclusions ([cpp.cond]).
/// Text after `#endif` keeps the guarded case from skipping its second entry.
const ONE_LIVE_INCLUDE: [(usize, &str, &str); 2] = [
    (
        0,
        "#ifndef HEADER_ONCE\n#define HEADER_ONCE\n",
        "#include \"lookup.h\"\n#include \"lookup.h\"\n",
    ),
    (
        1,
        "#ifdef SECOND_READ\n",
        "#include \"lookup.h\"\n#define SECOND_READ\n#include \"lookup.h\"\n",
    ),
];

fn inclusion_sites(fe: &FrontEnd<'_, '_>, header: &str, name: &str) -> [Loc; 2] {
    let file = header_file(fe);
    let offset = u32::try_from(header.find(name).unwrap()).unwrap();
    let sites: Vec<_> = fe
        .pp
        .record()
        .unwrap()
        .incs()
        .iter()
        .filter(|inc| inc.file == Some(file))
        .filter_map(|inc| match inc.outcome {
            IncOutcome::Entered { base } => Some(base.with_offset(offset)),
            _ => None,
        })
        .collect();
    sites.try_into().expect("two entered inclusions of lookup.h")
}

#[test]
fn macro_root_rename_accepts_the_only_live_include() {
    for compat in ["19", "22"] {
        for (live, guard, includes) in ONE_LIVE_INCLUDE {
            let header = format!("{guard}#define NAME legacy\n#endif\nextern int padding;\n");
            let source = format!("{includes}namespace NAME {{ int a = 3; }}\n");
            let sources = Sources::new(&header, &source);
            let mut edited = header.clone();
            sources.check(compat, |fe| {
                let at = inclusion_sites(fe, &header, "legacy")[live];
                let [opening] = legacy_openings(fe).try_into().unwrap();
                let session = split(fe, &[opening], &[whole(opening, Moved)]).unwrap();
                let definition =
                    expected(&sources.0.join("lookup.h"), &header, header.find("legacy").unwrap());
                assert!(definition.is_some());
                assert_eq!(
                    session.renamed_headers(),
                    [RenamedHeader { opening, site: at, definition }]
                );
                assert_eq!(session.header_site(at), Ok(1));
                let (file, offset) = fe.sm.offset_of(at).unwrap();
                assert_eq!(session.header_site(fe.sm.loc(file, offset)), Ok(1));
                let offset = offset as usize;
                edited.replace_range(offset..offset + "legacy".len(), "acme");
            });
            std::fs::write(sources.0.join("lookup.h"), edited).unwrap();
            clang(&sources, compat, &format!("{source}int main() {{ return acme::a - 3; }}"), None);
        }
    }
}

#[test]
fn qualifier_edit_accepts_the_only_live_include() {
    for compat in ["19", "22"] {
        for (live, guard, includes) in ONE_LIVE_INCLUDE {
            let header = format!(
                "{guard}#define DEFINE int C::f() {{ return 9; }}\n#endif\nextern int padding;\n"
            );
            let source = format!(
                "namespace legacy {{ struct C {{ static int f(); }}; }}\n{includes}\n\
                 namespace legacy {{ DEFINE }}\nint main() {{ return legacy::C::f() - 9; }}\n"
            );
            let sources = Sources::new(&header, &source);
            let mut edited = header.clone();
            sources.check(compat, |fe| {
                let at = inclusion_sites(fe, &header, "C::f")[live];
                let id = fe
                    .ast
                    .written_refs
                    .iter()
                    .find_map(|(id, r)| {
                        (r.role == RefRole::Nns && fe.sm.spelling_loc(r.range.lo) == at)
                            .then_some(id)
                    })
                    .expect("macro qualifier from the live inclusion");
                let session = RequalSession::new(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let target = NsRef::Real(legacy_openings(fe)[0]);
                let cert = placement_certificate(&session, id, 0, target, false).unwrap();
                assert_eq!(cert.admissible(), Ok(()));
                assert_eq!(cert.landings.len(), 1);
                let (file, offset) = fe.sm.offset_of(at).unwrap();
                assert_eq!((cert.site.file, cert.site.lo), (file, offset));
                assert_eq!(
                    respell_admissible(&session, id, 0, target, false),
                    Ok(vec![fe.interner.intern("legacy")])
                );
                edited.insert_str(cert.site.lo as usize, "legacy::");
            });
            std::fs::write(sources.0.join("lookup.h"), edited).unwrap();
            clang(&sources, compat, &source, None);
        }
    }
}

#[test]
fn other_units_report_only_the_copies_they_read() {
    let header = "#define NAME legacy\n";
    let main = "#include \"lookup.h\"\nnamespace NAME { int a = 3; }\n";
    for compat in ["19", "22"] {
        let sources = Sources::new(header, main);
        let at = |fe: &FrontEnd<'_, '_>| {
            fe.sm.loc(header_file(fe), u32::try_from(header.find("legacy").unwrap()).unwrap())
        };
        sources.check(compat, |fe| {
            let op = legacy_openings(fe)[0];
            let session = split(fe, &[op], &[whole(op, Moved)]).unwrap();
            assert_eq!(fe.sm.offset_of(session.renamed_headers()[0].site), fe.sm.offset_of(at(fe)));
            assert_eq!(session.header_site(at(fe)), Ok(1));
        });
        std::fs::write(sources.0.join("lookup.h"), header.replace("legacy", "acme")).unwrap();
        clang(&sources, compat, &format!("{main}int main() {{ return acme::a - 3; }}"), None);
        std::fs::write(sources.0.join("lookup.h"), header).unwrap();

        for (source, expected) in [
            ("#include \"lookup.h\"\nnamespace legacy {}\n", Ok(0)),
            (main, Err(R::Landing(L::LandingDiffers))),
            (
                "#include \"lookup.h\"\n#define S2(x) #x\n#define S(x) S2(x)\nconst char *s = S(NAME);\nnamespace legacy {}\n",
                Err(R::Landing(L::Stringized)),
            ),
        ] {
            std::fs::write(sources.0.join("main.cpp"), source).unwrap();
            sources.check(compat, |fe| {
                let op = legacy_openings(fe)[0];
                let retained = split(fe, &[op], &[whole(op, Retained)]).unwrap();
                assert!(retained.renamed_headers().is_empty());
                assert_eq!(retained.header_site(at(fe)), expected);
            });
        }

        let header = "BEGIN(legacy)\n";
        let kept = "#include \"lookup.h\"\nnamespace legacy {}\n";
        let source = format!("#define BEGIN(n) constexpr auto s = #n;\n{kept}");
        let sources = Sources::new(header, &source);
        sources.check(compat, |fe| {
            let op = legacy_openings(fe)[0];
            let session = split(fe, &[op], &[whole(op, Retained)]).unwrap();
            let at =
                fe.sm.loc(header_file(fe), u32::try_from(header.find("legacy").unwrap()).unwrap());
            assert_eq!(session.header_site(at), Err(R::Landing(L::Stringized)));
        });
    }
}

#[test]
fn header_sites_require_a_full_record_and_one_live_file_instance() {
    let source = "#define OPEN namespace legacy {\nOPEN int a; }\n";
    let repeated = "#include \"lookup.h\"\n#include \"lookup.h\"\n";
    let header = "#define NAME legacy\nnamespace NAME {}\n";
    for compat in ["19", "22"] {
        let sources = Sources::new("", source);
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.decl_extents = true;
        opts.pp_record = true;
        opts.pp_record_scope = kiln_pp::PpRecordScope::Structure;
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            format!("-fclang-compat={compat}"),
            sources.0.join("main.cpp").to_string_lossy().into_owned(),
        ];
        let report = run_front_end("kiln++", &args, opts, |fe| {
            let op = legacy_openings(fe)[0];
            let failure = split(fe, &[op], &[whole(op, Moved)]).unwrap_err();
            assert_eq!(failure.reason, R::Landing(L::NoRecord));
            assert_eq!(failure.opening, Some(op));
            assert_eq!(failure.boundary, Some(loc(fe, source, "OPEN int")));
            let kept = split(fe, &[op], &[whole(op, Retained)]).unwrap();
            assert_eq!(kept.header_site(loc(fe, source, "legacy")), Err(R::Landing(L::NoRecord)));
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{compat}");
        assert!(report.value.is_some());

        Sources::new(header, repeated).check(compat, |fe| {
            let openings = legacy_openings(fe);
            let segments: Vec<_> = openings.iter().map(|&op| whole(op, Moved)).collect();
            let failure = split(fe, &openings, &segments).unwrap_err();
            let op = openings[0];
            assert_eq!(failure.reason, R::NoEvidence);
            assert_eq!(failure.opening, Some(op));
            assert_eq!(
                failure.boundary,
                Some(fe.sm.expansion_loc(fe.ast.namespace_def(op).unwrap().name.unwrap().lo)),
            );
            assert_eq!(fe.sm.offset_of(failure.boundary.unwrap()).unwrap().0, header_file(fe));
        });
    }
}

/// A pragma can alter the destination macro during rescanning ([cpp.rescan]).
#[test]
fn a_pragma_can_change_the_destination_during_rescan() {
    let src = r#"#pragma push_macro("acme")
#define acme 1
#pragma push_macro("acme")
#undef acme
#define OPEN _Pragma("pop_macro(\"acme\")") namespace legacy {} _Pragma("pop_macro(\"acme\")")
OPEN
"#;
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let op = legacy_openings(fe)[0];
            let refusal = split(fe, &[op], &[whole(op, Moved)]).unwrap_err();
            assert_eq!(refusal.reason, R::QualifierIsMacro(fe.interner.intern("acme")));
            assert_eq!(refusal.opening, Some(op));
            assert_eq!(refusal.boundary, Some(loc(fe, src, "OPEN\n")));
        });
        clang(
            &sources,
            compat,
            &src.replace("namespace legacy", "namespace acme"),
            Some("expected identifier or '{'"),
        );
    }
}

#[test]
fn a_retained_opening_from_an_included_file_is_identified() {
    let header = "namespace NAME { int b = 2; }\n";
    let src = "#define NAME legacy\nnamespace NAME { int a = 1; }\n#include \"lookup.h\"\n";
    for compat in ["19", "22"] {
        let sources = Sources::new(header, src);
        sources.check(compat, |fe| {
            let openings = legacy_openings(fe);
            let op = openings[0];
            let refusal = split(fe, &[op], &[whole(op, Moved)]).unwrap_err();
            assert_eq!(refusal.reason, R::Landing(L::LandingDiffers));
            assert_eq!(refusal.opening, Some(op));
            assert_eq!(refusal.decl, Some(openings[1]));
            let expected = (header_file(fe), u32::try_from("namespace ".len()).unwrap());
            assert_eq!(fe.sm.offset_of(refusal.boundary.unwrap()), Some(expected));
        });
        let main = "int main() { return legacy::b - 2; }";
        clang(&sources, compat, &format!("{src}{main}"), None);
        let edited = src.replace("#define NAME legacy", "#define NAME acme");
        clang(
            &sources,
            compat,
            &format!("{edited}{main}"),
            Some("use of undeclared identifier 'legacy'"),
        );
    }
}

#[test]
fn changing_a_non_header_copy_changes_the_program() {
    let src = "#define BEGIN(n) namespace n { } constexpr char text[] = #n;\nBEGIN(legacy)\n";
    let pasted = "#define BEGIN(n) namespace n { } constexpr int n##_x = 17;\nBEGIN(legacy)\n";
    let redefined =
        "#define OPEN namespace legacy {\n#define OPEN namespace legacy {\nOPEN int a; }\n";
    let param = "#define BEGIN(acme) namespace legacy { }\nBEGIN(1)\n";
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        clang(
            &sources,
            compat,
            &format!("{src}int main() {{ return text[0] == 'l' ? 0 : 1; }}"),
            None,
        );
        let edited = src.replace("BEGIN(legacy)", "BEGIN(acme)");
        clang(
            &sources,
            compat,
            &format!("{edited}int main() {{ return text[0] == 'a' ? 0 : 1; }}"),
            None,
        );

        let main = "int main() { return legacy_x - 17; }";
        clang(&sources, compat, &format!("{pasted}{main}"), None);
        let edited = pasted.replace("BEGIN(legacy)", "BEGIN(acme)");
        clang(
            &sources,
            compat,
            &format!("{edited}{main}"),
            Some("use of undeclared identifier 'legacy_x'"),
        );

        let edited = redefined.replacen("namespace legacy", "namespace acme", 1);
        clang(
            &sources,
            compat,
            &format!(
                "#pragma clang diagnostic error \"-Wmacro-redefined\"\n{edited}int main() {{}}"
            ),
            Some("'OPEN' macro redefined"),
        );
        let edited = param.replace("namespace legacy", "namespace acme");
        clang(
            &sources,
            compat,
            &format!("{edited}int main() {{}}"),
            Some("expected identifier or '{'"),
        );
    }
}
