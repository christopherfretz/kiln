//! Namespace paste admissibility (spec/ast.md §4.3.1, WP-4046).
#![forbid(unsafe_code)]

mod scratch;

use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::{Placement, PlacementReason as R, placement_admissible, placement_admissible_in};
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

    fn check_in(&self, file: FileId, at: usize, outer: DeclId) -> Result<Placement, R> {
        placement_admissible_in(self.ast, self.sm, self.pp, file, u32::try_from(at).unwrap(), outer)
    }

    fn at(&self, at: usize) -> Result<Placement, R> {
        self.check(self.main, at)
    }

    fn at_in(&self, at: usize, outer: DeclId) -> Result<Placement, R> {
        self.check_in(self.main, at, outer)
    }

    fn ns(&self, name: &str) -> DeclId {
        self.all_ns(name).into_iter().next().unwrap_or_else(|| panic!("namespace `{name}`"))
    }

    fn all_ns(&self, name: &str) -> Vec<DeclId> {
        self.ast
            .namespace_defs()
            .filter(|def| self.name(Some(def.decl)) == Some(name))
            .map(|def| def.decl)
            .collect()
    }

    fn decl(&self, name: &str) -> DeclId {
        self.ast
            .decl_extents
            .iter()
            .map(|(d, _)| d)
            .find(|&d| self.name(Some(d)) == Some(name))
            .unwrap_or_else(|| panic!("decl `{name}`"))
    }

    fn file(&self, name: &str) -> FileId {
        self.sm
            .file_ids()
            .find(|&id| {
                let n = self.sm.file_name(id);
                n == name || n.ends_with(&format!("/{name}"))
            })
            .expect(name)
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

fn with_source_unit_opts(
    sm: &SourceManager,
    code: &str,
    headers: &[(&str, &str)],
    scope: PpRecordScope,
    std_ver: Std,
    trigraphs: bool,
    inspect: impl FnOnce(Unit<'_>),
) {
    let i = Arc::new(Interner::new());
    let main = sm.add_virtual("placements.cpp", code.to_owned()).unwrap();
    let sink = MemorySink::new();
    let engine = DiagEngine::new(sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { std: std_ver, decl_extents: true, ..Default::default() };
    let mut po = PpOptions::new(std_ver);
    po.trigraphs = trigraphs;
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

fn with_source_unit(
    sm: &SourceManager,
    code: &str,
    headers: &[(&str, &str)],
    scope: PpRecordScope,
    inspect: impl FnOnce(Unit<'_>),
) {
    with_source_unit_opts(sm, code, headers, scope, Std::Cxx26, false, inspect);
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
                assert!(u.at(before(src, line)).is_ok(), "{line} start");
                assert_eq!(u.at(before(src, line) + 3), Err(R::InsideDirective));
            }
            assert_eq!(u.at(after(src, "#define F(x) \\")), Err(R::InsideDirective));
            assert!(u.at(after(src, "#include \"empty.h\"")).is_ok());
            assert_eq!(u.at(after(src, "#include \"empty.h\"") - 1), Err(R::InsideDirective));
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
        let p = u.at(before(src, "#include \"one.h\"")).unwrap();
        assert_eq!(u.name(p.prev), Some("before"));
        assert_eq!(u.name(p.next), Some("first"));
        let p = u.at(before(src, "#include \"two.h\"")).unwrap();
        assert_eq!(u.name(p.prev), Some("third"));
        assert_eq!(u.name(p.next), Some("fourth"));
        for (at, _) in src.match_indices("#include") {
            assert_eq!(u.at(at + 1), Err(R::InsideDirective));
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
        let p = u.at(before(src, "#include")).unwrap();
        assert_eq!(p.prev, None);
        assert_eq!(u.name(p.next), Some("first"));
        assert_eq!(u.at(before(src, "#include") + 1), Err(R::NotMemberBoundary));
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

fn preprocess_with_clang(clang: &str, dir: &std::path::Path, src: &str) -> Option<Vec<String>> {
    let cpp = dir.join("probe.cpp");
    std::fs::write(&cpp, src).unwrap();
    let out = std::process::Command::new(clang)
        .args(["-E", "-P", "-std=c++20", "-I"])
        .arg(dir)
        .arg(&cpp)
        .output()
        .ok()?;
    assert!(
        out.status.success(),
        "{clang} -E failed:\n{}\nsource:\n{src}",
        String::from_utf8_lossy(&out.stderr),
    );
    let text = String::from_utf8(out.stdout).unwrap();
    Some(text.split_whitespace().map(str::to_owned).collect())
}

fn preprocess_with_kiln(src: &str, headers: &[(&str, &str)]) -> Vec<String> {
    let sm = SourceManager::new();
    let i = Arc::new(Interner::new());
    let main = sm.add_virtual("probe.cpp", src.to_owned()).unwrap();
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let mut po = PpOptions::new(Std::Cxx20);
    po.parser_pragmas = true;
    let resolver =
        headers.iter().fold(MemoryResolver::new(), |r, (name, text)| r.with_header(name, text));
    let mut pp = Preprocessor::new(&sm, &engine, &i, po);
    pp.set_include_resolver(Box::new(resolver));
    pp.enter_main_file(main);
    let mut out = String::new();
    kiln_pp::print::print_preprocessed(&mut pp, kiln_pp::print::PrintOptions::default(), &mut out);
    assert_eq!(engine.error_count(), 0, "{src}: {:?}", sink.take());
    out.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .flat_map(str::split_whitespace)
        .map(str::to_owned)
        .collect()
}

#[test]
fn wp4223_adjacent_directives_and_conditionals() {
    // 1. Exact repro: adjacent #includes inside a namespace and #include after a declaration.
    let src = "namespace legacy {\n#include \"a.h\"\n#include \"b.h\"\n}\n";
    let headers = [("a.h", "int a1;\nint a2;\n"), ("b.h", "int b1;\nint b2;\n")];
    with_structure(src, &headers, |u| {
        let a_start = before(src, "#include \"a.h\"");
        let a_eod = after(src, "#include \"a.h\"");
        let b_start = before(src, "#include \"b.h\"");
        let b_eod = after(src, "#include \"b.h\"");

        let p = u.at(a_start).unwrap();
        assert_eq!(u.name(Some(p.opening)), Some("legacy"));
        assert_eq!(p.prev, None);
        assert_eq!(u.name(p.next), Some("a1"));
        for at in (a_start + 1)..a_eod {
            assert_eq!(u.at(at), Err(R::InsideDirective), "a.h interior {at}");
        }
        for at in [a_eod, b_start] {
            let p = u.at(at).unwrap();
            assert_eq!(u.name(Some(p.opening)), Some("legacy"));
            assert_eq!(u.name(p.prev), Some("a2"), "between a/b at {at}");
            assert_eq!(u.name(p.next), Some("b1"), "between a/b at {at}");
        }
        for at in (b_start + 1)..b_eod {
            assert_eq!(u.at(at), Err(R::InsideDirective), "b.h interior {at}");
        }
        let p = u.at(b_eod).unwrap();
        assert_eq!(u.name(p.prev), Some("b2"));
        assert_eq!(p.next, None);
    });

    let after_decl = "namespace legacy {\nint head;\n#include \"a.h\"\n}\n";
    with_structure(after_decl, &headers, |u| {
        let p = u.at(before(after_decl, "#include \"a.h\"")).unwrap();
        assert_eq!(u.name(p.prev), Some("head"));
        assert_eq!(u.name(p.next), Some("a1"));
    });

    // 2. Adjacent #define and #if/#else/#endif pairs, including skipped-branch guards.
    let cond_src = "\
namespace N {
#define A 1
#define B 2
#if 1
int live1;
#else
int dead1;
#endif
#if 0
int dead2;
#endif
#if 1
#if 0
int dead3;
#endif
int live2;
#endif
}
";
    with_structure(cond_src, &[], |u| {
        assert!(u.at(before(cond_src, "#define A")).is_ok());
        assert!(u.at(after(cond_src, "#define A 1")).is_ok());
        assert!(u.at(before(cond_src, "#define B")).is_ok());
        assert!(u.at(after(cond_src, "#define B 2")).is_ok());
        assert_eq!(u.at(before(cond_src, "define B")), Err(R::InsideDirective));

        assert!(u.at(before(cond_src, "#if 1\nint live1")).is_ok());
        assert!(u.at(after(cond_src, "#if 1")).is_ok());
        // At #else's `#`: paste lands at the end of `#if 1` (live).
        let p = u.at(before(cond_src, "#else")).unwrap();
        assert_eq!(u.name(p.prev), Some("live1"));
        // At #else's EOD and #endif's `#`: paste lands in skipped `#else`.
        assert_eq!(u.at(after(cond_src, "#else")), Err(R::SkippedGroup));
        let endif1 = before(cond_src, "#endif\n#if 0");
        assert_eq!(u.at(endif1), Err(R::SkippedGroup));
        assert!(u.at(endif1 + "#endif".len()).is_ok());

        // #if 0 ... #endif:
        assert!(u.at(before(cond_src, "#if 0\nint dead2")).is_ok());
        assert_eq!(u.at(after(cond_src, "#if 0")), Err(R::SkippedGroup));
        let endif2 = before(cond_src, "#endif\n#if 1\n#if 0");
        assert_eq!(u.at(endif2), Err(R::SkippedGroup));
        assert!(u.at(endif2 + "#endif".len()).is_ok());

        // Nested #if 1 / #if 0 / #endif / int live2; / #endif:
        let inner_endif = before(cond_src, "#endif\nint live2");
        assert_eq!(u.at(inner_endif), Err(R::SkippedGroup));
        assert!(u.at(inner_endif + "#endif".len()).is_ok());
        let outer_endif = before(cond_src, "#endif\n}");
        let p = u.at(outer_endif).unwrap();
        assert_eq!(u.name(p.prev), Some("live2"));
        assert_eq!(p.next, None);
    });
}

#[test]
fn wp4223_indented_continuations_comments_sof_eof_and_crlf() {
    let headers = [("a.h", "int a1;\nint a2;\n"), ("b.h", "int b1;\nint b2;\n")];

    // 1. Indented `#` directives.
    let indented = "namespace N {\n  #include \"a.h\"\n\t#define K 1\n}\n";
    with_structure(indented, &headers, |u| {
        let line_start = before(indented, "  #include");
        let hash = before(indented, "#include");
        assert!(u.at(line_start).is_ok());
        assert!(u.at(line_start + 1).is_ok());
        let p = u.at(hash).unwrap();
        assert_eq!(u.name(p.next), Some("a1"));
        assert_eq!(u.at(hash + 1), Err(R::InsideDirective));
        assert!(u.at(before(indented, "\t#define")).is_ok());
        assert!(u.at(before(indented, "#define")).is_ok());
        assert_eq!(u.at(before(indented, "#define") + 1), Err(R::InsideDirective));
    });

    // 2. `\`-continued directives and trailing comments (`//` vs `/* */`).
    let cont = "\
namespace N {
#define F(x) \\
  ((x) + 1)
#define G 1 /* block */
#define H 1 /* multi
line */
#define L 1 // line
}
";
    with_structure(cont, &[], |u| {
        let f_start = before(cont, "#define F");
        let f_eod = after(cont, "((x) + 1)");
        assert!(u.at(f_start).is_ok());
        assert!(u.at(f_eod).is_ok());
        for at in (f_start + 1)..f_eod {
            assert_eq!(u.at(at), Err(R::InsideDirective), "continuation interior {at}");
        }
        assert!(u.at(before(cont, "#define G")).is_ok());
        assert_eq!(u.at(before(cont, "/* block")), Err(R::InsideDirective));
        assert_eq!(u.at(before(cont, "block")), Err(R::InsideComment));
        assert!(u.at(after(cont, "/* block */")).is_ok());

        assert_eq!(u.at(before(cont, "line */")), Err(R::InsideComment));
        assert!(u.at(after(cont, "line */")).is_ok());

        assert_eq!(u.at(after(cont, "// line")), Err(R::InsideComment));
        assert!(u.at(after(cont, "// line\n")).is_ok());
    });

    // 3. Directive at start of file and directive at EOF with no trailing newline.
    let sof_eof = "#include \"a.h\"\n#define TAIL 1";
    with_structure(sof_eof, &headers, |u| {
        let p = u.at(0).unwrap();
        assert_eq!(p.opening, u.ast.tu);
        assert_eq!(p.prev, None);
        assert_eq!(u.name(p.next), Some("a1"));
        assert_eq!(u.at(1), Err(R::InsideDirective));
        assert!(u.at(after(sof_eof, "#include \"a.h\"")).is_ok());
        assert!(u.at(before(sof_eof, "#define TAIL")).is_ok());
        let p = u.at(sof_eof.len()).unwrap();
        assert_eq!(u.name(p.prev), Some("a2"));
        assert_eq!(p.next, None);
    });

    let inc_eof = "#include \"a.h\"";
    with_structure(inc_eof, &headers, |u| {
        assert_eq!(u.name(u.at(0).unwrap().next), Some("a1"));
        assert_eq!(u.name(u.at(inc_eof.len()).unwrap().prev), Some("a2"));
        for at in 1..inc_eof.len() {
            assert_eq!(u.at(at), Err(R::InsideDirective));
        }
    });

    // Directive at EOF ending with `\` would splice the paste's leading `\n`.
    let splice_eof = "#define S 1 \\";
    with_structure(splice_eof, &[], |u| {
        assert!(u.at(0).is_ok());
        assert_eq!(u.at(splice_eof.len()), Err(R::InsideDirective));
    });

    // CRLF directive: `start` and `eod` (before `\r\n`) are Ok; between `\r` and `\n` is refused.
    let crlf = "namespace N {\r\n#include \"a.h\"\r\n#include \"b.h\"\r\n}\r\n";
    with_structure(crlf, &headers, |u| {
        assert!(u.at(before(crlf, "#include \"a.h\"")).is_ok());
        let a_eod = after(crlf, "#include \"a.h\"");
        assert!(u.at(a_eod).is_ok());
        assert_eq!(u.at(a_eod + 1), Err(R::InsideDirective));
        assert!(u.at(before(crlf, "#include \"b.h\"")).is_ok());
    });
}

#[test]
fn wp4223_eof_line_splice_spellings_refused() {
    let spellings: &[(&str, &str)] = &[
        ("bare_backslash", "\\"),
        ("backslash_space", "\\ "),
        ("backslash_tab", "\\\t"),
        ("backslash_vtab", "\\\x0B"),
        ("backslash_ff", "\\\x0C"),
        ("backslash_cr", "\\\r"),
        ("backslash_space_cr", "\\ \r"),
    ];
    for &(label, suffix) in spellings {
        let dir_src = format!("#define D 1 {suffix}");
        with_structure(&dir_src, &[], |u| {
            assert!(u.at(0).is_ok(), "{label}: directive start");
            assert_eq!(u.at(dir_src.len()), Err(R::InsideDirective), "{label}: directive EOF");
        });
        let dir_comment_src = format!("#define D 1 // c {suffix}");
        with_structure(&dir_comment_src, &[], |u| {
            assert!(u.at(0).is_ok(), "{label}: dir+comment start");
            assert_eq!(
                u.at(dir_comment_src.len()),
                Err(R::InsideComment),
                "{label}: dir+comment EOF",
            );
        });
        let comment_src = format!("int x;\n// c {suffix}");
        with_structure(&comment_src, &[], |u| {
            assert_eq!(u.at(comment_src.len()), Err(R::InsideComment), "{label}: comment EOF");
        });
    }

    // Trigraph `??/ ` splices when trigraphs are enabled (`-trigraphs`) and does not when off.
    let dir_tri = "#define D 1 ??/ ";
    let comment_tri = "int x;\n// c ??/ ";
    let sm14 = SourceManager::new();
    with_source_unit_opts(&sm14, dir_tri, &[], PpRecordScope::Structure, Std::Cxx14, true, |u| {
        assert!(u.at(0).is_ok());
        assert_eq!(u.at(dir_tri.len()), Err(R::InsideDirective));
    });
    let sm14c = SourceManager::new();
    with_source_unit_opts(
        &sm14c,
        comment_tri,
        &[],
        PpRecordScope::Structure,
        Std::Cxx14,
        true,
        |u| {
            assert_eq!(u.at(comment_tri.len()), Err(R::InsideComment));
        },
    );
    let sm20 = SourceManager::new();
    with_source_unit_opts(&sm20, dir_tri, &[], PpRecordScope::Structure, Std::Cxx20, false, |u| {
        assert!(u.at(0).is_ok());
        assert!(u.at(dir_tri.len()).is_ok());
    });
    let sm20c = SourceManager::new();
    with_source_unit_opts(
        &sm20c,
        comment_tri,
        &[],
        PpRecordScope::Structure,
        Std::Cxx20,
        false,
        |u| {
            assert!(u.at(comment_tri.len()).is_ok());
        },
    );
}

fn strip_paste_marker(tokens: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    let mut removed = 0usize;
    while i < tokens.len() {
        if i + 1 < tokens.len() && tokens[i] == "int" && tokens[i + 1] == "paste_marker;" {
            removed += 1;
            i += 2;
        } else {
            out.push(tokens[i].clone());
            i += 1;
        }
    }
    assert_eq!(removed, 1, "expected exactly one paste_marker in {tokens:?}");
    out
}

#[test]
fn wp4223_admitted_directive_pastes_match_clang_preprocess() {
    let dir = scratch::scratch("placement-wp4223-clang-pp");
    let headers = [
        ("a.h", "int a1;\n"),
        ("b.h", "int b1;\n"),
        ("g.h", "#ifndef G_H\n#define G_H\nint g1;\n#endif\n"),
    ];
    for (name, text) in headers {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let cases: &[(&str, &str)] = &[
        ("adjacent_includes", "namespace legacy {\n#include \"a.h\"\n#include \"b.h\"\n}\n"),
        ("adjacent_defines", "namespace N {\n#define A 1\n#define B 2\nint s = A + B;\n}\n"),
        ("if_else_endif", "namespace N {\n#if 1\nint x;\n#else\nint y;\n#endif\n}\n"),
        ("dead_group", "namespace N {\n#if 0\nint dead;\n#endif\nint live;\n}\n"),
        ("include_guard", "#ifndef GUARD\n#define GUARD\nint guarded;\n#endif\n"),
        ("indented_hash", "namespace N {\n  #include \"a.h\"\n\t#define K 1\nint k = K;\n}\n"),
        ("continuation", "namespace N {\n#define F(x) \\\n  x\nint z = F(1);\n}\n"),
        ("trailing_block_comment", "namespace N {\n#define C 1 /* ok */\nint v = C;\n}\n"),
        ("start_and_eof_no_nl", "#include \"a.h\"\n#define TAIL 1"),
        ("include_at_eof_no_nl", "#include \"a.h\""),
        ("eof_splice_dir_space", "int x;\n#define S 1 \\ "),
        ("eof_splice_comment_space", "int x;\n// comment \\ "),
    ];

    for &(label, src) in cases {
        let orig_kiln = preprocess_with_kiln(src, &headers);
        let orig_clangs: Vec<(&str, Vec<String>)> = clangs
            .iter()
            .map(|&cc| (cc, preprocess_with_clang(cc, dir.as_ref(), src).unwrap()))
            .collect();
        for (cc, orig_clang) in &orig_clangs {
            assert_eq!(orig_kiln, *orig_clang, "{label}: original kiln -E != {cc} -E");
        }

        with_structure(src, &headers, |u| {
            let mut checked = 0usize;
            for at in 0..=src.len() {
                let Ok(pos) = u.at(at) else { continue };
                checked += 1;
                let mut edited = src.to_owned();
                edited.insert_str(at, "\nint paste_marker;\n");

                with_structure(&edited, &headers, |p| {
                    let found: Vec<_> = p
                        .ast
                        .decl_extents
                        .iter()
                        .map(|(d, _)| d)
                        .filter(|&d| p.name(Some(d)) == Some("paste_marker"))
                        .collect();
                    assert_eq!(found.len(), 1, "{label} offset {at}: {pos:?}\n{edited}");
                    let parent = p.ast.decls.lexical_ctx(found[0]);
                    assert_eq!(
                        p.name(parent),
                        u.name(Some(pos.opening)),
                        "{label} offset {at}: wrong opening\n{edited}",
                    );
                });

                let kiln_toks = preprocess_with_kiln(&edited, &headers);
                assert_eq!(
                    strip_paste_marker(&kiln_toks),
                    orig_kiln,
                    "{label} offset {at}: paste altered surrounding kiln -E tokens\n{edited}",
                );
                for (cc, orig_clang) in &orig_clangs {
                    let clang_toks = preprocess_with_clang(cc, dir.as_ref(), &edited).unwrap();
                    assert_eq!(
                        kiln_toks, clang_toks,
                        "{label} offset {at}: kiln -E != {cc} -E\n{edited}",
                    );
                    assert_eq!(
                        strip_paste_marker(&clang_toks),
                        *orig_clang,
                        "{label} offset {at}: paste altered surrounding {cc} -E tokens\n{edited}",
                    );
                }
            }
            assert!(checked >= 2, "{label}: expected admitted boundary offsets");
        });
    }
}

fn compile_with_clang(clang: &str, dir: &std::path::Path, src: &str, extra_args: &[&str]) {
    let cpp = dir.join("check.cpp");
    std::fs::write(&cpp, src).unwrap();
    let out = std::process::Command::new(clang)
        .args(["-fsyntax-only", "-std=c++20", "-I"])
        .arg(dir)
        .args(extra_args)
        .arg(&cpp)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{clang} {extra_args:?} failed:\n{}\nsource:\n{src}",
        String::from_utf8_lossy(&out.stderr),
    );
}

fn with_front_end(
    dir: &std::path::Path,
    compat: &str,
    extra_args: &[&str],
    src: &str,
    scope: PpRecordScope,
    inspect: impl FnOnce(Unit<'_>) + Send,
) {
    let cpp = dir.join("unit.cpp");
    std::fs::write(&cpp, src).unwrap();
    let mut opts = kiln_driver::front_end::FrontEndOptions::default();
    opts.working_directory = Some(dir.to_path_buf());
    opts.pp_record = true;
    opts.pp_record_scope = scope;
    opts.decl_extents = true;
    let mut argv: Vec<String> = vec![
        "-std=c++20".into(),
        compat.into(),
        "-I".into(),
        dir.to_string_lossy().into_owned(),
        "-fsyntax-only".into(),
    ];
    argv.extend(extra_args.iter().map(|s| (*s).to_owned()));
    argv.push("unit.cpp".into());
    let res = kiln_driver::front_end::run_front_end("kiln++", &argv, opts, |fe| {
        let main = fe.main_file.unwrap();
        let pp = fe.pp.record().unwrap();
        inspect(Unit { ast: fe.ast, sm: fe.sm, pp, main });
    })
    .unwrap();
    assert_eq!(res.errors, 0, "{compat} {extra_args:?} failed on:\n{src}");
    assert_eq!(res.driver_errors, 0, "{compat} {extra_args:?} driver errors on:\n{src}");
    assert!(res.value.is_some(), "{compat} {extra_args:?} did not run callback on:\n{src}");
}

/// WP-5217: `placement_admissible` refuses with `ConditionalArmChangesScope`
/// when an enclosing or preceding conditional chain has an arm that opens,
/// closes, or cannot be proved to preserve the enclosing namespace / linkage
/// scope, while certifying positions before the chain and after neutral chains.
/// Verified at `-fclang-compat=19` and `-fclang-compat=22` and cross-checked
/// with `clang++-19` and `clang++-22` in both macro configurations.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5217_conditional_arm_scope_neutrality_placement() {
    let dir = scratch::scratch("wp5217-placement");
    std::fs::write(dir.join("exists.h"), "void from_exists();\n").unwrap();

    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    // 1. Exact repro: compiles cleanly under both -UALT and -DALT.
    let repro = "\
namespace legacy {
  void keep1();
#ifndef ALT
  void keep2();
#else
  void keep2_alt();
  namespace shifted {
#endif
  void other();
#ifdef ALT
  } // closes shifted
#endif
}
";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), repro, &["-UALT"]);
        compile_with_clang(cc, dir.as_ref(), repro, &["-DALT"]);
    }

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            // Without -DALT: before chain certifies `legacy`; inside `#ifndef ALT`
            // and after first `#endif` refuse with `ConditionalArmChangesScope`.
            with_front_end(dir.as_ref(), compat, &["-UALT"], repro, scope, |u| {
                let base = u.sm.loc(u.main, 0);
                let openers = u.pp.cond_openers_in(kiln_source::Span::new(
                    base,
                    base.with_offset(repro.len() as u32),
                ));
                let chain1 = openers[0];
                let else1 = u.pp.cond(chain1).next().unwrap();

                let p_before = u.at(after(repro, "void keep1();")).unwrap();
                assert_eq!(u.name(Some(p_before.opening)), Some("legacy"));
                let p_at_hash = u.at(before(repro, "#ifndef ALT")).unwrap();
                assert_eq!(u.name(Some(p_at_hash.opening)), Some("legacy"));

                assert_eq!(
                    u.at(after(repro, "void keep2();")),
                    Err(R::ConditionalArmChangesScope { chain: chain1, arm: else1 }),
                    "{compat} {scope:?} inside live arm"
                );
                assert_eq!(
                    u.at(after(repro, "#endif\n")),
                    Err(R::ConditionalArmChangesScope { chain: chain1, arm: else1 }),
                    "{compat} {scope:?} right after first #endif"
                );
                assert_eq!(
                    u.at(before(repro, "void other();")),
                    Err(R::ConditionalArmChangesScope { chain: chain1, arm: else1 }),
                    "{compat} {scope:?} before other()"
                );
            });

            // With -DALT: before chain certifies `legacy`; inside `#else` before/after
            // `namespace shifted {` certifies the unambiguous live scope; after first
            // `#endif` (before `other()`) refuses because `#else` changed scope across `#endif`.
            with_front_end(dir.as_ref(), compat, &["-DALT"], repro, scope, |u| {
                let base = u.sm.loc(u.main, 0);
                let openers = u.pp.cond_openers_in(kiln_source::Span::new(
                    base,
                    base.with_offset(repro.len() as u32),
                ));
                let chain1 = openers[0];
                let else1 = u.pp.cond(chain1).next().unwrap();

                assert_eq!(
                    u.name(Some(u.at(after(repro, "void keep1();")).unwrap().opening)),
                    Some("legacy")
                );
                assert_eq!(
                    u.name(Some(u.at(after(repro, "void keep2_alt();")).unwrap().opening)),
                    Some("legacy")
                );
                assert_eq!(
                    u.name(Some(u.at(after(repro, "namespace shifted {")).unwrap().opening)),
                    Some("shifted")
                );
                assert_eq!(
                    u.at(before(repro, "void other();")),
                    Err(R::ConditionalArmChangesScope { chain: chain1, arm: else1 }),
                    "{compat} {scope:?} -DALT after first #endif"
                );
            });
        }
    }

    // 2. Neutral cases that MUST still certify at compat 19 and 22:
    //    - skipped arm with declarations only
    //    - skipped arm opening and closing its own namespace & extern "C"
    //    - braces inside skipped string, char, raw string, and comments
    //    - neutral #elif ladder
    //    - nested neutral #if
    //    - live-arm macro expanding to `namespace x { ... }`
    //    - __has_include with live #include and neutral #else
    let neutral_cases: &[(&str, &str)] = &[
        (
            "balanced_ns_and_linkage",
            "namespace legacy {\n#if 0\nnamespace inner { void a(); }\nextern \"C\" { void c(); }\n#endif\nvoid after();\n}\n",
        ),
        (
            "literals_raw_strings_comments",
            r#"namespace legacy {
#if 0
  const char* s = "namespace fake { }";
  char c = '{';
  const char* r = R"tag( } namespace fake { extern "C" { )tag";
  const char* u = u8R"d( { )d";
  /* namespace fake { */
  // }
#endif
  void after();
}
"#,
        ),
        (
            "neutral_elif_ladder",
            "namespace legacy {\n#if 0\nvoid a();\n#elif 1\nvoid b();\n#elif 0\nnamespace inner { void c(); }\n#else\nvoid d();\n#endif\nvoid after();\n}\n",
        ),
        (
            "neutral_nested_if",
            "namespace legacy {\n#if 0\n#if INNER\nvoid a();\n#else\nvoid b();\n#endif\n#endif\nvoid after();\n}\n",
        ),
        (
            "live_arm_macro_namespace",
            "#define OPEN_X namespace x {\n#define CLOSE_X }\nnamespace legacy {\n#if 1\nOPEN_X\nvoid in_x();\nCLOSE_X\n#else\nvoid alt();\n#endif\nvoid after();\n}\n",
        ),
        (
            "has_include_live_neutral_else",
            "#if __has_include(\"exists.h\")\n#include \"exists.h\"\n#else\nvoid fallback();\n#endif\nnamespace legacy {\nvoid after();\n}\n",
        ),
    ];

    for &(label, src) in neutral_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &[]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Structure, |u| {
                let p = u.at(before(src, "void after();")).unwrap_or_else(|e| {
                    panic!("{label} ({compat}) should certify after neutral chain, got {e:?}")
                });
                assert_eq!(u.name(Some(p.opening)), Some("legacy"), "{label} ({compat})");
            });
        }
    }

    // 3. Refusal cases at compat 19 and 22 (all compile cleanly with clang-19 and clang-22!).
    let refusal_cases: &[(&str, &str)] = &[
        (
            "elif_ladder_one_non_neutral",
            "namespace legacy {\n#if 0\nvoid a();\n#elif 1\nvoid b();\n#elif 0\nnamespace shifted {\n#else\nvoid c();\n#endif\nvoid after();\n}\n",
        ),
        (
            "extern_c_crossing",
            "namespace legacy {\n#ifdef ALT\nextern \"C\" {\n#endif\nvoid after();\n#ifdef ALT\n}\n#endif\n}\n",
        ),
        (
            "close_then_reopen",
            "namespace legacy {\n#ifdef ALT\n}\nnamespace other {\n#endif\nvoid after();\n}\n",
        ),
        (
            "nested_if_non_neutral",
            "namespace legacy {\n#if 0\n#if INNER\nnamespace shifted {\n#else\nvoid ok();\n#endif\n#endif\nvoid after();\n}\n",
        ),
        (
            "nested_if_deadly_trap",
            "namespace legacy {\n#if 0\n#if INNER\nnamespace shifted {\n#else\n}\n#endif\n#endif\nvoid after();\n}\n",
        ),
        (
            "active_macro_unbalanced_brace",
            "#define OPEN_NS namespace shifted {\nnamespace legacy {\n#ifdef ALT\nOPEN_NS\n#endif\nvoid after();\n#ifdef ALT\n}\n#endif\n}\n",
        ),
        (
            "skipped_define_macro_hazard",
            "#ifdef ALT\n#define OPEN_NS namespace shifted {\n#endif\nnamespace legacy {\n#ifdef ALT\nOPEN_NS\n#endif\nvoid after();\n#ifdef ALT\n}\n#endif\n}\n",
        ),
        (
            "has_include_missing_include",
            "#if __has_include(\"missing_hdr.h\")\n#include \"missing_hdr.h\"\n#endif\nnamespace legacy {\nvoid after();\n}\n",
        ),
        (
            "has_include_missing_ns",
            "namespace legacy {\n#if __has_include(\"missing_hdr.h\")\nnamespace shifted {\n#endif\nvoid after();\n#if __has_include(\"missing_hdr.h\")\n}\n#endif\n}\n",
        ),
    ];

    for &(label, src) in refusal_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-UALT"]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-UALT"], src, PpRecordScope::Structure, |u| {
                assert!(
                    matches!(
                        u.at(before(src, "void after();")),
                        Err(R::ConditionalArmChangesScope { .. })
                    ),
                    "{label} ({compat}) expected ConditionalArmChangesScope, got {:?}",
                    u.at(before(src, "void after();"))
                );
            });
        }
    }

    // 4. Snapshot-restored prefix carrying a skipped `#define` hazard into consumer
    //    `placement_admissible` (works identically in Structure and Full scope).
    let prefix_src = "#ifdef ALT\n#define SNAP_OPEN_NS namespace shifted {\n#endif\n";
    let tail_src = "namespace consumer {\n  void before_cond();\n#ifdef ALT\n  SNAP_OPEN_NS\n#endif\n  void after_cond();\n#ifdef ALT\n  }\n#endif\n}\n";
    for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
        let sm = SourceManager::new();
        let interner = Arc::new(Interner::new());
        let pre_f = sm.add_virtual("pre.h", prefix_src.to_owned()).unwrap();
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let mut po = PpOptions::new(Std::Cxx20);
        po.pp_record = true;
        po.pp_record_scope = scope;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, po);
        pp.enter_main_file(pre_f);
        while !pp.next().is_eof() {}
        pp.end_main_file().unwrap();

        let mut w = kiln_snap::Writer::new();
        w.put(&sm);
        w.put(&interner);
        pp.snap_put(&mut w).unwrap();
        pp.snap_put_record(&mut w);
        let bytes = w.into_bytes();

        let mut r = kiln_snap::Reader::new(&bytes);
        let sm2: SourceManager = r.get().unwrap();
        let interner2: Arc<Interner> = r.get().unwrap();
        let sink2 = MemorySink::new();
        let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), sink2.clone());
        let mut po2 = PpOptions::new(Std::Cxx20);
        po2.pp_record = true;
        po2.pp_record_scope = PpRecordScope::Structure;
        let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, po2);
        pp2.snap_restore(&mut r).unwrap();
        assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), kiln_pp::RecordCarry::Restored);
        r.finish().unwrap();

        let tail_f = sm2.add_virtual("tail.cpp", tail_src.to_owned()).unwrap();
        pp2.enter_next_main_file(tail_f).unwrap();
        let parse_opts = ParseOptions { std: Std::Cxx20, decl_extents: true, ..Default::default() };
        let (tu, pp2) = kiln_parse::parse_preprocessed(
            pp2,
            Arc::clone(&interner2),
            &engine2,
            Target::for_arch(Arch::X86_64),
            &parse_opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine2.error_count(), 0, "{:?}", sink2.take());
        let rec = pp2.record().unwrap();
        let before_pos = placement_admissible(
            &tu.ast,
            &sm2,
            rec,
            tail_f,
            u32::try_from(before(tail_src, "void before_cond();")).unwrap(),
        );
        assert!(before_pos.is_ok(), "{scope:?}: before_cond should certify: {before_pos:?}");
        let after_pos = placement_admissible(
            &tu.ast,
            &sm2,
            rec,
            tail_f,
            u32::try_from(before(tail_src, "void after_cond();")).unwrap(),
        );
        assert!(
            matches!(after_pos, Err(R::ConditionalArmChangesScope { .. })),
            "{scope:?}: after_cond must refuse via restored snapshot hazard: {after_pos:?}"
        );
    }
}

/// WP-5217: live expansions of macros altered by conditional arms (same file,
/// included header, `#undef`/redefine-empty, and snapshot-restored PCH prefix)
/// and non-neutral chains in included files, includer chains, and PCH prefixes.
/// Verified at `-fclang-compat=19` and `-fclang-compat=22` in both `Structure`
/// and `Full` record scopes, and cross-checked with `clang++-19` and
/// `clang++-22` under both `-UALT` and `-DALT`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5217_live_macro_hazards_and_include_chains() {
    let dir = scratch::scratch("wp5217-macros-includes");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    // 1. Same-file BEGIN_V / END_V (empty in live build under -UALT, opens
    //    `namespace shifted {` under -DALT).
    let same_file_macro = "\
#ifdef ALT
#define BEGIN_V namespace shifted {
#define END_V }
#else
#define BEGIN_V
#define END_V
#endif
namespace legacy {
void keep1();
BEGIN_V
void other();
END_V
}
";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), same_file_macro, &["-UALT"]);
        compile_with_clang(cc, dir.as_ref(), same_file_macro, &["-DALT"]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            for flag in ["-UALT", "-DALT"] {
                with_front_end(dir.as_ref(), compat, &[flag], same_file_macro, scope, |u| {
                    let p_before = u.at(after(same_file_macro, "void keep1();")).unwrap();
                    assert_eq!(u.name(Some(p_before.opening)), Some("legacy"));
                    let at_other = u.at(before(same_file_macro, "void other();"));
                    assert!(
                        matches!(at_other, Err(R::ConditionalArmChangesScope { .. })),
                        "same_file_macro {compat} {scope:?} {flag}: expected refusal, got {at_other:?}"
                    );
                });
            }
        }
    }

    // 2. Included `cfg.h` defining `BEGIN_V` as `inline namespace v2 {` under ALT.
    std::fs::write(
        dir.join("cfg.h"),
        "\
#ifndef CFG_H
#define CFG_H
#ifdef ALT
#define BEGIN_V inline namespace v2 {
#define END_V }
#else
#define BEGIN_V
#define END_V
#endif
#endif
",
    )
    .unwrap();
    let via_cfg = "\
#include \"cfg.h\"
namespace legacy {
void keep1();
BEGIN_V
void other();
END_V
}
";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), via_cfg, &["-UALT"]);
        compile_with_clang(cc, dir.as_ref(), via_cfg, &["-DALT"]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            for flag in ["-UALT", "-DALT"] {
                with_front_end(dir.as_ref(), compat, &[flag], via_cfg, scope, |u| {
                    let p_before = u.at(after(via_cfg, "void keep1();")).unwrap();
                    assert_eq!(u.name(Some(p_before.opening)), Some("legacy"));
                    let at_other = u.at(before(via_cfg, "void other();"));
                    assert!(
                        matches!(at_other, Err(R::ConditionalArmChangesScope { .. })),
                        "via_cfg {compat} {scope:?} {flag}: expected refusal, got {at_other:?}"
                    );
                });
            }
        }
    }

    // 3. `#undef` / redefine-empty variant: live `BEGIN_V` opens `inner`,
    //    skipped `#ifdef ALT` undefines and redefines empty.
    let undef_redef = "\
#define BEGIN_V namespace inner {
#define END_V }
#ifdef ALT
#undef BEGIN_V
#undef END_V
#define BEGIN_V
#define END_V
#endif
namespace legacy {
void keep1();
BEGIN_V
void other();
END_V
}
";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), undef_redef, &["-UALT"]);
        compile_with_clang(cc, dir.as_ref(), undef_redef, &["-DALT"]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            for flag in ["-UALT", "-DALT"] {
                with_front_end(dir.as_ref(), compat, &[flag], undef_redef, scope, |u| {
                    let p_before = u.at(after(undef_redef, "void keep1();")).unwrap();
                    assert_eq!(u.name(Some(p_before.opening)), Some("legacy"));
                    let at_other = u.at(before(undef_redef, "void other();"));
                    assert!(
                        matches!(at_other, Err(R::ConditionalArmChangesScope { .. })),
                        "undef_redef {compat} {scope:?} {flag}: expected refusal, got {at_other:?}"
                    );
                });
            }
        }
    }

    // 4. Included `open.inc` / `close.inc` inside `namespace legacy {`.
    std::fs::write(dir.join("open.inc"), "#ifdef ALT\nnamespace shifted {\n#endif\n").unwrap();
    std::fs::write(dir.join("close.inc"), "#ifdef ALT\n}\n#endif\n").unwrap();
    let inc_inside_ns = "\
namespace legacy {
void keep1();
#include \"open.inc\"
void other();
#include \"close.inc\"
}
";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), inc_inside_ns, &["-UALT"]);
        compile_with_clang(cc, dir.as_ref(), inc_inside_ns, &["-DALT"]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &["-UALT"], inc_inside_ns, scope, |u| {
                let p_before = u.at(before(inc_inside_ns, "#include \"open.inc\"")).unwrap();
                assert_eq!(u.name(Some(p_before.opening)), Some("legacy"));
                let at_other = u.at(before(inc_inside_ns, "void other();"));
                let Err(R::ConditionalArmChangesScope { chain, arm }) = at_other else {
                    panic!(
                        "inc_inside_ns {compat} {scope:?}: expected ConditionalArmChangesScope, got {at_other:?}"
                    );
                };
                let open_file = u.file("open.inc");
                assert_eq!(u.sm.offset_of(u.pp.cond(chain).hash).map(|(f, _)| f), Some(open_file));
                assert_eq!(u.sm.offset_of(u.pp.cond(arm).hash).map(|(f, _)| f), Some(open_file));
            });
            with_front_end(dir.as_ref(), compat, &["-DALT"], inc_inside_ns, scope, |u| {
                let p_before = u.at(after(inc_inside_ns, "void keep1();")).unwrap();
                assert_eq!(u.name(Some(p_before.opening)), Some("legacy"));
                assert_eq!(
                    u.at(before(inc_inside_ns, "void other();")),
                    Err(R::OpeningSpansFiles),
                    "inc_inside_ns -DALT {compat} {scope:?}"
                );
            });
        }
    }

    // 5. Mirror case: includer wraps `#include "body.h"` in `#ifdef ALT namespace shifted { #endif`.
    let body_src = "void a();\nvoid b();\n";
    std::fs::write(dir.join("body.h"), body_src).unwrap();
    let includer_wraps = "\
#ifdef ALT
namespace shifted {
#endif
#include \"body.h\"
#ifdef ALT
}
#endif
";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), includer_wraps, &["-UALT"]);
        compile_with_clang(cc, dir.as_ref(), includer_wraps, &["-DALT"]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &["-UALT"], includer_wraps, scope, |u| {
                let body_file = u.file("body.h");
                let res = u.check(body_file, before(body_src, "void b();"));
                let Err(R::ConditionalArmChangesScope { chain, .. }) = res else {
                    panic!(
                        "includer_wraps {compat} {scope:?}: expected ConditionalArmChangesScope, got {res:?}"
                    );
                };
                assert_eq!(u.sm.offset_of(u.pp.cond(chain).hash).map(|(f, _)| f), Some(u.main));
            });
            with_front_end(dir.as_ref(), compat, &["-DALT"], includer_wraps, scope, |u| {
                let body_file = u.file("body.h");
                assert_eq!(
                    u.check(body_file, before(body_src, "void b();")),
                    Err(R::OpeningSpansFiles),
                    "includer_wraps -DALT {compat} {scope:?}"
                );
            });
        }
    }

    // 6. Neutral included headers (include-guarded and `#pragma once`, even
    //    included twice) MUST still certify.
    std::fs::write(
        dir.join("neutral_guard.h"),
        "#ifndef NEUTRAL_GUARD_H\n#define NEUTRAL_GUARD_H\nvoid g_decl();\n#endif\n",
    )
    .unwrap();
    std::fs::write(dir.join("neutral_once.h"), "#pragma once\nvoid o_decl();\n").unwrap();
    let neutral_includes = "\
#include \"neutral_guard.h\"
#include \"neutral_guard.h\"
#include \"neutral_once.h\"
#include \"neutral_once.h\"
namespace legacy {
void target();
}
";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &[],
            neutral_includes,
            PpRecordScope::Structure,
            |u| {
                let p = u.at(before(neutral_includes, "void target();")).unwrap();
                assert_eq!(u.name(Some(p.opening)), Some("legacy"));
            },
        );
    }

    // 7. Snapshot-restored PCH prefixes:
    //    (a) prefix defines `PCH_BEGIN` as `namespace from_pch {` under ALT
    //        (empty under `#else`), tail expands `PCH_BEGIN` live;
    //    (b) prefix itself has `#ifdef ALT namespace hdr_shifted { #endif`.
    let pch_macro_prefix = "\
#ifdef ALT
#define PCH_BEGIN namespace from_pch {
#define PCH_END }
#else
#define PCH_BEGIN
#define PCH_END
#endif
";
    let pch_macro_tail = "\
namespace consumer {
void before_macro();
PCH_BEGIN
void after_macro();
PCH_END
}
";
    let pch_chain_prefix = "\
#ifdef ALT
namespace hdr_shifted {
#endif
";
    let pch_chain_tail = "\
void tail_decl();
#ifdef ALT
}
#endif
";
    for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
        // (a) PCH macro hazard expanded live in tail.
        let sm = SourceManager::new();
        let interner = Arc::new(Interner::new());
        let pre_f = sm.add_virtual("pre_macro.h", pch_macro_prefix.to_owned()).unwrap();
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let mut po = PpOptions::new(Std::Cxx20);
        po.pp_record = true;
        po.pp_record_scope = scope;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, po);
        pp.enter_main_file(pre_f);
        while !pp.next().is_eof() {}
        pp.end_main_file().unwrap();

        let mut w = kiln_snap::Writer::new();
        w.put(&sm);
        w.put(&interner);
        pp.snap_put(&mut w).unwrap();
        pp.snap_put_record(&mut w);
        let bytes = w.into_bytes();

        let mut r = kiln_snap::Reader::new(&bytes);
        let sm2: SourceManager = r.get().unwrap();
        let interner2: Arc<Interner> = r.get().unwrap();
        let sink2 = MemorySink::new();
        let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), sink2.clone());
        let mut po2 = PpOptions::new(Std::Cxx20);
        po2.pp_record = true;
        po2.pp_record_scope = scope;
        let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, po2);
        pp2.snap_restore(&mut r).unwrap();
        assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), kiln_pp::RecordCarry::Restored);
        r.finish().unwrap();

        let tail_f = sm2.add_virtual("tail.cpp", pch_macro_tail.to_owned()).unwrap();
        pp2.enter_next_main_file(tail_f).unwrap();
        let parse_opts = ParseOptions { std: Std::Cxx20, decl_extents: true, ..Default::default() };
        let (tu, pp2) = kiln_parse::parse_preprocessed(
            pp2,
            Arc::clone(&interner2),
            &engine2,
            Target::for_arch(Arch::X86_64),
            &parse_opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine2.error_count(), 0, "{:?}", sink2.take());
        let rec = pp2.record().unwrap();
        assert!(
            placement_admissible(
                &tu.ast,
                &sm2,
                rec,
                tail_f,
                u32::try_from(after(pch_macro_tail, "void before_macro();")).unwrap(),
            )
            .is_ok(),
            "pch_macro {scope:?}: before PCH_BEGIN must certify"
        );
        let after_macro = placement_admissible(
            &tu.ast,
            &sm2,
            rec,
            tail_f,
            u32::try_from(before(pch_macro_tail, "void after_macro();")).unwrap(),
        );
        assert!(
            matches!(after_macro, Err(R::ConditionalArmChangesScope { .. })),
            "pch_macro {scope:?}: after PCH_BEGIN must refuse, got {after_macro:?}"
        );

        // (b) PCH prefix with its own non-neutral conditional chain.
        let sm = SourceManager::new();
        let interner = Arc::new(Interner::new());
        let pre_f = sm.add_virtual("pre_chain.h", pch_chain_prefix.to_owned()).unwrap();
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let mut po = PpOptions::new(Std::Cxx20);
        po.pp_record = true;
        po.pp_record_scope = scope;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, po);
        pp.enter_main_file(pre_f);
        while !pp.next().is_eof() {}
        pp.end_main_file().unwrap();

        let mut w = kiln_snap::Writer::new();
        w.put(&sm);
        w.put(&interner);
        pp.snap_put(&mut w).unwrap();
        pp.snap_put_record(&mut w);
        let bytes = w.into_bytes();

        let mut r = kiln_snap::Reader::new(&bytes);
        let sm2: SourceManager = r.get().unwrap();
        let interner2: Arc<Interner> = r.get().unwrap();
        let sink2 = MemorySink::new();
        let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), sink2.clone());
        let mut po2 = PpOptions::new(Std::Cxx20);
        po2.pp_record = true;
        po2.pp_record_scope = scope;
        let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, po2);
        pp2.snap_restore(&mut r).unwrap();
        assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), kiln_pp::RecordCarry::Restored);
        r.finish().unwrap();

        let tail_f = sm2.add_virtual("tail_chain.cpp", pch_chain_tail.to_owned()).unwrap();
        pp2.enter_next_main_file(tail_f).unwrap();
        let (tu, pp2) = kiln_parse::parse_preprocessed(
            pp2,
            Arc::clone(&interner2),
            &engine2,
            Target::for_arch(Arch::X86_64),
            &parse_opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine2.error_count(), 0, "{:?}", sink2.take());
        let rec = pp2.record().unwrap();
        let at_tail = placement_admissible(
            &tu.ast,
            &sm2,
            rec,
            tail_f,
            u32::try_from(before(pch_chain_tail, "void tail_decl();")).unwrap(),
        );
        assert!(
            matches!(at_tail, Err(R::ConditionalArmChangesScope { .. })),
            "pch_chain {scope:?}: tail position must refuse, got {at_tail:?}"
        );
    }
}

/// WP-5224: `placement_admissible_in` floors step 7's conditional-chain
/// scope-neutrality checks at the start of `outer`'s head (`namespace` or
/// leading `inline`, checking chains whose `#endif` lies at or after the head
/// start or that remain open at the position). Verified at compat 19 and 22,
/// in `Structure` and `Full` scopes, and cross-checked with `clang++-19` and
/// `clang++-22`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5224_placement_admissible_in_repro_and_chains() {
    let dir = scratch::scratch("wp5224-placement-chains");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    // 1. Exact repro and include-guarded header pattern: unread `#include`
    //    above `namespace legacy {` refuses under TU (`placement_admissible` /
    //    `outer = ast.tu`) but certifies under `outer = legacy`.
    let repro = "\
#if __has_include(\"missing.h\")
#include \"missing.h\"
#endif
namespace legacy {
int m();
int s();
}
";
    let guarded_repro = "\
#ifndef GUARD_H
#define GUARD_H
#if __has_include(\"missing.h\")
#include \"missing.h\"
#endif
namespace legacy {
int m();
int s();
}
#endif
";
    for src in [repro, guarded_repro] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &[]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &[], src, scope, |u| {
                    let legacy = u.ns("legacy");
                    let at_s = before(src, "int s();");
                    let p = u.at_in(at_s, legacy).unwrap_or_else(|e| {
                        panic!("{compat} {scope:?} outer=legacy should certify: {e:?}")
                    });
                    assert_eq!(p.opening, legacy);
                    assert_eq!(u.name(p.prev), Some("m"));
                    assert_eq!(u.name(p.next), Some("s"));
                    assert!(matches!(u.at(at_s), Err(R::ConditionalArmChangesScope { .. })));
                    assert_eq!(u.at_in(at_s, u.ast.tu), u.at(at_s));
                });
            }
        }
    }

    // 2. Non-neutral chains inside `legacy` before position still refuse under
    //    `outer = legacy` (including a skipped `#define` hazard defined before
    //    `legacy`'s `{` and referenced in a skipped arm inside `legacy`).
    let inside_refusals: &[(&str, &str, &[&str])] = &[
        (
            "missing_include_inside",
            "namespace legacy {\n#if __has_include(\"missing.h\")\n#include \"missing.h\"\n#endif\nint s();\n}\n",
            &[],
        ),
        (
            "non_neutral_ns_inside",
            "namespace legacy {\n#ifdef ALT\nnamespace shifted {\n#endif\nint s();\n#ifdef ALT\n}\n#endif\n}\n",
            &["-UALT"],
        ),
        (
            "skipped_define_before_used_inside",
            "#ifdef ALT\n#define OPEN_SHIFTED namespace shifted {\n#endif\nnamespace legacy {\n#ifdef ALT\nOPEN_SHIFTED\n#endif\nint s();\n#ifdef ALT\n}\n#endif\n}\n",
            &["-UALT"],
        ),
    ];
    for &(label, src, flags) in inside_refusals {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, flags);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, flags, src, PpRecordScope::Structure, |u| {
                let legacy = u.ns("legacy");
                assert!(
                    matches!(
                        u.at_in(before(src, "int s();"), legacy),
                        Err(R::ConditionalArmChangesScope { .. })
                    ),
                    "{label} ({compat}) expected ConditionalArmChangesScope",
                );
            });
        }
    }

    // 3. Chains crossing `outer`'s `{`:
    //    (a) live arm opened `legacy` and `#endif` lies before `at` (even with a
    //        neutral `#else` arm);
    //    (b) `extern "C" {` in unread `#else` arm of a chain crossing `legacy`'s `{`;
    //    (c) `extern "C" {` opened before `legacy` and closed inside `legacy`;
    //    (d) chain opening before `legacy` and still open at `at` with an unread
    //        non-neutral `#else`.
    let live_opens_outer = "\
#ifndef ALT
namespace legacy {
int m();
#else
int dummy();
#endif
int s();
#ifndef ALT
}
#endif
";
    let extern_c_crossing = "\
#ifndef ALT
namespace legacy {
int m();
#else
extern \"C\" {
namespace legacy {
int m();
#endif
int s();
}
#ifdef ALT
}
#endif
";
    let extern_c_closes_inside = "\
#ifdef ALT
extern \"C\" {
#endif
namespace legacy {
int m();
#ifdef ALT
}
}
namespace legacy {
#endif
int s();
}
";
    let open_at_pos_unknown = "\
#ifndef ALT
namespace legacy {
int m();
int s();
}
#else
#include \"missing.h\"
#endif
";
    for &(label, src, both_configs) in &[
        ("live_opens_outer", live_opens_outer, true),
        ("extern_c_crossing", extern_c_crossing, true),
        ("extern_c_closes_inside", extern_c_closes_inside, true),
        ("open_at_pos_unknown", open_at_pos_unknown, false),
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-UALT"]);
            if both_configs {
                compile_with_clang(cc, dir.as_ref(), src, &["-DALT"]);
            }
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-UALT"], src, PpRecordScope::Structure, |u| {
                let legacy = u.ns("legacy");
                assert!(
                    matches!(
                        u.at_in(before(src, "int s();"), legacy),
                        Err(R::ConditionalArmChangesScope { .. })
                    ),
                    "{label} ({compat}) expected ConditionalArmChangesScope",
                );
            });
        }
    }

    // 4. Chains still open at `at` with balanced/neutral `#else`, and `extern "C" {`
    //    wrapping the entire `namespace legacy { ... }` cleanly before `{`:
    //    both certify under `outer = legacy`.
    let open_at_pos_neutral = "\
#ifndef ALT
namespace legacy {
int m();
int s();
}
#else
namespace fallback {
int f();
}
#endif
";
    let extern_c_wraps_whole = "\
#ifdef ALT
extern \"C\" {
#endif
namespace legacy {
int m();
int s();
}
#ifdef ALT
}
#endif
";
    for &(label, src, tu_refuses) in &[
        ("open_at_pos_neutral", open_at_pos_neutral, false),
        ("extern_c_wraps_whole", extern_c_wraps_whole, true),
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-UALT"]);
            compile_with_clang(cc, dir.as_ref(), src, &["-DALT"]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-UALT"], src, PpRecordScope::Structure, |u| {
                let legacy = u.ns("legacy");
                let at_s = before(src, "int s();");
                let p = u.at_in(at_s, legacy).unwrap_or_else(|e| {
                    panic!("{label} ({compat}) outer=legacy should certify: {e:?}")
                });
                assert_eq!(p.opening, legacy);
                if tu_refuses {
                    assert!(matches!(u.at(at_s), Err(R::ConditionalArmChangesScope { .. })));
                } else {
                    assert_eq!(u.at(at_s), Ok(p));
                }
            });
        }
    }
}

/// WP-5224: scope of narrowing for live hazardous macro expansions (`BEGIN_V`),
/// included files (`open.inc`), and includer-chain conditionals — hazards
/// before `outer`'s `{` drop out, while hazards between `outer`'s `{` and `at`
/// remain refused. Verified at compat 19 and 22, `Structure` and `Full`, and
/// cross-checked with `clang++-19` and `clang++-22`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5224_placement_admissible_in_narrowing_macros_includes_and_includers() {
    let dir = scratch::scratch("wp5224-placement-narrowing");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    // Helper files in `dir`:
    // - `macros.h`: defines a conditional scope-macro pair `BEGIN_V` / `END_V`
    // - `open.inc`: non-neutral `#ifdef ALT namespace shifted { #endif`
    // - `close.inc`: matching `#ifdef ALT } #endif`
    // - `body.h`: `namespace legacy { int m(); int s(); }`
    std::fs::write(
        dir.join("macros.h"),
        "#ifdef ALT\n#define BEGIN_V namespace shifted {\n#define END_V }\n#else\n#define BEGIN_V\n#define END_V\n#endif\n",
    )
    .unwrap();
    std::fs::write(dir.join("open.inc"), "#ifdef ALT\nnamespace shifted {\n#endif\n").unwrap();
    std::fs::write(dir.join("close.inc"), "#ifdef ALT\n}\n#endif\n").unwrap();
    let body_h = "namespace legacy {\nint m();\nint s();\n}\n";
    std::fs::write(dir.join("body.h"), body_h).unwrap();

    // 1. Live hazardous `BEGIN_V` macro expanded BEFORE `namespace legacy {`:
    //    admissible under `outer = legacy`, refused under `outer = ast.tu`.
    let macro_before_outer = "\
#include \"macros.h\"
BEGIN_V
namespace legacy {
int m();
int s();
}
END_V
";
    // 2. Live hazardous `BEGIN_V` macro expanded INSIDE `namespace legacy {`
    //    before `at` (defined in header `macros.h` before `{`):
    //    MUST still refuse under `outer = legacy`!
    let macro_inside_outer = "\
#include \"macros.h\"
namespace legacy {
int m();
BEGIN_V
int s();
END_V
}
";
    // 3. Non-neutral `#include "open.inc"` BEFORE `namespace legacy {`:
    //    admissible under `outer = legacy`, refused under `outer = ast.tu`.
    let include_before_outer = "\
#include \"open.inc\"
namespace legacy {
int m();
int s();
}
#include \"close.inc\"
";
    // 4. Non-neutral `#include "open.inc"` INSIDE `namespace legacy {` before `at`:
    //    MUST still refuse under `outer = legacy`!
    let include_inside_outer = "\
namespace legacy {
int m();
#include \"open.inc\"
int s();
#include \"close.inc\"
}
";
    // 5. Includer wraps `#include "body.h"` in `#ifdef ALT namespace shifted { #endif`:
    //    inside `body.h`, placement inside `legacy` with `outer = legacy`
    //    drops the includer-chain check -> admissible; `outer = ast.tu` refuses!
    let includer_wraps_body = "\
#ifdef ALT
namespace shifted {
#endif
#include \"body.h\"
#ifdef ALT
}
#endif
";

    for src in [
        macro_before_outer,
        macro_inside_outer,
        include_before_outer,
        include_inside_outer,
        includer_wraps_body,
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-UALT"]);
            compile_with_clang(cc, dir.as_ref(), src, &["-DALT"]);
        }
    }

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &["-UALT"], macro_before_outer, scope, |u| {
                let legacy = u.ns("legacy");
                let at_s = before(macro_before_outer, "int s();");
                assert_eq!(u.at_in(at_s, legacy).unwrap().opening, legacy);
                assert!(matches!(u.at(at_s), Err(R::ConditionalArmChangesScope { .. })));
                assert_eq!(u.at_in(at_s, u.ast.tu), u.at(at_s));
            });

            with_front_end(dir.as_ref(), compat, &["-UALT"], macro_inside_outer, scope, |u| {
                let legacy = u.ns("legacy");
                let at_s = before(macro_inside_outer, "int s();");
                assert!(
                    matches!(u.at_in(at_s, legacy), Err(R::ConditionalArmChangesScope { .. })),
                    "{compat} {scope:?}: live BEGIN_V inside legacy must refuse"
                );
            });

            with_front_end(dir.as_ref(), compat, &["-UALT"], include_before_outer, scope, |u| {
                let legacy = u.ns("legacy");
                let at_s = before(include_before_outer, "int s();");
                assert_eq!(u.at_in(at_s, legacy).unwrap().opening, legacy);
                assert!(matches!(u.at(at_s), Err(R::ConditionalArmChangesScope { .. })));
                assert_eq!(u.at_in(at_s, u.ast.tu), u.at(at_s));
            });

            with_front_end(dir.as_ref(), compat, &["-UALT"], include_inside_outer, scope, |u| {
                let legacy = u.ns("legacy");
                let at_s = before(include_inside_outer, "int s();");
                assert!(
                    matches!(u.at_in(at_s, legacy), Err(R::ConditionalArmChangesScope { .. })),
                    "{compat} {scope:?}: open.inc inside legacy must refuse"
                );
            });

            with_front_end(dir.as_ref(), compat, &["-UALT"], includer_wraps_body, scope, |u| {
                let body_file = u.file("body.h");
                let legacy = u.ns("legacy");
                let at_s = before(body_h, "int s();");
                let p = u.check_in(body_file, at_s, legacy).unwrap_or_else(|e| {
                    panic!("{compat} {scope:?}: outer=legacy in body.h should certify: {e:?}")
                });
                assert_eq!(p.opening, legacy);
                assert_eq!(u.name(p.prev), Some("m"));
                assert_eq!(u.name(p.next), Some("s"));
                assert!(
                    matches!(u.check(body_file, at_s), Err(R::ConditionalArmChangesScope { .. })),
                    "{compat} {scope:?}: outer=TU in body.h must refuse via includer chain"
                );
                assert_eq!(u.check_in(body_file, at_s, u.ast.tu), u.check(body_file, at_s));
            });
        }
    }
}

/// WP-5224: nested `outer`, `inline namespace`, C++17/20 nested
/// `namespace a::b {`, and byte-for-byte equivalence of `outer = ast.tu` with
/// `placement_admissible` at compat 19 and 22.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5224_placement_admissible_in_nested_inline_and_tu_equiv() {
    let dir = scratch::scratch("wp5224-placement-nested");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    // 1. Nested namespace: chain between `a`'s `{` and `b`'s `{` is skipped for
    //    `outer = b` and checked for `outer = a`.
    let nested = "\
namespace a {
#if __has_include(\"missing.h\")
#include \"missing.h\"
#endif
namespace b {
int m();
int s();
}
}
";
    // 2. Inline namespace as `outer`.
    let inline_ns = "\
#if __has_include(\"missing.h\")
#include \"missing.h\"
#endif
inline namespace v1 {
int m();
int s();
}
";
    // 3. C++20 nested `namespace a::inline b {` (both `a` and `b` share `{`).
    let nested_def = "\
#if __has_include(\"missing.h\")
#include \"missing.h\"
#endif
namespace a::inline b {
int m();
int s();
}
";
    // 4. Non-neutral chain inside `namespace a::b {` refuses for both `a` and `b`.
    let nested_def_inside = "\
namespace a::b {
#if __has_include(\"missing.h\")
#include \"missing.h\"
#endif
int s();
}
";
    for src in [nested, inline_ns, nested_def, nested_def_inside] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &[]);
        }
    }

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &[], nested, PpRecordScope::Structure, |u| {
            let a = u.ns("a");
            let b = u.ns("b");
            let at_s = before(nested, "int s();");
            let p = u.at_in(at_s, b).unwrap();
            assert_eq!(p.opening, b);
            assert_eq!(u.name(p.prev), Some("m"));
            assert_eq!(u.name(p.next), Some("s"));
            assert!(matches!(u.at_in(at_s, a), Err(R::ConditionalArmChangesScope { .. })));
            assert!(matches!(u.at_in(at_s, u.ast.tu), Err(R::ConditionalArmChangesScope { .. })));
            assert_eq!(u.at_in(before(nested, "namespace b {"), b), Err(R::OuterNotEnclosing));
            assert!(matches!(
                u.at_in(before(nested, "namespace b {"), a),
                Err(R::ConditionalArmChangesScope { .. })
            ));
        });

        with_front_end(dir.as_ref(), compat, &[], inline_ns, PpRecordScope::Structure, |u| {
            let v1 = u.ns("v1");
            let at_s = before(inline_ns, "int s();");
            let p = u.at_in(at_s, v1).unwrap();
            assert_eq!(p.opening, v1);
            assert!(matches!(u.at_in(at_s, u.ast.tu), Err(R::ConditionalArmChangesScope { .. })));
        });

        with_front_end(dir.as_ref(), compat, &[], nested_def, PpRecordScope::Structure, |u| {
            let a = u.ns("a");
            let b = u.ns("b");
            let at_s = before(nested_def, "int s();");
            assert_eq!(u.at_in(at_s, b).unwrap().opening, b);
            assert_eq!(u.at_in(at_s, a).unwrap().opening, b);
            assert!(matches!(u.at_in(at_s, u.ast.tu), Err(R::ConditionalArmChangesScope { .. })));
        });

        with_front_end(
            dir.as_ref(),
            compat,
            &[],
            nested_def_inside,
            PpRecordScope::Structure,
            |u| {
                let a = u.ns("a");
                let b = u.ns("b");
                let at_s = before(nested_def_inside, "int s();");
                assert!(matches!(u.at_in(at_s, b), Err(R::ConditionalArmChangesScope { .. })));
                assert!(matches!(u.at_in(at_s, a), Err(R::ConditionalArmChangesScope { .. })));
            },
        );

        // Byte-for-byte equivalence: `outer = ast.tu` matches `placement_admissible`
        // at every byte offset of a mixed file.
        let mixed = "\
#define M int k;
#if __has_include(\"missing.h\")
#include \"missing.h\"
#endif
namespace legacy {
// comment
M
#if 0
int dead;
#endif
int s();
}
";
        with_front_end(dir.as_ref(), compat, &[], mixed, PpRecordScope::Structure, |u| {
            for off in 0..=mixed.len() {
                assert_eq!(
                    u.at_in(off, u.ast.tu),
                    u.at(off),
                    "{compat}: outer=tu diverged at offset {off}"
                );
            }
        });
    }
}

/// WP-5224: `PlacementReason::OuterNotEnclosing` cases and step 1–6 precedence.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5224_placement_admissible_in_outer_not_enclosing() {
    // 1. Before `{`, after `}`, sibling namespace, reopened second block,
    //    and non-namespace DeclIds (struct, function, out-of-range id).
    let src = "\
int before_ns();
namespace legacy {
  struct S { int field; };
  int first();
}
namespace other {
  int sibling();
}
namespace legacy {
  int reopened();
}
int after_ns();
";
    with_structure(src, &[], |u| {
        let legacies = u.all_ns("legacy");
        assert_eq!(legacies.len(), 2);
        let legacy1 = legacies[0];
        let legacy2 = legacies[1];
        let s_decl = u.decl("S");
        let fn_decl = u.decl("first");

        assert_eq!(u.at_in(before(src, "int before_ns();"), legacy1), Err(R::OuterNotEnclosing));
        assert_eq!(u.at_in(before(src, "int after_ns();"), legacy1), Err(R::OuterNotEnclosing));
        assert_eq!(u.at_in(before(src, "int sibling();"), legacy1), Err(R::OuterNotEnclosing));
        assert_eq!(u.at_in(before(src, "int reopened();"), legacy1), Err(R::OuterNotEnclosing));
        assert_eq!(u.at_in(before(src, "int reopened();"), legacy2).unwrap().opening, legacy2);

        assert_eq!(u.at_in(before(src, "int first();"), s_decl), Err(R::OuterNotEnclosing));
        assert_eq!(u.at_in(before(src, "int first();"), fn_decl), Err(R::OuterNotEnclosing));
        assert_eq!(
            u.at_in(before(src, "int first();"), DeclId::new(DeclId::MAX_INDEX)),
            Err(R::OuterNotEnclosing)
        );

        // Steps 1–6 take precedence over `OuterNotEnclosing`.
        assert_eq!(u.at_in(after(src, "namespace legacy"), legacy1), Err(R::NotMemberBoundary));
    });

    // 2. Macro-expanded `{` (both full-header macro and brace-only macro):
    //    `placement_admissible` admits the position, while
    //    `placement_admissible_in(..., legacy)` refuses with `OuterNotEnclosing`.
    for macro_src in [
        "#define OPEN_NS namespace legacy {\nOPEN_NS\nint s();\n}\n",
        "#define LBRACE {\nnamespace legacy LBRACE\nint s();\n}\n",
    ] {
        with_structure(macro_src, &[], |u| {
            let legacy = u.ns("legacy");
            let at_s = before(macro_src, "int s();");
            assert_eq!(u.at(at_s).unwrap().opening, legacy);
            assert_eq!(u.at_in(at_s, legacy), Err(R::OuterNotEnclosing));
        });
    }

    // 3. Namespace in another file: cross-file `outer` refuses with
    //    `OuterNotEnclosing`, while same-header `outer` certifies even with
    //    an unread `#include` prologue above it in the header.
    let hdr = "\
#if __has_include(\"missing.h\")
#include \"missing.h\"
#endif
namespace in_hdr {
int h1();
int h2();
}
";
    let main_src = "#include \"h.h\"\nnamespace in_main {\nint m();\n}\n";
    with_structure(main_src, &[("h.h", hdr)], |u| {
        let hdr_file = u.file("h.h");
        let in_hdr = u.ns("in_hdr");
        let in_main = u.ns("in_main");

        assert_eq!(u.at_in(before(main_src, "int m();"), in_hdr), Err(R::OuterNotEnclosing));
        assert_eq!(
            u.check_in(hdr_file, before(hdr, "int h2();"), in_main),
            Err(R::OuterNotEnclosing)
        );
        let p = u.check_in(hdr_file, before(hdr, "int h2();"), in_hdr).unwrap();
        assert_eq!(p.opening, in_hdr);
        assert_eq!(u.name(p.prev), Some("h1"));
        assert_eq!(u.name(p.next), Some("h2"));
        assert!(matches!(
            u.check(hdr_file, before(hdr, "int h2();")),
            Err(R::ConditionalArmChangesScope { .. })
        ));
    });

    // 4. Steps 1–6 precedence: linkage wrapper still gives `InsideLinkageOrExport`.
    let wrapped = "extern \"C\" { namespace legacy { int s(); } }\n";
    with_structure(wrapped, &[], |u| {
        let legacy = u.ns("legacy");
        assert_eq!(u.at_in(before(wrapped, "int s();"), legacy), Err(R::InsideLinkageOrExport));
    });

    // 5. `FrontEnd::placement_admissible_in` returns `NoRecord` without a record.
    let dir = scratch::scratch("wp5224-no-record");
    std::fs::write(dir.join("check.cpp"), "namespace legacy { int s(); }\n").unwrap();
    let mut opts = kiln_driver::front_end::FrontEndOptions::default();
    opts.working_directory = Some(dir.to_path_buf());
    opts.decl_extents = true;
    let argv = ["-std=c++20", "-fsyntax-only", "check.cpp"].map(str::to_owned);
    let result = kiln_driver::front_end::run_front_end("kiln++", &argv, opts, |fe| {
        let legacy = fe.ast.namespace_defs().next().unwrap().decl;
        fe.placement_admissible_in(fe.main_file.unwrap(), 20, legacy)
    })
    .unwrap();
    assert_eq!(result.value, Some(Err(R::NoRecord)));
}

struct SharedVec(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for SharedVec {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// WP-5224: PCH-loaded and `-include` paths (`placement_admissible_in` and
/// `FrontEnd::placement_admissible_in` after snapshot restore at compat 19 and
/// 22, in both `Structure` and `Full` scopes, with zero PCH format bump beyond
/// WP-5217's v331).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5224_placement_admissible_in_pch_snapshot_restore() {
    let dir = scratch::scratch("wp5224-pch-snapshot");
    let pre_src = "\
#if __has_include(\"missing_pch.h\")
#include \"missing_pch.h\"
#endif
#ifdef ALT
#define SNAP_OPEN_NS namespace shifted {
#define PCH_BEGIN_V namespace pch_v {
#define PCH_END_V }
#else
#define PCH_BEGIN_V
#define PCH_END_V
#endif
namespace in_pch {
  void from_pch();
}
";
    let main_src = "\
#if __has_include(\"missing.h\")
#include \"missing.h\"
#endif
PCH_BEGIN_V
namespace consumer {
  void before_cond();
#ifdef ALT
  SNAP_OPEN_NS
#endif
  void after_cond();
#ifdef ALT
  }
#endif
}
namespace live_macro_ns {
  void before_live_macro();
  PCH_BEGIN_V
  void after_live_macro();
  PCH_END_V
}
PCH_END_V
";
    let pre_path = dir.join("pre.h");
    let main_path = dir.join("main.cpp");
    std::fs::write(&pre_path, pre_src).unwrap();
    std::fs::write(&main_path, main_src).unwrap();

    let find_ns = |ast: &Ast, target: &str| {
        ast.namespace_defs()
            .find(|def| {
                ast.decls
                    .get(def.decl)
                    .name()
                    .as_ident()
                    .is_some_and(|sym| ast.symbols().as_str(sym) == target)
            })
            .map_or_else(|| panic!("namespace `{target}`"), |def| def.decl)
    };

    let before_off = u32::try_from(before(main_src, "void before_cond();")).unwrap();
    let after_off = u32::try_from(before(main_src, "void after_cond();")).unwrap();
    let before_live_off = u32::try_from(before(main_src, "void before_live_macro();")).unwrap();
    let after_live_off = u32::try_from(before(main_src, "void after_live_macro();")).unwrap();

    for (compat_tag, compat, pp_compat) in [
        ("19", "-fclang-compat=19", kiln_pp::ClangCompat::Clang19),
        ("22", "-fclang-compat=22", kiln_pp::ClangCompat::Clang22),
    ] {
        for (scope_tag, scope_flag, scope) in [
            ("structure", "-fkiln-pp-record=structure", PpRecordScope::Structure),
            ("full", "-fkiln-pp-record=full", PpRecordScope::Full),
        ] {
            // (a) Real CLI PCH snapshot write + load round-trip (zero format bump).
            let pch_name = format!("pre-{compat_tag}-{scope_tag}.pch");
            let prod_argv: Vec<String> = vec![
                "-working-directory".into(),
                dir.to_string_lossy().into_owned(),
                "-std=c++20".into(),
                compat.into(),
                scope_flag.into(),
                "-fkiln-decl-extents".into(),
                "-fkiln-pch-snapshot=write".into(),
                "-v".into(),
                "-x".into(),
                "c++-header".into(),
                "pre.h".into(),
                "-o".into(),
                pch_name.clone(),
            ];
            let prod_err = Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
            let io = kiln_driver::Io {
                stdout: Box::new(Vec::<u8>::new()),
                stderr: kiln_driver::SharedWriter::new(SharedVec(Arc::clone(&prod_err))),
                stdin: Box::new(std::io::empty()),
            };
            let prod_code = kiln_driver::run(&prod_argv, io);
            let prod_err_text = String::from_utf8_lossy(&prod_err.lock().unwrap()).into_owned();
            assert_eq!(prod_code, 0, "{compat} {scope_tag} PCH write:\n{prod_err_text}");
            assert!(
                prod_err_text.contains("snapshot written"),
                "{compat} {scope_tag} expected snapshot written:\n{prod_err_text}"
            );

            let load_argv: Vec<String> = vec![
                "-working-directory".into(),
                dir.to_string_lossy().into_owned(),
                "-std=c++20".into(),
                compat.into(),
                scope_flag.into(),
                "-fkiln-decl-extents".into(),
                "-include-pch".into(),
                pch_name,
                "-fkiln-pch-snapshot=load".into(),
                "-v".into(),
                "-fsyntax-only".into(),
                "main.cpp".into(),
            ];
            let load_err = Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
            let io = kiln_driver::Io {
                stdout: Box::new(Vec::<u8>::new()),
                stderr: kiln_driver::SharedWriter::new(SharedVec(Arc::clone(&load_err))),
                stdin: Box::new(std::io::empty()),
            };
            let load_code = kiln_driver::run(&load_argv, io);
            let load_err_text = String::from_utf8_lossy(&load_err.lock().unwrap()).into_owned();
            assert_eq!(load_code, 0, "{compat} {scope_tag} PCH load:\n{load_err_text}");
            assert!(
                load_err_text.contains("snapshot matches; restoring it"),
                "{compat} {scope_tag} expected snapshot restore:\n{load_err_text}"
            );

            // (b) In-process `kiln_snap` snapshot-restore of `SourceManager`,
            //     `Interner`, `Preprocessor`, and `PpRecord` followed by
            //     `placement_admissible_in` on the consumer file.
            let sm = SourceManager::new();
            let interner = Arc::new(Interner::new());
            let pre_f = sm.add_virtual("pre.h", pre_src.to_owned()).unwrap();
            let sink = MemorySink::new();
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
            let mut po = PpOptions::new(Std::Cxx20);
            po.pp_record = true;
            po.pp_record_scope = scope;
            let mut pp = Preprocessor::new(&sm, &engine, &interner, po);
            pp.set_feature_queries(Box::new(
                kiln_pp::ClangFeatures::new("x86_64-unknown-linux-gnu", Std::Cxx20, &[])
                    .unwrap()
                    .with_compat(pp_compat),
            ));
            pp.enter_main_file(pre_f);
            while !pp.next().is_eof() {}
            pp.end_main_file().unwrap();

            let mut w = kiln_snap::Writer::new();
            w.put(&sm);
            w.put(&interner);
            pp.snap_put(&mut w).unwrap();
            pp.snap_put_record(&mut w);
            let bytes = w.into_bytes();

            let mut r = kiln_snap::Reader::new(&bytes);
            let sm2: SourceManager = r.get().unwrap();
            let interner2: Arc<Interner> = r.get().unwrap();
            let sink2 = MemorySink::new();
            let engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), sink2.clone());
            let mut po2 = PpOptions::new(Std::Cxx20);
            po2.pp_record = true;
            po2.pp_record_scope = scope;
            let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, po2);
            pp2.set_feature_queries(Box::new(
                kiln_pp::ClangFeatures::new("x86_64-unknown-linux-gnu", Std::Cxx20, &[])
                    .unwrap()
                    .with_compat(pp_compat),
            ));
            pp2.snap_restore(&mut r).unwrap();
            assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), kiln_pp::RecordCarry::Restored);
            r.finish().unwrap();

            let tail_f = sm2.add_virtual("main.cpp", main_src.to_owned()).unwrap();
            pp2.enter_next_main_file(tail_f).unwrap();
            let parse_opts =
                ParseOptions { std: Std::Cxx20, decl_extents: true, ..Default::default() };
            let (tu, pp2) = kiln_parse::parse_preprocessed(
                pp2,
                Arc::clone(&interner2),
                &engine2,
                Target::for_arch(Arch::X86_64),
                &parse_opts,
                ConstexprLimits::default(),
            );
            assert_eq!(engine2.error_count(), 0, "{compat} {scope_tag}: {:?}", sink2.take());
            let rec = pp2.record().unwrap();
            let consumer = find_ns(&tu.ast, "consumer");
            let live_macro_ns = find_ns(&tu.ast, "live_macro_ns");

            assert!(matches!(
                placement_admissible(&tu.ast, &sm2, rec, tail_f, before_off),
                Err(R::ConditionalArmChangesScope { .. })
            ));
            assert_eq!(
                placement_admissible_in(&tu.ast, &sm2, rec, tail_f, before_off, consumer)
                    .unwrap_or_else(|e| panic!("{compat} {scope_tag} snap outer=consumer: {e:?}"))
                    .opening,
                consumer
            );
            assert!(matches!(
                placement_admissible_in(&tu.ast, &sm2, rec, tail_f, after_off, consumer),
                Err(R::ConditionalArmChangesScope { .. })
            ));
            assert_eq!(
                placement_admissible_in(&tu.ast, &sm2, rec, tail_f, before_live_off, live_macro_ns)
                    .unwrap_or_else(|e| panic!(
                        "{compat} {scope_tag} snap outer=live_macro_ns: {e:?}"
                    ))
                    .opening,
                live_macro_ns
            );
            assert!(matches!(
                placement_admissible_in(&tu.ast, &sm2, rec, tail_f, after_live_off, live_macro_ns),
                Err(R::ConditionalArmChangesScope { .. })
            ));

            // (c) `FrontEnd::placement_admissible_in` with `-include pre.h`:
            //     verifies forced-header prefix narrowing + cross-file `in_pch`
            //     returning `OuterNotEnclosing`.
            let cons_err = Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
            let mut opts = kiln_driver::front_end::FrontEndOptions::default();
            opts.working_directory = Some(dir.to_path_buf());
            opts.stderr = Some(kiln_driver::SharedWriter::new(SharedVec(Arc::clone(&cons_err))));
            opts.pp_record = true;
            opts.pp_record_scope = scope;
            opts.decl_extents = true;
            let cons_argv: Vec<String> = vec![
                "-std=c++20".into(),
                compat.into(),
                "-include".into(),
                "pre.h".into(),
                "-fsyntax-only".into(),
                "main.cpp".into(),
            ];
            let res = kiln_driver::front_end::run_front_end("kiln++", &cons_argv, opts, |fe| {
                let main = fe.main_file.unwrap();
                let consumer = find_ns(fe.ast, "consumer");
                let live_macro_ns = find_ns(fe.ast, "live_macro_ns");
                let in_pch = find_ns(fe.ast, "in_pch");
                (
                    consumer,
                    live_macro_ns,
                    fe.placement_admissible(main, before_off),
                    fe.placement_admissible_in(main, before_off, consumer),
                    fe.placement_admissible_in(main, after_off, consumer),
                    fe.placement_admissible_in(main, before_live_off, live_macro_ns),
                    fe.placement_admissible_in(main, after_live_off, live_macro_ns),
                    fe.placement_admissible_in(main, before_off, in_pch),
                )
            })
            .unwrap();
            let cons_err_text = String::from_utf8_lossy(&cons_err.lock().unwrap()).into_owned();
            assert_eq!(res.errors, 0, "{compat} {scope_tag} consumer errors:\n{cons_err_text}");
            assert_eq!(
                res.driver_errors, 0,
                "{compat} {scope_tag} consumer driver errors:\n{cons_err_text}"
            );
            let (
                consumer,
                live_macro_ns,
                tu_before,
                in_before,
                in_after,
                in_live_before,
                in_live_after,
                pch_outer,
            ) = res.value.unwrap();
            assert!(
                matches!(tu_before, Err(R::ConditionalArmChangesScope { .. })),
                "{compat} {scope_tag}: TU query should fail on prologue/-include hazards: {tu_before:?}"
            );
            assert_eq!(in_before.unwrap().opening, consumer);
            assert!(matches!(in_after, Err(R::ConditionalArmChangesScope { .. })));
            assert_eq!(in_live_before.unwrap().opening, live_macro_ns);
            assert!(matches!(in_live_after, Err(R::ConditionalArmChangesScope { .. })));
            assert_eq!(pch_outer, Err(R::OuterNotEnclosing));
        }
    }
}

/// Unified conditional scope-macro rule:
/// - a guarded header base definition overridden under a later `#ifdef` must
///   refuse in both configurations;
/// - nested `#ifdef A` / `#ifdef B` overrides must refuse in both `-DB` and
///   `-UB`;
/// - redefinition in a header (guarded or unguarded) included inside `#ifdef`
///   must walk the whole include stack and refuse in both configurations;
/// - unclosed `namespace` head macros defined conditionally must refuse;
/// - unconditional definitions and purely include-guarded definitions without
///   any enclosing non-guard conditional must still certify.
#[test]
#[allow(clippy::too_many_lines)]
fn scope_macro_overrides_and_include_stack_conditionals() {
    let dir = scratch::scratch("wp5217-scope-override");
    let run_both = |src: &str, extra: &[&str], label: &str, target: &str| {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(&dir, compat, extra, src, scope, |u| {
                    let got = u.at(before(src, target));
                    assert!(
                        matches!(got, Err(R::ConditionalArmChangesScope { .. })),
                        "{label} {extra:?} {compat} {scope:?}: expected ConditionalArmChangesScope, got {got:?}"
                    );
                });
            }
        }
    };

    // 1. Guarded header `cfgg.h` defines `BEGIN_V` / `END_V`; a later
    //    `#ifdef ALT` overrides them. Must refuse under both `-UALT` and `-DALT`.
    let cfgg_h = "\
#ifndef CFGG_H
#define CFGG_H
#define BEGIN_V namespace v1 {
#define END_V }
#endif
";
    std::fs::write(dir.join("cfgg.h"), cfgg_h).unwrap();
    let guarded_plus_override = "\
#include \"cfgg.h\"
#ifdef ALT
#undef BEGIN_V
#undef END_V
#define BEGIN_V namespace v1 { namespace v2 {
#define END_V }}
#endif
namespace legacy {
void keep1();
BEGIN_V
void other();
END_V
}
";
    run_both(guarded_plus_override, &[], "guarded_override -UALT", "void other();");
    run_both(guarded_plus_override, &["-DALT"], "guarded_override -DALT", "void other();");

    // 2. Nested `#ifdef A` defines `BEGIN_V`, inner `#ifdef B` overrides it.
    //    Must refuse under both `-DA -DB` and `-DA -UB`.
    let nested_override = "\
#ifdef A
#define BEGIN_V namespace a {
#define END_V }
#ifdef B
#undef BEGIN_V
#undef END_V
#define BEGIN_V namespace b {
#define END_V }
#endif
namespace legacy {
void keep1();
BEGIN_V
void other();
END_V
}
#endif
";
    run_both(nested_override, &["-DA", "-DB"], "nested_override -DA -DB", "void other();");
    run_both(nested_override, &["-DA", "-UB"], "nested_override -DA -UB", "void other();");

    // 3. Included redefinition header inside `#ifdef ALT` — both unguarded and
    //    wrapped in its own `#ifndef` include guard.
    let alt_redef_unguarded = "\
#undef BEGIN_V
#undef END_V
#define BEGIN_V namespace v2 {
#define END_V }
";
    let alt_redef_guarded = "\
#ifndef ALT_REDEF_H
#define ALT_REDEF_H
#undef BEGIN_V
#undef END_V
#define BEGIN_V namespace v2 {
#define END_V }
#endif
";
    std::fs::write(dir.join("alt_redef_unguarded.h"), alt_redef_unguarded).unwrap();
    std::fs::write(dir.join("alt_redef_guarded.h"), alt_redef_guarded).unwrap();
    for (label, hdr) in [
        ("inc_stack_unguarded", "alt_redef_unguarded.h"),
        ("inc_stack_guarded", "alt_redef_guarded.h"),
    ] {
        let src = format!(
            "\
#define BEGIN_V namespace v1 {{
#define END_V }}
#ifdef ALT
#include \"{hdr}\"
#endif
namespace legacy {{
void keep1();
BEGIN_V
void other();
END_V
}}
"
        );
        run_both(&src, &["-DALT"], label, "void other();");
        run_both(&src, &[], label, "void other();");
    }

    // 4. Conditional `namespace` head macro without braces in the replacement
    //    list (`NS_HEAD { ... }`).
    let ns_head_src = "\
#ifdef ALT
#define NS_HEAD namespace shifted
#else
#define NS_HEAD namespace other
#endif
NS_HEAD {
void target();
}
";
    run_both(ns_head_src, &[], "ns_head -UALT", "void target();");
    run_both(ns_head_src, &["-DALT"], "ns_head -DALT", "void target();");

    // 5. Positives: unconditional and purely include-guarded definitions MUST
    //    certify (including expanding the macro inside the guarded header).
    let uncond_src = "\
#define BEGIN_V namespace v1 {
#define END_V }
namespace legacy {
BEGIN_V
void target();
END_V
}
";
    let guarded_only_src = "\
#include \"cfgg.h\"
namespace legacy {
BEGIN_V
void target();
END_V
}
";
    let cfgg_self_use = "\
#ifndef CFGG_SELF_H
#define CFGG_SELF_H
#define BEGIN_S namespace s1 {
#define END_S }
BEGIN_S
void in_hdr();
END_S
#endif
";
    std::fs::write(dir.join("cfgg_self.h"), cfgg_self_use).unwrap();
    let guarded_self_use_main = "\
#include \"cfgg_self.h\"
namespace legacy {
BEGIN_S
void target();
END_S
}
";
    let neutral_decls_src = "\
namespace legacy {
#ifdef ALT
void alt_decl();
#else
void base_decl();
#endif
void target();
}
";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&dir, compat, &[], uncond_src, scope, |u| {
                let p = u.at(before(uncond_src, "void target();")).unwrap();
                assert_eq!(u.name(Some(p.opening)), Some("v1"));
            });
            with_front_end(&dir, compat, &[], guarded_only_src, scope, |u| {
                let p = u.at(before(guarded_only_src, "void target();")).unwrap();
                assert_eq!(u.name(Some(p.opening)), Some("v1"));
            });
            with_front_end(&dir, compat, &[], guarded_self_use_main, scope, |u| {
                let p = u.at(before(guarded_self_use_main, "void target();")).unwrap();
                assert_eq!(u.name(Some(p.opening)), Some("s1"));
            });
            with_front_end(&dir, compat, &[], neutral_decls_src, scope, |u| {
                let p = u.at(before(neutral_decls_src, "void target();")).unwrap();
                assert_eq!(u.name(Some(p.opening)), Some("legacy"));
            });
        }
    }
}

/// WP-5224: conditional chains, hazardous scope macros, and `#include`s inside
/// `outer`'s own head (between `inline`/`namespace` and `{`) must still refuse
/// with `ConditionalArmChangesScope`, and macro-expanded head keywords
/// (`namespace` / `inline`) must refuse with `OuterNotEnclosing`. Verified at
/// compat 19 and 22, in `Structure` and `Full` scopes, and cross-checked with
/// `clang++-19` and `clang++-22`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5224_placement_admissible_in_head_hazards_and_macro_keywords() {
    let dir = scratch::scratch("wp5224-placement-head-hazards");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    std::fs::write(dir.join("head.inc"), "#ifdef ALT\n{ namespace extra\n#endif\n").unwrap();

    // 1. `#ifdef` inside `namespace legacy ... {` head.
    let ifdef_in_head = "\
namespace legacy
#ifdef ALT
{ namespace extra
#endif
{
int m();
int s();
}
#ifdef ALT
}
#endif
";
    // 2. Conditional scope macro expanded inside `namespace legacy LEGACY_HEAD {`.
    let macro_in_head = "\
#ifdef ALT
#define LEGACY_HEAD { namespace extra
#else
#define LEGACY_HEAD
#endif
namespace legacy LEGACY_HEAD {
int m();
int s();
}
#ifdef ALT
}
#endif
";
    // 3. `#include "head.inc"` inside `namespace legacy ... {` head.
    let include_in_head = "\
namespace legacy
#include \"head.inc\"
{
int m();
int s();
}
#ifdef ALT
}
#endif
";
    // 4. `#ifdef` between `inline` and `namespace` in `inline namespace legacy {`.
    let inline_head_hazard = "\
inline
#ifdef ALT
namespace extra { inline
#endif
namespace legacy {
int m();
int s();
}
#ifdef ALT
}
#endif
";
    // 5. `#ifdef` between `a::` and `inline b` in nested `namespace a::inline b {`.
    let nested_ab_head_hazard = "\
namespace a::
#ifdef ALT
extra { namespace a::
#endif
inline b {
int m();
int s();
}
#ifdef ALT
}
#endif
";

    for src in
        [ifdef_in_head, macro_in_head, include_in_head, inline_head_hazard, nested_ab_head_hazard]
    {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-UALT"]);
            compile_with_clang(cc, dir.as_ref(), src, &["-DALT"]);
        }
    }

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            for &(label, src) in &[
                ("ifdef_in_head", ifdef_in_head),
                ("macro_in_head", macro_in_head),
                ("include_in_head", include_in_head),
                ("inline_head_hazard", inline_head_hazard),
            ] {
                with_front_end(dir.as_ref(), compat, &["-UALT"], src, scope, |u| {
                    let legacy = u.ns("legacy");
                    let got = u.at_in(before(src, "int s();"), legacy);
                    assert!(
                        matches!(got, Err(R::ConditionalArmChangesScope { .. })),
                        "{label} ({compat} {scope:?}): expected ConditionalArmChangesScope, got {got:?}"
                    );
                });
            }

            with_front_end(dir.as_ref(), compat, &["-UALT"], nested_ab_head_hazard, scope, |u| {
                let a = u.ns("a");
                let b = u.ns("b");
                let at_s = before(nested_ab_head_hazard, "int s();");
                assert!(
                    matches!(u.at_in(at_s, b), Err(R::ConditionalArmChangesScope { .. })),
                    "nested_ab_head outer=b ({compat} {scope:?}) must refuse"
                );
                assert!(
                    matches!(u.at_in(at_s, a), Err(R::ConditionalArmChangesScope { .. })),
                    "nested_ab_head outer=a ({compat} {scope:?}) must refuse"
                );
            });
        }
    }

    // 6. Macro-expanded `namespace` or `inline` keyword refuses with
    //    `OuterNotEnclosing` (while `placement_admissible` admits the site).
    for macro_kw_src in [
        "#define NS namespace\nNS legacy {\nint s();\n}\n",
        "#define INL inline\nINL namespace legacy {\nint s();\n}\n",
        "#define NS namespace\ninline NS legacy {\nint s();\n}\n",
    ] {
        with_structure(macro_kw_src, &[], |u| {
            let legacy = u.ns("legacy");
            let at_s = before(macro_kw_src, "int s();");
            assert_eq!(u.at(at_s).unwrap().opening, legacy);
            assert_eq!(u.at_in(at_s, legacy), Err(R::OuterNotEnclosing));
        });
    }
}
