//! Namespace paste admissibility (spec/ast.md §4.3.1, WP-4046).
#![forbid(unsafe_code)]

mod scratch;

use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::{Placement, PlacementReason as R, placement_admissible};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions};
use kiln_pp::{MemoryResolver, PpOptions, PpRecord, PpRecordScope, Preprocessor};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{FileId, SourceManager};

struct Unit<'a> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    pp: &'a PpRecord,
    main: FileId,
}

impl Unit<'_> {
    fn check(&self, file: FileId, at: usize) -> Result<Placement, R> {
        placement_admissible(self.ast, self.sm, self.pp, file, u32::try_from(at).unwrap())
    }

    fn at(&self, at: usize) -> Result<Placement, R> {
        self.check(self.main, at)
    }

    fn file(&self, name: &str) -> FileId {
        self.sm.file_ids().find(|&id| self.sm.file_name(id) == name).expect(name)
    }

    fn name(&self, id: Option<DeclId>) -> Option<&str> {
        let symbol = self.ast.decls.get(id?).name().as_ident()?;
        Some(self.ast.symbols().as_str(symbol))
    }
}

fn with_unit(
    code: &str,
    headers: &[(&str, &str)],
    scope: PpRecordScope,
    inspect: impl FnOnce(Unit<'_>),
) {
    let sm = SourceManager::new();
    with_source_unit(&sm, code, headers, scope, inspect);
}

fn with_source_unit(
    sm: &SourceManager,
    code: &str,
    headers: &[(&str, &str)],
    scope: PpRecordScope,
    inspect: impl FnOnce(Unit<'_>),
) {
    let i = Arc::new(Interner::new());
    let main = sm.add_virtual("placements.cpp", code.to_owned()).unwrap();
    let sink = MemorySink::new();
    let engine = DiagEngine::new(sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { decl_extents: true, ..Default::default() };
    let mut po = PpOptions::new(Std::Cxx26);
    po.pp_record = true;
    po.pp_record_scope = scope;
    po.parser_pragmas = true;
    po.modules = Some(kiln_pp::ModuleOptions::default());
    let resolver =
        headers.iter().fold(MemoryResolver::new(), |r, (name, text)| r.with_header(name, text));
    let mut pp = Preprocessor::new(sm, &engine, &i, po);
    pp.set_include_resolver(Box::new(resolver));
    pp.enter_main_file(main);
    let (tu, pp) = kiln_parse::parse_preprocessed(
        pp,
        Arc::clone(&i),
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    );
    assert_eq!(engine.error_count(), 0, "{code}: {:?}", sink.take());
    inspect(Unit { ast: &tu.ast, sm, pp: pp.record().unwrap(), main });
}

fn with_structure(code: &str, headers: &[(&str, &str)], inspect: impl FnOnce(Unit<'_>)) {
    with_unit(code, headers, PpRecordScope::Structure, inspect);
}

fn before(src: &str, text: &str) -> usize {
    src.find(text).unwrap()
}

fn after(src: &str, text: &str) -> usize {
    before(src, text) + text.len()
}

#[test]
fn namespace_opening_and_members_are_lexical() {
    let src = "int first; namespace N { int a; inline namespace I {} int b; } int last;\n               namespace N { int reopened; }\nnamespace x::y::z {}\nnamespace empty {}";
    with_structure(src, &[], |u| {
        let ns = u.at(after(src, "N {")).unwrap();
        assert_eq!(u.name(Some(ns.opening)), Some("N"));
        assert_eq!(ns.prev, None);
        assert_eq!(u.name(ns.next), Some("a"));
        let p = u.at(before(src, "} int last;")).unwrap();
        assert_eq!(p.opening, ns.opening);
        assert_eq!(u.name(p.prev), Some("b"));
        assert_eq!(p.next, None);
        let p = u.at(after(src, "namespace N")).unwrap_err();
        assert_eq!(p, R::NotMemberBoundary);
        let p = u.at(after(src, "} int b; }")).unwrap();
        assert_eq!(p.opening, u.ast.tu);
        assert_eq!(p.prev, Some(ns.opening));
        assert_eq!(u.name(p.next), Some("last"));
        let p = u.at(after(src, "I {")).unwrap();
        assert_eq!(u.name(Some(p.opening)), Some("I"));
        assert_eq!((p.prev, p.next), (None, None));
        let reopened = u.at(before(src, "int reopened")).unwrap();
        assert_eq!(u.name(Some(reopened.opening)), Some("N"));
        assert_ne!(reopened.opening, ns.opening);
        assert_eq!(u.ast.first(reopened.opening), ns.opening);
        let p = u.at(after(src, "x::y::z {")).unwrap();
        assert_eq!(u.name(Some(p.opening)), Some("z"));
        let p = u.at(after(src, "empty {")).unwrap();
        assert_eq!(p.prev, None);
        assert_eq!(p.next, None);
    });
}

#[test]
fn members_and_linkage_blocks_close_their_interiors() {
    let src = "namespace N {\n               extern \"C\" { int c; }\n               extern \"C++\" { int cpp; }\n               struct R { int field; }; enum E { val };\n               int f() { return 0; } int init = f();\n               }";
    with_structure(src, &[], |u| {
        assert_eq!(u.at(before(src, "{ int c;")), Err(R::NotMemberBoundary));
        for token in ["int c;", "int cpp;"] {
            assert_eq!(u.at(before(src, token)), Err(R::InsideLinkageOrExport));
        }
        for token in ["field", "val", "return", " = f"] {
            assert_eq!(u.at(before(src, token)), Err(R::NotMemberBoundary));
        }
        for token in ["int c; }", "int cpp; }"] {
            let p = u.at(after(src, token)).unwrap();
            assert_eq!(u.name(Some(p.opening)), Some("N"));
            assert_eq!(u.ast.decls.get(p.prev.unwrap()).kind(), DeclKind::LinkageSpec);
        }
    });
    let src = "export module m; namespace N { export { int value; } }";
    with_structure(src, &[], |u| {
        assert_eq!(u.at(before(src, "int value;")), Err(R::InsideLinkageOrExport));
    });
    let src = "namespace N {} extern \"C++\" { namespace N { int value; } }";
    with_structure(src, &[], |u| {
        assert_eq!(u.at(before(src, "int value;")), Err(R::InsideLinkageOrExport));
    });
}

#[test]
fn every_namespace_opening_inside_a_wrapper_is_refused() {
    for src in [
        "extern \"C\" { namespace N { int first; } namespace N { int again; } }",
        "extern \"C++\" { namespace N { namespace Deep { int first; } } }",
        "export module m; export { namespace N { int first; } namespace N { int again; } }",
        r#"extern "C" namespace N { int first; }"#,
        "export module m; export namespace N { int first; }",
    ] {
        with_structure(src, &[], |u| {
            for (at, _) in src.match_indices("int ") {
                assert_eq!(u.at(at), Err(R::InsideLinkageOrExport), "{src}");
            }
        });
    }
}

#[test]
fn namespace_template_neighbours_are_the_template_declarations() {
    let src = "namespace N {
               int first;
               template<class T> void fun(T);
               template<class T> struct Class {};
               template<class T> int var;
               template<class T> using Alias = T;
               int last;
               }";
    with_structure(src, &[], |u| {
        let expected = [
            ("fun", DeclKind::FunctionTemplate),
            ("Class", DeclKind::ClassTemplate),
            ("var", DeclKind::VarTemplate),
            ("Alias", DeclKind::TypeAliasTemplate),
        ];
        let boundaries: Vec<_> = src
            .match_indices("template<")
            .map(|(at, _)| at)
            .chain([before(src, "int last")])
            .collect();
        for ((name, kind), offsets) in expected.into_iter().zip(boundaries.windows(2)) {
            let next = u.at(offsets[0]).unwrap().next.unwrap();
            let prev = u.at(offsets[1]).unwrap().prev.unwrap();
            assert_eq!(prev, next, "{name}");
            assert_eq!(u.name(Some(next)), Some(name));
            assert_eq!(u.ast.decls.get(next).kind(), kind, "{name}");
        }
    });
}

#[test]
fn comments_directives_and_skipped_groups() {
    let src = r#"namespace N { int before;
/* a block comment */
// a line comment

#include "empty.h"

#define F(x) \
  x

#pragma clang diagnostic push

#if 0
/* skipped */
#endif
#ifdef NDEBUG
/* debug disabled */
#endif
int after; }
"#;
    for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
        with_unit(src, &[("empty.h", "")], scope, |u| {
            for text in ["a block", "a line"] {
                assert_eq!(u.at(before(src, text)), Err(R::InsideComment));
            }
            assert_eq!(u.at(after(src, "// a line comment")), Err(R::InsideComment));
            assert!(u.at(after(src, "// a line comment\n")).is_ok());
            for line in ["#include", "#define", "#pragma"] {
                assert_eq!(u.at(before(src, line)), Err(R::InsideDirective));
                assert_eq!(u.at(before(src, line) + 3), Err(R::InsideDirective));
            }
            assert_eq!(u.at(after(src, "#define F(x) \\")), Err(R::InsideDirective));
            assert!(u.at(after(src, "#include \"empty.h\"\n") - 1).is_err());
            for text in ["/* skipped */", "/* debug disabled */"] {
                assert_eq!(u.at(before(src, text) + 2), Err(R::SkippedGroup));
            }
            let p = u.at(after(src, "#endif\nint after;")).unwrap();
            assert_eq!(u.name(p.prev), Some("after"));
            let p = u.at(after(src, "/* a block comment */\n")).unwrap();
            assert_eq!(u.name(p.prev), Some("before"));
            assert_eq!(u.name(p.next), Some("after"));
        });
    }
    let src = "namespace N { int v =\n#if 1\n0;\n#else\n1;\n#endif\n}";
    with_structure(src, &[], |u| {
        assert_eq!(u.at(before(src, "0;")), Err(R::NotMemberBoundary));
        assert_eq!(u.at(before(src, "1;")), Err(R::SkippedGroup));
    });
}

#[test]
fn macro_invocations_and_macro_made_openings() {
    let src = r"#define DECLARE(x) int x;
#define WRAP(x) x
#define EMPTY()
#define BEGIN namespace N {
#define END }
BEGIN
DECLARE(a)
WRAP(int b; int c;)
EMPTY()
END
";
    with_structure(src, &[], |u| {
        for t in ["(a)", "int c;", "EMPTY()\nEND"] {
            assert_eq!(u.at(before(src, t) + 1), Err(R::InsideMacroInvocation));
        }
        let p = u.at(after(src, "BEGIN\n")).unwrap();
        assert_eq!(u.name(Some(p.opening)), Some("N"));
        assert_eq!(p.prev, None);
        assert_eq!(u.name(p.next), Some("a"));
        let p = u.at(after(src, "DECLARE(a)")).unwrap();
        assert_eq!(u.name(p.prev), Some("a"));
        assert_eq!(u.name(p.next), Some("b"));
        let p = u.at(before(src, "END\n")).unwrap();
        assert_eq!(u.name(p.prev), Some("c"));
        assert_eq!(p.next, None);
        let p = u.at(after(src, "END\n")).unwrap();
        assert_eq!(p.opening, u.ast.tu);
    });
}

#[test]
fn macro_can_finish_one_member_and_begin_another() {
    let src = "#define TWO int a; int b =\nnamespace N {\nTWO 3;\nint c;\n}";
    with_structure(src, &[], |u| {
        let p = u.at(before(src, "TWO 3;")).unwrap();
        assert_eq!(p.prev, None);
        assert_eq!(u.name(p.next), Some("a"));
        assert!(u.at(before(src, "3;")).is_err());
        let p = u.at(after(src, "TWO 3;")).unwrap();
        assert_eq!(u.name(p.prev), Some("b"));
        assert_eq!(u.name(p.next), Some("c"));
    });
    let src = "#define TWO 3; int b;\nnamespace N {\nint a = TWO\nint c;\n}";
    with_structure(src, &[], |u| {
        let p = u.at(before(src, "int a =")).unwrap();
        assert_eq!(u.name(p.next), Some("a"));
        let p = u.at(after(src, "a = TWO")).unwrap();
        assert_eq!(u.name(p.prev), Some("b"));
        assert_eq!(u.name(p.next), Some("c"));
    });
}

#[test]
fn header_members_supply_neighbours_in_the_includer() {
    let src = r#"namespace N { int before;

#include "one.h"

#include "two.h"

int after; }"#;
    let headers = [
        ("one.h", "int first, second;\n#include \"inner.h\"\n"),
        ("two.h", "#include \"deep.h\"\nint last;\n"),
        ("inner.h", "int third;\n"),
        ("deep.h", "int fourth;\n"),
    ];
    with_structure(src, &headers, |u| {
        for (text, left, right) in [
            ("before;\n", "before", "first"),
            ("#include \"one.h\"\n", "third", "fourth"),
            ("#include \"two.h\"\n", "last", "after"),
        ] {
            let p = u.at(after(src, text)).unwrap();
            assert_eq!(u.name(Some(p.opening)), Some("N"));
            assert_eq!(u.name(p.prev), Some(left), "{text}");
            assert_eq!(u.name(p.next), Some(right), "{text}");
        }
        for (at, _) in src.match_indices("#include") {
            assert_eq!(u.at(at), Err(R::InsideDirective));
        }
    });
    let top = "#include \"top.h\"\nint main_member;";
    with_structure(top, &[("top.h", "int file_member;\n")], |u| {
        let p = u.at(before(top, "int main_member")).unwrap();
        assert_eq!(p.opening, u.ast.tu);
        assert_eq!(u.name(p.prev), Some("file_member"));
        assert_eq!(u.name(p.next), Some("main_member"));
    });
}

#[test]
fn header_members_can_share_an_include_with_a_split_declaration() {
    let src = "namespace N {\n\n#include \"start.h\"\n3;\n}";
    with_structure(src, &[("start.h", "int first;\nint split =\n")], |u| {
        let p = u.at(after(src, "N {\n")).unwrap();
        assert_eq!(u.name(p.next), Some("first"));
        assert_eq!(u.at(before(src, "#include")), Err(R::InsideDirective));
        assert_eq!(u.name(u.at(after(src, "3;")).unwrap().prev), Some("split"));
    });

    let src = "namespace N {\r\nint split =\r\n#include \"finish.h\"\r\nint after;\r\n}";
    with_structure(src, &[("finish.h", "3;\nint last;\n")], |u| {
        let p = u.at(before(src, "int after")).unwrap();
        assert_eq!(u.name(p.prev), Some("last"));
        assert_eq!(u.name(p.next), Some("after"));
        let newline = after(src, "finish.h\"\r");
        assert!(u.at(newline).is_err());
    });
}

#[test]
fn live_include_instances_and_guards() {
    let main = "#include \"h.h\"\n#include \"h.h\"\n";
    for header in [";\n", "#pragma once\n;\n", "\n#ifndef H\n#define H\nint x;\n#endif\n"] {
        with_structure(main, &[("h.h", header)], |u| {
            let file = u.file("h.h");
            if header == ";\n" {
                assert_eq!(u.check(file, 0), Err(R::MultipleInstances));
            } else if header.starts_with("#pragma") {
                assert_eq!(u.check(file, before(header, ";")).unwrap().opening, u.ast.tu);
            } else {
                assert_eq!(u.check(file, 0), Err(R::OutsideIncludeGuard));
                let p = u.check(file, after(header, "#define H\n")).unwrap();
                assert_eq!(p.opening, u.ast.tu);
                assert_eq!(u.name(p.next), Some("x"));
                assert_eq!(u.check(file, header.len()), Err(R::OutsideIncludeGuard));
            }
        });
    }
    let src = "#define FIRST\n#include \"h.h\"\n#undef FIRST\n#include \"h.h\"\n";
    let header = "#ifdef FIRST\n/* once here */\n#endif\n";
    with_structure(src, &[("h.h", header)], |u| {
        // A unique live source instance still has to satisfy the guard rule.
        assert_eq!(u.check(u.file("h.h"), before(header, "/* once")), Err(R::OutsideIncludeGuard));
    });
}

#[test]
fn includes_cannot_supply_part_of_an_opening() {
    let src = "namespace N {\n#include \"a.h\"\n}\n";
    let part = "#include \"b.h\"\nint a;\n";
    with_structure(src, &[("a.h", part), ("b.h", "int b;\n")], |u| {
        assert_eq!(u.check(u.file("a.h"), before(part, "int a")), Err(R::OpeningSpansFiles));
        assert_eq!(u.check(u.file("b.h"), 0), Err(R::OpeningSpansFiles));
    });
    let src = "namespace N {\n#include \"end.h\"\nint tail;\n";
    with_structure(src, &[("end.h", "}\n")], |u| {
        assert_eq!(u.at(after(src, "N {")), Err(R::OpeningSpansFiles));
        assert_eq!(u.at(before(src, "int tail")).unwrap().opening, u.ast.tu);
    });
    let src = "#include \"start.h\"\nint inside;\n}\nint tail;";
    with_structure(src, &[("start.h", "namespace N {\n")], |u| {
        assert_eq!(u.at(before(src, "int inside")), Err(R::OpeningSpansFiles));
        assert_eq!(u.at(before(src, "int tail")).unwrap().opening, u.ast.tu);
    });
    let src = "int f() {\n#include \"body.h\"\n}\n";
    with_structure(src, &[("body.h", "return 0;\n")], |u| {
        assert_eq!(u.check(u.file("body.h"), 0), Err(R::OpeningSpansFiles));
    });
}

const SKIPPED_PASTE: &str = "namespace S { void f(); }\nnamespace T {\n#if 0\n\n#endif\n }";

#[test]
fn skipped_paste_is_rejected_before_certification() {
    with_structure(SKIPPED_PASTE, &[], |u| {
        assert_eq!(u.at(after(SKIPPED_PASTE, "#if 0\n")), Err(R::SkippedGroup));
        let p = u.at(after(SKIPPED_PASTE, "#endif\n")).unwrap();
        assert_eq!(u.name(Some(p.opening)), Some("T"));
        assert_eq!((p.prev, p.next), (None, None));
    });
}

#[test]
#[ignore = "WP-3994 certify has no exact-path API yet"]
fn certify_pastes_into_skipped_and_live_groups() {
    // With a skipped paste, T::f has no certified counterpart.
    // With a live paste, T::f agrees with the namespace view.
    unreachable!("replace this with the exact-path certification assertions");
}

#[test]
fn every_accepted_offset_in_a_small_unit_can_receive_one_member() {
    let src = r"#define EMPTY
#define NESTED EMPTY
#define MEMBER int m;
namespace A {
MEMBER
NESTED
#if 0
int dead;
#endif
/* between */ int n;
// done
}
";
    with_structure(src, &[], |u| {
        assert!(u.at(before(src, "NESTED\n#if")).is_ok());
        assert!(u.at(after(src, "NESTED\n#if 0\nint dead;\n#endif\n")).is_ok());
        let mut accepted = 0;
        for at in 0..=src.len() {
            let Ok(position) = u.at(at) else { continue };
            accepted += 1;
            let mut edited = src.to_owned();
            edited.insert_str(at, "\nint paste_marker;\n");
            with_structure(&edited, &[], |p| {
                let found: Vec<_> = p
                    .ast
                    .decl_extents
                    .iter()
                    .map(|(d, _)| d)
                    .filter(|&d| p.name(Some(d)) == Some("paste_marker"))
                    .collect();
                assert_eq!(found.len(), 1, "offset {at} accepted: {position:?}");
                let parent = p.ast.decls.lexical_ctx(found[0]);
                assert_eq!(p.name(parent), u.name(Some(position.opening)), "offset {at}");
            });
        }
        assert!(accepted >= 8, "{accepted} admissible byte offsets");
    });
}

#[test]
fn missing_unit_text_and_records_fail_closed() {
    with_structure("int x;", &[], |u| {
        let outside = u.sm.add_virtual("not-entered.h", String::new()).unwrap();
        assert_eq!(u.check(outside, 0), Err(R::NotInUnit));
        assert_eq!(u.at(100), Err(R::UnknownText));
    });
    with_structure("export module m;\nint x;", &[], |u| {
        assert_eq!(u.at(0), Err(R::UnknownText));
    });
    with_structure("#include \"cached.h\"\n", &[("cached.h", "int x;\n")], |u| {
        let file = u.file("cached.h");
        let instance = u.pp.instances_of(file).next().unwrap();
        let kiln_pp::IncOutcome::Entered { base } = u.pp.inc(instance).outcome else {
            panic!("expected an entered instance");
        };
        // Image location materialization marks these locations partial.
        u.sm.mark_partial_entries(&[base]);
        assert_eq!(u.check(file, 0), Err(R::NotEditable));
    });
    let dir = scratch::scratch("placement-no-record");
    std::fs::write(dir.join("check.cpp"), "int x;").unwrap();
    let mut opts = kiln_driver::front_end::FrontEndOptions::default();
    opts.working_directory = Some(dir.to_path_buf());
    let argv = ["-std=c++20", "-fsyntax-only", "check.cpp"].map(str::to_owned);
    let result = kiln_driver::front_end::run_front_end("kiln++", &argv, opts, |fe| {
        fe.placement_admissible(fe.main_file.unwrap(), 0)
    })
    .unwrap();
    assert_eq!(result.value, Some(Err(R::NoRecord)));
}

#[test]
fn restored_snapshot_prefix_is_not_editable() {
    let prefix = SourceManager::new();
    let header = prefix.add_virtual("snapshot.h", "int in_prefix;".into()).unwrap();
    let mut writer = kiln_snap::Writer::new();
    writer.put(&prefix);
    let restored: SourceManager = kiln_snap::Reader::new(writer.as_bytes()).get().unwrap();
    assert!(restored.is_snapshot_prefix_loc(restored.loc(header, 0)));
    with_source_unit(&restored, "int live;", &[], PpRecordScope::Structure, |u| {
        assert_eq!(u.check(header, 0), Err(R::NotEditable));
        assert_eq!(u.name(u.at(0).unwrap().next), Some("live"));
    });
}

#[test]
fn carried_tags_are_not_separate_neighbours() {
    let src = "namespace N { void f(struct Plain*); int a, b; int after; }";
    with_structure(src, &[], |u| {
        let p = u.at(after(src, "N {")).unwrap();
        assert_eq!(u.name(p.next), Some("f"));
        let p = u.at(after(src, "Plain*);")).unwrap();
        assert_eq!(u.name(p.prev), Some("f"));
        assert_eq!(u.name(p.next), Some("a"));
        let p = u.at(after(src, "a, b;")).unwrap();
        assert_eq!(u.name(p.prev), Some("b"));
        assert_eq!(u.name(p.next), Some("after"));
    });
    let src = "#define MEMBER void f(struct MacroPlain*);\nnamespace N { MEMBER int after; }";
    with_structure(src, &[], |u| {
        let p = u.at(before(src, "MEMBER int after")).unwrap();
        assert_eq!(u.name(p.next), Some("f"));
        let p = u.at(before(src, "int after")).unwrap();
        assert_eq!(u.name(p.prev), Some("f"));
    });
}
