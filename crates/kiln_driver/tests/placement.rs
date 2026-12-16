//! Namespace paste admissibility (spec/ast.md §4.3.1, WP-4046).
#![forbid(unsafe_code)]

mod scratch;
#[path = "placement/wp5277.rs"]
mod wp5277;
#[path = "placement/wp5301_includes.rs"]
mod wp5301_includes;
#[path = "placement/wp5309_r4.rs"]
mod wp5309_r4;
#[path = "placement/wp5311.rs"]
mod wp5311;
#[path = "placement/wp5312.rs"]
mod wp5312;
#[path = "placement/wp5315.rs"]
mod wp5315;
#[path = "placement/wp5332.rs"]
mod wp5332;
#[path = "placement/wp5333.rs"]
mod wp5333;
#[path = "placement/wp5350.rs"]
mod wp5350;
#[path = "placement/wp5352.rs"]
mod wp5352;
#[path = "placement/wp5354.rs"]
mod wp5354;
#[path = "placement/wp5362.rs"]
mod wp5362;
#[path = "placement/wp5364.rs"]
mod wp5364;
#[path = "placement/wp5371.rs"]
mod wp5371;
#[path = "placement/wp5376.rs"]
mod wp5376;

use std::collections::BTreeSet;
use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::{
    A5UnknownContributor, ArmLiveness, AssumedExternalMacros, AssumedObservedArms,
    ExternalMacroNeutrality, ExternalMacroUnknown, NonNeutralMacroReason, Placement,
    PlacementAssumptions, PlacementEvidence, PlacementHazardReport, PlacementHazardRule,
    PlacementOptions, PlacementReason as R, UnknownNeutralityReason, WaivedArmTarget,
    external_macro_neutrality, external_macro_neutrality_with_options, non_neutral_external_macros,
    placement_admissible, placement_admissible_in, placement_admissible_in_with_evidence,
    placement_admissible_in_with_options, placement_admissible_with_evidence,
    placement_admissible_with_options, placement_hazards, placement_hazards_in,
};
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
        let off = u32::try_from(at).unwrap();
        let res = placement_admissible(self.ast, self.sm, self.pp, file, off);
        let report =
            placement_hazards(self.ast, self.sm, self.pp, file, off, &PlacementOptions::off());
        assert_hazards_placement_equal("Unit::check", res, &report);
        res
    }

    fn check_in(&self, file: FileId, at: usize, outer: DeclId) -> Result<Placement, R> {
        let off = u32::try_from(at).unwrap();
        let res = placement_admissible_in(self.ast, self.sm, self.pp, file, off, outer);
        let report = placement_hazards_in(
            self.ast,
            self.sm,
            self.pp,
            file,
            off,
            outer,
            &PlacementOptions::off(),
        );
        assert_hazards_placement_equal("Unit::check_in", res, &report);
        res
    }

    fn at(&self, at: usize) -> Result<Placement, R> {
        self.check(self.main, at)
    }

    fn at_in(&self, at: usize, outer: DeclId) -> Result<Placement, R> {
        self.check_in(self.main, at, outer)
    }

    fn check_ev(&self, file: FileId, at: usize) -> Result<PlacementEvidence, R> {
        let off = u32::try_from(at).unwrap();
        let res = placement_admissible_with_evidence(self.ast, self.sm, self.pp, file, off);
        let opts = PlacementOptions::off();
        let report = placement_hazards(self.ast, self.sm, self.pp, file, off, &opts);
        assert_hazards_verdict_equal("Unit::check_ev", res.clone(), &report);
        res
    }

    fn check_in_ev(&self, file: FileId, at: usize, outer: DeclId) -> Result<PlacementEvidence, R> {
        let off = u32::try_from(at).unwrap();
        let res =
            placement_admissible_in_with_evidence(self.ast, self.sm, self.pp, file, off, outer);
        let opts = PlacementOptions::off();
        let report = placement_hazards_in(self.ast, self.sm, self.pp, file, off, outer, &opts);
        assert_hazards_verdict_equal("Unit::check_in_ev", res.clone(), &report);
        res
    }

    fn at_ev(&self, at: usize) -> Result<PlacementEvidence, R> {
        self.check_ev(self.main, at)
    }

    fn at_in_ev(&self, at: usize, outer: DeclId) -> Result<PlacementEvidence, R> {
        self.check_in_ev(self.main, at, outer)
    }

    fn hazards(&self, at: usize, options: &PlacementOptions) -> PlacementHazardReport {
        placement_hazards(
            self.ast,
            self.sm,
            self.pp,
            self.main,
            u32::try_from(at).unwrap(),
            options,
        )
    }

    fn hazards_in(
        &self,
        at: usize,
        outer: DeclId,
        options: &PlacementOptions,
    ) -> PlacementHazardReport {
        placement_hazards_in(
            self.ast,
            self.sm,
            self.pp,
            self.main,
            u32::try_from(at).unwrap(),
            outer,
            options,
        )
    }

    fn check_opts(
        &self,
        file: FileId,
        at: usize,
        options: &PlacementOptions,
    ) -> Result<PlacementEvidence, R> {
        let off = u32::try_from(at).unwrap();
        let res = placement_admissible_with_options(self.ast, self.sm, self.pp, file, off, options);
        let report = placement_hazards(self.ast, self.sm, self.pp, file, off, options);
        assert_hazards_verdict_equal("Unit::check_opts", res.clone(), &report);
        res
    }

    fn check_in_opts(
        &self,
        file: FileId,
        at: usize,
        outer: DeclId,
        options: &PlacementOptions,
    ) -> Result<PlacementEvidence, R> {
        let off = u32::try_from(at).unwrap();
        let res = placement_admissible_in_with_options(
            self.ast, self.sm, self.pp, file, off, outer, options,
        );
        let report = placement_hazards_in(self.ast, self.sm, self.pp, file, off, outer, options);
        assert_hazards_verdict_equal("Unit::check_in_opts", res.clone(), &report);
        res
    }

    fn at_opts(&self, at: usize, options: &PlacementOptions) -> Result<PlacementEvidence, R> {
        self.check_opts(self.main, at, options)
    }

    fn at_in_opts(
        &self,
        at: usize,
        outer: DeclId,
        options: &PlacementOptions,
    ) -> Result<PlacementEvidence, R> {
        self.check_in_opts(self.main, at, outer, options)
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
            // Without -DALT: before chain and inside its own live `#ifndef ALT`
            // arm certify `legacy` (in every configuration where `keep2()` is
            // live, `#else` is not live); after the first `#endif` refuses with
            // `ConditionalArmChangesScope`.
            with_front_end(dir.as_ref(), compat, &["-UALT"], repro, scope, |u| {
                let base = u.sm.loc(u.main, 0);
                let end = base.with_offset(repro.len() as u32);
                let chain1 =
                    u.pp.conds()
                        .iter()
                        .enumerate()
                        .find(|(_, c)| c.kind().is_opener() && base <= c.hash && c.hash < end)
                        .map(|(i, _)| kiln_pp::CondIx::from_index(i))
                        .unwrap();
                let else1 = u.pp.cond(chain1).next().unwrap();

                let p_before = u.at(after(repro, "void keep1();")).unwrap();
                assert_eq!(u.name(Some(p_before.opening)), Some("legacy"));
                let p_at_hash = u.at(before(repro, "#ifndef ALT")).unwrap();
                assert_eq!(u.name(Some(p_at_hash.opening)), Some("legacy"));
                let p_inside_live = u.at(after(repro, "void keep2();")).unwrap();
                assert_eq!(u.name(Some(p_inside_live.opening)), Some("legacy"));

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
                let end = base.with_offset(repro.len() as u32);
                let chain1 =
                    u.pp.conds()
                        .iter()
                        .enumerate()
                        .find(|(_, c)| c.kind().is_opener() && base <= c.hash && c.hash < end)
                        .map(|(i, _)| kiln_pp::CondIx::from_index(i))
                        .unwrap();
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
            "has_include_missing_macro_include",
            "#if __has_include(\"missing_hdr.h\")\n#include MISSING_HDR\n#endif\nnamespace legacy {\nvoid after();\n}\n",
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

/// WP-5224: `placement_admissible_in` floors step 7 at the start of R4's gap
/// `G(outer)` before `outer`'s declaration (checking R1–R3 from that floor to
/// the position and R4 on `G(outer)` inwards). Verified at compat 19 and 22,
/// in `Structure` and `Full` scopes, and cross-checked with `clang++-19` and
/// `clang++-22`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5224_placement_admissible_in_repro_and_chains() {
    #[derive(Clone, Copy)]
    enum TuExpect {
        Same,
        ArmChangesScope,
        ConditionalEntry,
    }
    let dir = scratch::scratch("wp5224-placement-chains");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    // 1. Unread `#include` prologue above `namespace legacy {`:
    //    - directly in `G(legacy)` (no physical preceding sibling in the same
    //      file separating `#endif` from `namespace legacy {`, including when
    //      only an `#include` sits between them — because in another
    //      configuration the unread file could `#include` that header first so
    //      it is skipped by `#pragma once` / guard and still inject a head
    //      prefix such as `export` onto `legacy`): refuses even under
    //      `outer = legacy`;
    //    - separated by a physical preceding sibling declaration in the same
    //      file (`int before_legacy();`): `G(legacy)` starts after `#endif`,
    //      so `outer = legacy` certifies while `outer = ast.tu` refuses.
    std::fs::write(dir.join("clean_base.h"), "#pragma once\nint from_clean_base();\n").unwrap();
    let bare_repro = "\
#if __has_include(\"missing.h\")
#include MISSING_HDR
#endif
namespace legacy {
int m();
int s();
}
";
    let bare_guarded_repro = "\
#ifndef GUARD_H
#define GUARD_H
#if __has_include(\"missing.h\")
#include MISSING_HDR
#endif
namespace legacy {
int m();
int s();
}
#endif
";
    let sep_include_repro = "\
#if __has_include(\"missing.h\")
#include MISSING_HDR
#endif
#include \"clean_base.h\"
namespace legacy {
int m();
int s();
}
";
    let sep_repro = "\
#if __has_include(\"missing.h\")
#include MISSING_HDR
#endif
int before_legacy();
namespace legacy {
int m();
int s();
}
";
    let sep_guarded_repro = "\
#ifndef GUARD_H
#define GUARD_H
#if __has_include(\"missing.h\")
#include MISSING_HDR
#endif
int before_legacy();
namespace legacy {
int m();
int s();
}
#endif
";
    for src in [bare_repro, bare_guarded_repro, sep_include_repro, sep_repro, sep_guarded_repro] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &[]);
        }
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            for src in [bare_repro, bare_guarded_repro, sep_include_repro] {
                with_front_end(dir.as_ref(), compat, &[], src, scope, |u| {
                    let legacy = u.ns("legacy");
                    let at_s = before(src, "int s();");
                    assert!(matches!(
                        u.at_in(at_s, legacy),
                        Err(R::ConditionalArmChangesScope { .. })
                    ));
                    assert!(matches!(u.at(at_s), Err(R::ConditionalArmChangesScope { .. })));
                    assert_eq!(u.at_in(at_s, u.ast.tu), u.at(at_s));
                });
            }
            for src in [sep_repro, sep_guarded_repro] {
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
            "namespace legacy {\n#if __has_include(\"missing.h\")\n#include MISSING_HDR\n#endif\nint s();\n}\n",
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
    //    (d) `extern "C" {` directly inside `G(legacy)` (no preceding sibling).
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
    let extern_c_in_gap = "\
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
    for &(label, src) in &[
        ("live_opens_outer", live_opens_outer),
        ("extern_c_crossing", extern_c_crossing),
        ("extern_c_closes_inside", extern_c_closes_inside),
        ("extern_c_in_gap", extern_c_in_gap),
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-UALT"]);
            compile_with_clang(cc, dir.as_ref(), src, &["-DALT"]);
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

    // 4. Chains still open at `at` (whose `#else` is never taken in any
    //    configuration where `at` is live), and `extern "C" {` wrapping a
    //    preceding sibling plus `namespace legacy { ... }`:
    //    all certify under `outer = legacy`.
    let open_at_pos_unknown = "\
#ifndef ALT
namespace legacy {
int m();
int s();
}
#else
#include MISSING_HDR
#endif
";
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
int before_legacy();
namespace legacy {
int m();
int s();
}
#ifdef ALT
}
#endif
";
    for &(label, src, both_configs, tu_expect) in &[
        ("open_at_pos_unknown", open_at_pos_unknown, false, TuExpect::ConditionalEntry),
        ("open_at_pos_neutral", open_at_pos_neutral, true, TuExpect::Same),
        ("extern_c_wraps_whole", extern_c_wraps_whole, true, TuExpect::ArmChangesScope),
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
                let at_s = before(src, "int s();");
                let p = u.at_in(at_s, legacy).unwrap_or_else(|e| {
                    panic!("{label} ({compat}) outer=legacy should certify: {e:?}")
                });
                assert_eq!(p.opening, legacy);
                match tu_expect {
                    TuExpect::Same => assert_eq!(u.at(at_s), Ok(p)),
                    TuExpect::ArmChangesScope => {
                        assert!(matches!(u.at(at_s), Err(R::ConditionalArmChangesScope { .. })));
                    }
                    TuExpect::ConditionalEntry => {
                        assert!(matches!(u.at(at_s), Err(R::ConditionalEntry { .. })));
                    }
                }
            });
        }
    }

    // 5. Witness order: an earlier ordinary hazard before a later unterminated
    //    conditional reports the earlier hazard identically under
    //    `placement_admissible` and `placement_admissible_in(..., ast.tu)`.
    let early_before_unterm = "\
#ifdef ALT
namespace shifted {
#endif
#ifndef UNTERM
namespace legacy {
int m();
int s();
}
";
    let sm = SourceManager::new();
    let interner = Arc::new(Interner::new());
    let f = sm.add_virtual("early_unterm.cpp", early_before_unterm.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut po = PpOptions::new(Std::Cxx20);
    po.pp_record = true;
    po.pp_record_scope = PpRecordScope::Structure;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, po);
    pp.enter_main_file(f);
    let parse_opts = ParseOptions { std: Std::Cxx20, decl_extents: true, ..Default::default() };
    let (tu, pp) = kiln_parse::parse_preprocessed(
        pp,
        Arc::clone(&interner),
        &engine,
        Target::for_arch(Arch::X86_64),
        &parse_opts,
        ConstexprLimits::default(),
    );
    let rec = pp.record().unwrap();
    let at_s = u32::try_from(before(early_before_unterm, "int s();")).unwrap();
    let expected = Err(R::ConditionalArmChangesScope {
        chain: kiln_pp::CondIx::from_index(0),
        arm: kiln_pp::CondIx::from_index(0),
    });
    assert_eq!(placement_admissible(&tu.ast, &sm, rec, f, at_s), expected);
    assert_eq!(placement_admissible_in(&tu.ast, &sm, rec, f, at_s, tu.ast.tu), expected);
    assert!(
        placement_admissible_with_options(&tu.ast, &sm, rec, f, at_s, &PlacementOptions::with_a6())
            .is_err()
    );
}

/// WP-5224: scope of narrowing for live hazardous macro expansions (`BEGIN_V`),
/// included files (`open.inc`), and includer-chain conditionals — hazards
/// strictly before R4's gap `G(outer)` (or in an includer above `outer`'s
/// file) drop out, while hazards in `G(outer)` or between `outer`'s `{` and
/// `at` remain refused. Verified at compat 19 and 22, `Structure` and `Full`,
/// and cross-checked with `clang++-19` and `clang++-22`.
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

    // 1. Live hazardous `BEGIN_V` macro:
    //    - strictly before an earlier sibling (`G(legacy)` starts after
    //      `int before_legacy();`): admissible under `outer = legacy`, refused
    //      under `outer = ast.tu`;
    //    - directly in `G(legacy)` (no intervening sibling): refuses even
    //      under `outer = legacy` (R4 H3 + R2).
    let macro_before_outer = "\
#include \"macros.h\"
BEGIN_V
int before_legacy();
namespace legacy {
int m();
int s();
}
END_V
";
    let macro_in_gap_before_outer = "\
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
    // 3. Non-neutral `#include "open.inc"`:
    //    - strictly before an earlier sibling: admissible under `outer = legacy`,
    //      refused under `outer = ast.tu`;
    //    - directly in `G(legacy)` (no intervening sibling): refuses even
    //      under `outer = legacy` (R3 + R4).
    let include_before_outer = "\
#include \"open.inc\"
int before_legacy();
namespace legacy {
int m();
int s();
}
#include \"close.inc\"
";
    let include_in_gap_before_outer = "\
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
        macro_in_gap_before_outer,
        macro_inside_outer,
        include_before_outer,
        include_in_gap_before_outer,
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

            with_front_end(
                dir.as_ref(),
                compat,
                &["-UALT"],
                macro_in_gap_before_outer,
                scope,
                |u| {
                    let legacy = u.ns("legacy");
                    let at_s = before(macro_in_gap_before_outer, "int s();");
                    assert!(
                        matches!(u.at_in(at_s, legacy), Err(R::ConditionalArmChangesScope { .. })),
                        "{compat} {scope:?}: unstable BEGIN_V directly in G(legacy) must refuse"
                    );
                },
            );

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

            with_front_end(
                dir.as_ref(),
                compat,
                &["-UALT"],
                include_in_gap_before_outer,
                scope,
                |u| {
                    let legacy = u.ns("legacy");
                    let at_s = before(include_in_gap_before_outer, "int s();");
                    assert!(
                        matches!(u.at_in(at_s, legacy), Err(R::ConditionalArmChangesScope { .. })),
                        "{compat} {scope:?}: open.inc directly in G(legacy) must refuse"
                    );
                },
            );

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

    // 1. Nested namespace:
    //    - chain inside `a` separated from `b` by a sibling `int in_a();`:
    //      skipped for `outer = b` (`G(b)` starts after `int in_a();`),
    //      checked for `outer = a`;
    //    - chain above `namespace a {`: `G(b)` starts at `a`'s `{` (no sibling
    //      needed inside `a`), so `outer = b` certifies while `outer = a`
    //      refuses!
    let nested = "\
namespace a {
#if __has_include(\"missing.h\")
#include MISSING_HDR
#endif
int in_a();
namespace b {
int m();
int s();
}
}
";
    let nested_above_a = "\
#if __has_include(\"missing.h\")
#include MISSING_HDR
#endif
namespace a {
namespace b {
int m();
int s();
}
}
";
    // 2. Inline namespace as `outer`.
    let inline_ns = "\
#if __has_include(\"missing.h\")
#include MISSING_HDR
#endif
int before_v1();
inline namespace v1 {
int m();
int s();
}
";
    // 3. C++20 nested `namespace a::inline b {` (both `a` and `b` share `{`).
    let nested_def = "\
#if __has_include(\"missing.h\")
#include MISSING_HDR
#endif
int before_ab();
namespace a::inline b {
int m();
int s();
}
";
    // 4. Non-neutral chain inside `namespace a::b {` refuses for both `a` and `b`.
    let nested_def_inside = "\
namespace a::b {
#if __has_include(\"missing.h\")
#include MISSING_HDR
#endif
int s();
}
";
    for src in [nested, nested_above_a, inline_ns, nested_def, nested_def_inside] {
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

        with_front_end(dir.as_ref(), compat, &[], nested_above_a, PpRecordScope::Structure, |u| {
            let a = u.ns("a");
            let b = u.ns("b");
            let at_s = before(nested_above_a, "int s();");
            assert_eq!(u.at_in(at_s, b).unwrap().opening, b);
            assert!(matches!(u.at_in(at_s, a), Err(R::ConditionalArmChangesScope { .. })));
            assert!(matches!(u.at_in(at_s, u.ast.tu), Err(R::ConditionalArmChangesScope { .. })));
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
    //    an unread `#include` prologue before an earlier header sibling.
    let hdr = "\
#if __has_include(\"missing.h\")
#include MISSING_HDR
#endif
int before_hdr_ns();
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
void before_consumer();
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
/// with `ConditionalArmChangesScope`, and macro-expanded head keywords or
/// component names must refuse with `OuterNotEnclosing`. Verified at compat 19
/// and 22, in `Structure` and `Full` scopes, and cross-checked with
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

    // 6. Macro-expanded `namespace` / `inline` keywords or component names
    //    refuse with `OuterNotEnclosing` (while `placement_admissible` admits
    //    the site).
    for (macro_head_src, target_ns) in [
        ("#define NS namespace\nNS legacy {\nint s();\n}\n", "legacy"),
        ("#define INL inline\nINL namespace legacy {\nint s();\n}\n", "legacy"),
        ("#define NS namespace\ninline NS legacy {\nint s();\n}\n", "legacy"),
        ("#define NS_NAME legacy\nnamespace NS_NAME {\nint s();\n}\n", "legacy"),
        ("#define MID b\nnamespace a::MID::c {\nint s();\n}\n", "c"),
    ] {
        with_structure(macro_head_src, &[], |u| {
            let ns = u.ns(target_ns);
            let at_s = before(macro_head_src, "int s();");
            assert_eq!(u.at(at_s).unwrap().opening, ns);
            assert_eq!(u.at_in(at_s, ns), Err(R::OuterNotEnclosing));
        });
    }
}

/// WP-5224: R4 gap-floor enforcement on `G(outer)` (unstable prefix macros,
/// skipped braceless `extern "C"` / `extern "C++"` / `export` arms,
/// `struct`-vs-`namespace` heads, non-boundary `#include` prefixes, nested
/// `namespace a::inline b {`, and command-line `-D` macros). Verified at compat
/// 19 and 22, in `Structure` and `Full` scopes, and cross-checked with
/// `clang++-19` and `clang++-22`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5224_placement_admissible_in_outer_gap_r4_prefixes() {
    let dir = scratch::scratch("wp5224-placement-outer-gap-r4");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    std::fs::write(dir.join("prefix_extern_c.inc"), "#ifdef ALT\nextern \"C\"\n#endif\n").unwrap();

    // 1. Unstable prefix macro `PFX` = `extern "C"` directly before `namespace legacy {`
    //    (both without and with an earlier `int before_decl();`).
    let pfx_no_prev = "\
#ifdef ALT
#define PFX extern \"C\"
#else
#define PFX
#endif
PFX namespace legacy {
int m();
int s();
}
";
    let pfx_with_prev = "\
int before_decl();
#ifdef ALT
#define PFX extern \"C\"
#else
#define PFX
#endif
PFX namespace legacy {
int m();
int s();
}
";
    // 2. Skipped braceless `extern "C"` and `extern "C++"` before `namespace legacy {`.
    let skipped_ext_c = "\
#ifdef ALT
extern \"C\"
#endif
namespace legacy {
int m();
int s();
}
";
    let skipped_ext_cpp = "\
int before_decl();
#ifdef ALT
extern \"C++\"
#endif
namespace legacy {
int m();
int s();
}
";
    // 3. Conditional splitting `extern "C"` and `struct`-vs-`namespace` before `legacy {`.
    let ext_c_split_cond = "\
extern \"C\"
#ifdef ALT
int x();
#endif
namespace legacy {
int m();
int s();
}
";
    let struct_or_ns = "\
#ifdef ALT
struct
#else
namespace
#endif
legacy {
int m();
int s();
}
#ifdef ALT
;
#endif
";
    // 4. Included header ending without a declaration boundary (`extern "C"`).
    let inc_prefix_ext_c = "\
#include \"prefix_extern_c.inc\"
namespace legacy {
int m();
int s();
}
";

    for &(label, src, check_dalt) in &[
        ("pfx_no_prev", pfx_no_prev, true),
        ("pfx_with_prev", pfx_with_prev, true),
        ("skipped_ext_c", skipped_ext_c, true),
        ("skipped_ext_cpp", skipped_ext_cpp, true),
        ("ext_c_split_cond", ext_c_split_cond, true),
        ("struct_or_ns", struct_or_ns, false),
        ("inc_prefix_ext_c", inc_prefix_ext_c, true),
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-UALT"]);
            compile_with_clang(cc, dir.as_ref(), src, &["-DALT"]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &["-UALT"], src, scope, |u| {
                    let legacy = u.ns("legacy");
                    let got = u.at_in(before(src, "int s();"), legacy);
                    assert!(
                        got.is_err(),
                        "{label} -UALT ({compat} {scope:?}): expected refusal, got {got:?}"
                    );
                });
                if check_dalt {
                    with_front_end(dir.as_ref(), compat, &["-DALT"], src, scope, |u| {
                        let legacy = u.ns("legacy");
                        let got = u.at_in(before(src, "int s();"), legacy);
                        assert!(
                            got.is_err(),
                            "{label} -DALT ({compat} {scope:?}): expected refusal, got {got:?}"
                        );
                    });
                }
            }
        }
    }

    // 5. Module interface (`export module m;`):
    //    - skipped `export` and conditional `PFX = export` refuse under `outer = legacy`;
    //    - bare `#if __has_include("missing.h")` directly before `namespace legacy {`
    //      refuses (unread file in `G(legacy)` could inject `export`);
    //    - separated by a preceding declaration (`int before_legacy();`),
    //      `outer = legacy` certifies while `outer = TU` refuses.
    let skipped_export = "\
export module m;
#ifdef ALT
export
#endif
namespace legacy {
int m();
int s();
}
";
    let pfx_export = "\
export module m;
#ifdef ALT
#define PFX export
#else
#define PFX
#endif
PFX namespace legacy {
int m();
int s();
}
";
    let mod_bare_prologue = "\
export module m;
#if __has_include(\"missing.h\")
#include MISSING_HDR
#endif
namespace legacy {
int m();
int s();
}
";
    let mod_sep_prologue = "\
export module m;
#if __has_include(\"missing.h\")
#include MISSING_HDR
#endif
int before_legacy();
namespace legacy {
int m();
int s();
}
";
    for src in [skipped_export, pfx_export] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-x", "c++-module", "-UALT"]);
            compile_with_clang(cc, dir.as_ref(), src, &["-x", "c++-module", "-DALT"]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                for flag in ["-UALT", "-DALT"] {
                    with_front_end(
                        dir.as_ref(),
                        compat,
                        &["-x", "c++-module", flag],
                        src,
                        scope,
                        |u| {
                            let legacy = u.ns("legacy");
                            let got = u.at_in(before(src, "int s();"), legacy);
                            assert!(
                                got.is_err(),
                                "module prefix {flag} ({compat} {scope:?}) must refuse, got {got:?}"
                            );
                        },
                    );
                }
            }
        }
    }
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), mod_bare_prologue, &["-x", "c++-module"]);
        compile_with_clang(cc, dir.as_ref(), mod_sep_prologue, &["-x", "c++-module"]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-x", "c++-module"],
                mod_bare_prologue,
                scope,
                |u| {
                    let legacy = u.ns("legacy");
                    let at_s = before(mod_bare_prologue, "int s();");
                    assert!(matches!(
                        u.at_in(at_s, legacy),
                        Err(R::ConditionalArmChangesScope { .. })
                    ));
                },
            );
            with_front_end(
                dir.as_ref(),
                compat,
                &["-x", "c++-module"],
                mod_sep_prologue,
                scope,
                |u| {
                    let legacy = u.ns("legacy");
                    let at_s = before(mod_sep_prologue, "int s();");
                    assert_eq!(u.at_in(at_s, legacy).unwrap().opening, legacy);
                    assert!(matches!(u.at(at_s), Err(R::ConditionalArmChangesScope { .. })));
                },
            );
        }
    }

    // 6. Nested `namespace a::inline b {` checks `G(first_decl)` for both `a` and `b`.
    let nested_ab_pfx = "\
#ifdef ALT
#define PFX extern \"C\"
#else
#define PFX
#endif
PFX namespace a::inline b {
int m();
int s();
}
";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), nested_ab_pfx, &["-UALT"]);
        compile_with_clang(cc, dir.as_ref(), nested_ab_pfx, &["-DALT"]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &["-UALT"], nested_ab_pfx, scope, |u| {
                let a = u.ns("a");
                let b = u.ns("b");
                let at_s = before(nested_ab_pfx, "int s();");
                assert!(matches!(u.at_in(at_s, b), Err(R::ConditionalArmChangesScope { .. })));
                assert!(matches!(u.at_in(at_s, a), Err(R::ConditionalArmChangesScope { .. })));
            });
        }
    }

    // 7. Command-line `-D` macros:
    //    - empty `-DPFX=` in `G(legacy)` refuses under H3 (`UnknownText`) even
    //      for `outer = legacy` (could be `-DPFX=extern "C"` in another config);
    //    - hot `-DBEGIN_V=namespace shifted {` strictly before an earlier
    //      sibling declaration certifies under `outer = legacy` (shifts
    //      `legacy` and its halves alike) while refusing under `outer = TU`.
    let cli_pfx_in_gap = "\
PFX namespace legacy {
int m();
int s();
}
";
    let cli_hot_before_sib = "\
BEGIN_V
int before_legacy();
namespace legacy {
int m();
int s();
}
END_V
";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), cli_pfx_in_gap, &["-DPFX="]);
        compile_with_clang(cc, dir.as_ref(), cli_pfx_in_gap, &["-DPFX=extern \"C\""]);
        compile_with_clang(
            cc,
            dir.as_ref(),
            cli_hot_before_sib,
            &["-DBEGIN_V=namespace shifted {", "-DEND_V=}"],
        );
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &["-DPFX="], cli_pfx_in_gap, scope, |u| {
                let legacy = u.ns("legacy");
                let at_s = before(cli_pfx_in_gap, "int s();");
                assert_eq!(u.at_in(at_s, legacy), Err(R::UnknownText));
                assert_eq!(u.at(at_s), Err(R::UnknownText));
            });
            with_front_end(
                dir.as_ref(),
                compat,
                &["-DBEGIN_V=namespace shifted {", "-DEND_V=}"],
                cli_hot_before_sib,
                scope,
                |u| {
                    let legacy = u.ns("legacy");
                    let at_s = before(cli_hot_before_sib, "int s();");
                    assert_eq!(u.at_in(at_s, legacy).unwrap().opening, legacy);
                    assert_eq!(u.at(at_s), Err(R::UnknownText));
                },
            );
        }
    }
}

/// WP-5217: query-time configuration-scope analysis covering `push_macro` /
/// `pop_macro` / `_Pragma`, late-defined scope macros, `$` in macro names,
/// braceless `extern "C"` / `extern "C++"` / `export` / macro prefixes,
/// unbalanced macro arguments, `##`-pasted scope macros, directives inside or
/// splitting namespace/linkage heads, skipped and macro-form `#include`,
/// `-D` scope macros, and positive certifying controls.
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_query_time_hazards_and_positives() {
    let dir = scratch::scratch("wp5217-config-scope");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    std::fs::write(dir.join("opener_skip.inc"), "namespace shifted {\n").unwrap();
    std::fs::write(dir.join("closer_skip.inc"), "}\n").unwrap();
    std::fs::write(dir.join("hdr_a.h"), "void a();\n").unwrap();
    std::fs::write(dir.join("hdr_b.h"), "namespace shifted {\n").unwrap();
    std::fs::write(
        dir.join("stable_guard.h"),
        "#ifndef STABLE_GUARD_H\n#define STABLE_GUARD_H\nvoid guarded_fn();\n#endif\n",
    )
    .unwrap();
    std::fs::write(dir.join("stable_once.h"), "#pragma once\nvoid once_fn();\n").unwrap();

    // Helper: cross-check with clang 19/22 and run kiln at compat 19/22 in both
    // Structure and Full scopes, verifying a certifying position before the
    // hazard (when provided) and refusal at the target position.
    let assert_refuses = |label: &str,
                          src: &str,
                          flag_sets: &[&[&str]],
                          before_ok: Option<(&str, Option<&str>)>,
                          refuse_target: &str| {
        for &flags in flag_sets {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), src, flags);
            }
            for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                    with_front_end(dir.as_ref(), compat, flags, src, scope, |u| {
                        if let Some((anchor, expected_ns)) = before_ok {
                            let p = u.at(after(src, anchor)).unwrap_or_else(|e| {
                                panic!(
                                    "{label} {flags:?} {compat} {scope:?}: position after \
                                     `{anchor}` should certify, got {e:?}"
                                )
                            });
                            assert_eq!(
                                u.name(Some(p.opening)),
                                expected_ns,
                                "{label} {flags:?} {compat} {scope:?} before-hazard opening"
                            );
                        }
                        let got = u.at(before(src, refuse_target));
                        assert!(
                            got.is_err(),
                            "{label} {flags:?} {compat} {scope:?}: position before \
                             `{refuse_target}` must refuse, got {got:?}"
                        );
                    });
                }
            }
        }
    };

    // 1. `#pragma pop_macro`, `_Pragma("pop_macro(...)")`, and `_Pragma` inside
    //    a live macro used only in the unread arm.
    let pop_macro_src = "\
#define BEGIN_V namespace v1 {
#define END_V }
#pragma push_macro(\"BEGIN_V\")
#pragma push_macro(\"END_V\")
#undef BEGIN_V
#undef END_V
#define BEGIN_V namespace v2 {
#define END_V }
#ifdef ALT
#pragma pop_macro(\"BEGIN_V\")
#pragma pop_macro(\"END_V\")
#endif
namespace legacy {
  void keep1();
  BEGIN_V
  void other();
  END_V
}
";
    assert_refuses(
        "pragma_pop_macro",
        pop_macro_src,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let u_pragma_pop_src = "\
#define BEGIN_V namespace v1 {
#define END_V }
#pragma push_macro(\"BEGIN_V\")
#pragma push_macro(\"END_V\")
#undef BEGIN_V
#undef END_V
#define BEGIN_V namespace v2 {
#define END_V }
#ifdef ALT
_Pragma(\"pop_macro(\\\"BEGIN_V\\\")\")
_Pragma(\"pop_macro(\\\"END_V\\\")\")
#endif
namespace legacy {
  void keep1();
  BEGIN_V
  void other();
  END_V
}
";
    assert_refuses(
        "u_pragma_pop_macro",
        u_pragma_pop_src,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let macro_u_pragma_pop_src = "\
#define DO_POP _Pragma(\"pop_macro(\\\"BEGIN_V\\\")\") _Pragma(\"pop_macro(\\\"END_V\\\")\")
#define BEGIN_V namespace v1 {
#define END_V }
#pragma push_macro(\"BEGIN_V\")
#pragma push_macro(\"END_V\")
#undef BEGIN_V
#undef END_V
#define BEGIN_V namespace v2 {
#define END_V }
#ifdef ALT
DO_POP
#endif
namespace legacy {
  void keep1();
  BEGIN_V
  void other();
  END_V
}
";
    assert_refuses(
        "macro_u_pragma_pop",
        macro_u_pragma_pop_src,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 2. Later-defined scope macro (both indirect live chain and skipped arm
    //    referencing a macro defined later in the file).
    let late_indirect_src = "\
#define OUTER_OPEN INNER_OPEN
#define OUTER_CLOSE INNER_CLOSE
#ifdef ALT
#define INNER_OPEN namespace shifted {
#define INNER_CLOSE }
#else
#define INNER_OPEN
#define INNER_CLOSE
#endif
namespace legacy {
  void keep1();
  OUTER_OPEN
  void other();
  OUTER_CLOSE
}
";
    assert_refuses(
        "late_indirect_macro",
        late_indirect_src,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let late_skipped_src = "\
namespace legacy {
  void keep1();
#if 0
  LATE_OPEN
#endif
  void other();
}
#define LATE_OPEN namespace late_ns {
";
    assert_refuses(
        "late_skipped_macro",
        late_skipped_src,
        &[&[]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 3. `$` in macro identifiers (both live expansion and skipped arm).
    let dollar_live_src = "\
#ifdef ALT
#define B$V namespace shifted {
#define E$V }
#else
#define B$V
#define E$V
#endif
namespace legacy {
  void keep1();
  B$V
  void other();
  E$V
}
";
    assert_refuses(
        "dollar_live_macro",
        dollar_live_src,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let dollar_skip_src = "\
#define B$V namespace shifted {
#define E$V }
namespace legacy {
  void keep1();
#ifdef ALT
  B$V
#endif
  void other();
#ifdef ALT
  E$V
#endif
}
";
    assert_refuses(
        "dollar_skip_macro",
        dollar_skip_src,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 4. Braceless `extern "C"`, `extern "C++"`, `export` (module interface),
    //    conditional prefix macro `PFX`, and paste-point variants.
    let braceless_ext_c = "\
namespace legacy {
  void keep1();
#ifdef ALT
  extern \"C\"
#endif
  void other();
}
";
    assert_refuses(
        "braceless_extern_c",
        braceless_ext_c,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let braceless_ext_cpp = "\
namespace legacy {
  void keep1();
#ifdef ALT
  extern \"C++\"
#endif
  void other();
}
";
    assert_refuses(
        "braceless_extern_cpp",
        braceless_ext_cpp,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let braceless_export = "\
export module m;
void before_ns();
#ifdef ALT
export
#endif
namespace legacy {
  void target();
}
";
    assert_refuses(
        "braceless_export_ns",
        braceless_export,
        &[&["-x", "c++-module", "-UALT"], &["-x", "c++-module", "-DALT"]],
        None,
        "void target();",
    );

    let pfx_ext_c = "\
#ifdef ALT
#define PFX extern \"C\"
#else
#define PFX
#endif
namespace legacy {
  void keep1();
  PFX
  void other();
}
";
    assert_refuses(
        "pfx_extern_c_paste_point",
        pfx_ext_c,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let pfx_export = "\
export module m;
#ifdef ALT
#define PFX export
#else
#define PFX
#endif
PFX
namespace legacy {
  void target();
}
";
    assert_refuses(
        "pfx_export_ns",
        pfx_export,
        &[&["-x", "c++-module", "-UALT"], &["-x", "c++-module", "-DALT"]],
        None,
        "void target();",
    );

    // 5. Macro argument carrying unbalanced braces (`W(} namespace shifted {)`).
    let unbal_arg_src = "\
#ifdef ALT
#define W(x) x
#else
#define W(x)
#endif
namespace legacy {
  void keep1();
  W(} namespace shifted {)
  void other();
}
";
    assert_refuses(
        "unbalanced_macro_arg",
        unbal_arg_src,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 6. Token-pasted scope macro (`CAT(BEGIN_, VER)` with conditional `VER`,
    //    and `CAT(BEGIN_, 1)` with conditional `BEGIN_1` via live paste set).
    let cat_ver_src = "\
#define CAT2(a, b) a##b
#define CAT(a, b) CAT2(a, b)
#define BEGIN_1 namespace v1 {
#define END_1 }
#define BEGIN_2 namespace v2 {
#define END_2 }
#ifdef ALT
#define VER 2
#else
#define VER 1
#endif
namespace legacy {
  void keep1();
  CAT(BEGIN_, VER)
  void other();
  CAT(END_, VER)
}
";
    assert_refuses(
        "pasted_scope_macro_cond_ver",
        cat_ver_src,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let cat_pasted_cond_src = "\
#define CAT2(a, b) a##b
#define CAT(a, b) CAT2(a, b)
#ifdef ALT
#define BEGIN_1 namespace v2 {
#define END_1 }
#else
#define BEGIN_1
#define END_1
#endif
namespace legacy {
  void keep1();
  CAT(BEGIN_, 1)
  void other();
  CAT(END_, 1)
}
";
    assert_refuses(
        "pasted_scope_macro_live_set",
        cat_pasted_cond_src,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 7. Conditional splitting a braceless linkage or export prefix.
    let cond_after_ext_c = "\
void keep1();
extern \"C\"
#ifdef ALT
int x();
#endif
void other();
";
    assert_refuses(
        "cond_after_extern_c",
        cond_after_ext_c,
        &[&["-UALT"], &["-DALT"]],
        None,
        "void other();",
    );
    // Position before `keep1()` certifies at TU scope under both `-UALT` and `-DALT`.
    for flags in [&["-UALT"][..], &["-DALT"][..]] {
        with_front_end(
            dir.as_ref(),
            "-fclang-compat=22",
            flags,
            cond_after_ext_c,
            PpRecordScope::Structure,
            |u| {
                let p = u.at(before(cond_after_ext_c, "void keep1();")).unwrap();
                assert_eq!(p.opening, u.ast.tu);
            },
        );
    }

    let cond_after_export = "\
export module m;
export
#ifdef ALT
int x();
#endif
namespace legacy {
  void target();
}
";
    assert_refuses(
        "cond_after_export",
        cond_after_export,
        &[&["-x", "c++-module", "-UALT"], &["-x", "c++-module", "-DALT"]],
        None,
        "void target();",
    );

    // 8. Conditional choosing `struct` vs `namespace` before `legacy {`.
    let struct_or_ns = "\
void keep1();
#ifdef ALT
struct
#else
namespace
#endif
legacy {
  void target();
}
#ifdef ALT
;
#endif
";
    assert_refuses("struct_or_namespace_head", struct_or_ns, &[&["-UALT"]], None, "void target();");
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), struct_or_ns, &["-DALT"]);
    }

    // 9. Skipped `#include` of an opener file.
    let skip_inc_src = "\
namespace legacy {
  void keep1();
#ifdef ALT
#include \"opener_skip.inc\"
#endif
  void other();
#ifdef ALT
#include \"closer_skip.inc\"
#endif
}
";
    assert_refuses(
        "skipped_include_opener",
        skip_inc_src,
        &[&["-UALT"], &["-DALT"]],
        None,
        "void other();",
    );

    // 10. Macro-form `#include CFG_HDR` where `CFG_HDR` is conditional.
    let macro_inc_src = "\
#ifdef ALT
#define CFG_HDR \"hdr_b.h\"
#else
#define CFG_HDR \"hdr_a.h\"
#endif
namespace legacy {
  void keep1();
#include CFG_HDR
  void other();
#ifdef ALT
}
#endif
}
";
    assert_refuses(
        "macro_form_include",
        macro_inc_src,
        &[&["-UALT"], &["-DALT"]],
        None,
        "void other();",
    );

    // 11. Command-line `-DBEGIN_V=...` scope macro used in the window.
    let cmdline_src = "\
namespace legacy {
  void keep1();
  BEGIN_V
  void other();
  END_V
}
";
    assert_refuses(
        "cmdline_scope_macro",
        cmdline_src,
        &[&["-DBEGIN_V=namespace shifted {", "-DEND_V=}"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 12. Positive certifying controls:
    //     - unrelated `push_macro`/`pop_macro` beside a stable scope macro,
    //     - include-guarded header, `#pragma once` header,
    //     - cold config macros,
    //     - stable unconditional scope macro.
    let positive_cases: &[(&str, &str, &[&str], &str)] = &[
        (
            "unrelated_push_pop_beside_stable_scope",
            "\
#define OTHER 1
#pragma push_macro(\"OTHER\")
#undef OTHER
#define OTHER 2
#pragma pop_macro(\"OTHER\")
#define BEGIN_V namespace v1 {
#define END_V }
namespace legacy {
  BEGIN_V
  void target();
  END_V
}
",
            &[],
            "v1",
        ),
        (
            "include_guard_and_pragma_once",
            "\
#include \"stable_guard.h\"
#include \"stable_once.h\"
namespace legacy {
  void target();
}
",
            &[],
            "legacy",
        ),
        (
            "cold_config_macros_ualt",
            "\
#ifdef ALT
#define X 1
#else
#define X 2
#endif
namespace legacy {
  int v = X;
  void target();
}
",
            &["-UALT"],
            "legacy",
        ),
        (
            "cold_config_macros_dalt",
            "\
#ifdef ALT
#define X 1
#else
#define X 2
#endif
namespace legacy {
  int v = X;
  void target();
}
",
            &["-DALT"],
            "legacy",
        ),
        (
            "stable_unconditional_scope_macro",
            "\
#define BEGIN_V namespace v1 {
#define END_V }
namespace legacy {
  BEGIN_V
  void target();
  END_V
}
",
            &[],
            "v1",
        ),
    ];

    for &(label, src, flags, expected_ns) in positive_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, flags);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, flags, src, scope, |u| {
                    let p = u.at(before(src, "void target();")).unwrap_or_else(|e| {
                        panic!("{label} {compat} {scope:?} should certify, got {e:?}")
                    });
                    assert_eq!(u.name(Some(p.opening)), Some(expected_ns), "{label} {compat}");
                });
            }
        }
    }

    // 13. System-header conditional scope macros (`-isystem sys` and `-I sys`
    //     control) and real libstdc++ `_GLIBCXX_BEGIN_NAMESPACE_CXX11`.
    let sys_dir = dir.join("sys");
    std::fs::create_dir_all(&sys_dir).unwrap();
    std::fs::write(
        sys_dir.join("sysns.h"),
        "\
#ifndef SYSNS_H
#define SYSNS_H
#ifdef ALT
#define BEGIN_V namespace shifted {
#define END_V }
#else
#define BEGIN_V
#define END_V
#endif
#endif
",
    )
    .unwrap();
    let sys_dir_str = sys_dir.to_string_lossy().into_owned();
    let sys_user_src = "\
#include <sysns.h>
namespace legacy {
  void keep1();
  BEGIN_V
  void a();
  void other();
  END_V
}
";
    for inc_flag in ["-isystem", "-I"] {
        assert_refuses(
            if inc_flag == "-isystem" { "system_header_scope_macro" } else { "user_inc_control" },
            sys_user_src,
            &[&[inc_flag, &sys_dir_str, "-UALT"], &[inc_flag, &sys_dir_str, "-DALT"]],
            Some(("void keep1();", Some("legacy"))),
            "void other();",
        );
    }

    let libstdcxx_cxx11_src = "\
#include <string>
namespace std {
  void zz_keep1();
  _GLIBCXX_BEGIN_NAMESPACE_CXX11
  void zz_a();
  void zz_other();
  _GLIBCXX_END_NAMESPACE_CXX11
}
";
    assert_refuses(
        "libstdcxx_begin_namespace_cxx11",
        libstdcxx_cxx11_src,
        &[&[], &["-D_GLIBCXX_USE_CXX11_ABI=0"]],
        Some(("void zz_keep1();", Some("std"))),
        "void zz_other();",
    );

    // 14. Aliases to function-like macros (conditional object-like alias,
    //     stable object-like alias to conditional function-like macro, and
    //     curried chained function-like invocation `F(1)(...)`).
    let cond_alias_fn_src = "\
#define ID(x) x
#define EMPTY(x)
#ifdef ALT
#define FN ID
#else
#define FN EMPTY
#endif
namespace legacy {
  void keep1();
  FN(} namespace shifted {)
  void a();
  void other();
}
";
    assert_refuses(
        "conditional_alias_to_func_like",
        cond_alias_fn_src,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let stable_alias_fn_src = "\
#ifdef ALT
#define WRAP_IMPL(x) x
#else
#define WRAP_IMPL(x)
#endif
#define WRAP WRAP_IMPL
namespace legacy {
  void keep1();
  WRAP(} namespace shifted {)
  void a();
  void other();
}
";
    assert_refuses(
        "stable_alias_to_cond_func_like",
        stable_alias_fn_src,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let curried_fn_src = "\
#define ID(x) x
#define EMPTY(x)
#ifdef ALT
#define F(n) ID
#else
#define F(n) EMPTY
#endif
namespace legacy {
  void keep1();
  F(1)(} namespace shifted {)
  void a();
  void other();
}
";
    assert_refuses(
        "curried_func_like_macro",
        curried_fn_src,
        &[&["-UALT"], &["-DALT"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 15. Overridable default macros (`#ifndef N`, `#if !defined(N)`, and
    //     `#elifndef N` defining `N`): externally overridable via `-DN=...`,
    //     so their definition set is not closed in the read text.
    let overridable_ifndef_src = "\
#ifndef BEGIN_V
#define BEGIN_V
#define END_V
#endif
namespace legacy {
  void keep1();
  BEGIN_V
  void a();
  void other();
  END_V
}
";
    assert_refuses(
        "overridable_ifndef_default",
        overridable_ifndef_src,
        &[&[], &["-DBEGIN_V=namespace shifted {", "-DEND_V=}"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let overridable_not_defined_src = "\
#if !defined(BEGIN_V)
#define BEGIN_V
#define END_V
#endif
namespace legacy {
  void keep1();
  BEGIN_V
  void a();
  void other();
  END_V
}
";
    assert_refuses(
        "overridable_not_defined_default",
        overridable_not_defined_src,
        &[&[], &["-DBEGIN_V=namespace shifted {", "-DEND_V=}"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let overridable_elifndef_src = "\
#if 0
#elifndef BEGIN_V
#define BEGIN_V
#define END_V
#endif
namespace legacy {
  void keep1();
  BEGIN_V
  void a();
  void other();
  END_V
}
";
    assert_refuses(
        "overridable_elifndef_default",
        overridable_elifndef_src,
        &[&[], &["-DBEGIN_V=namespace shifted {", "-DEND_V=}"]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );
}

/// WP-5217: bracket-nesting, comma-rescan, and empty `-D` macro hazards that
/// must refuse after the hazardous line while certifying before it.
#[test]
#[allow(clippy::too_many_lines)]
fn closed_bracket_invariant_repros() {
    let dir = scratch::scratch("wp5217-bracket-repros");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    std::fs::write(
        dir.join("frame.h"),
        "\
#ifdef ALT
#define K(x) x
#define D(x)
#define SEL(a, b) a b
#else
#define K(x)
#define D(x) x
#define SEL(a, b) a
#endif
#define ID(x) x
#define APPLY(m, x) m(x)
#define CALL(m, args) m args
#define OPENQ namespace q { K( } )
#define OBJ (namespace q {, })
#define TWO namespace q {, }
#define NS(...) namespace q { __VA_ARGS__ }
",
    )
    .unwrap();

    let wrap_frame = |line: &str| {
        format!(
            "\
#include \"frame.h\"
namespace legacy {{
void keep1();
{line}
void a();
void other();
D(}})
}}
"
        )
    };

    let cmdline_empty_src = "\
namespace legacy {
void keep1();
BEGIN_V
void a();
void other();
END_V
}
";

    let cases: Vec<(&str, String, Vec<Vec<&str>>)> = vec![
        (
            "cmdline_empty_macro",
            cmdline_empty_src.to_owned(),
            vec![
                vec!["-DBEGIN_V=", "-DEND_V="],
                vec!["-DBEGIN_V=namespace shifted {", "-DEND_V=}"],
            ],
        ),
        (
            "nested_brace_drop_in_arg",
            wrap_frame("ID(namespace q { namespace r { K(}) })"),
            vec![vec!["-DALT"], vec!["-UALT"]],
        ),
        (
            "interleaved_brace_and_paren_body",
            wrap_frame("OPENQ"),
            vec![vec!["-DALT"], vec!["-UALT"]],
        ),
        (
            "nested_paren_comma_in_arg",
            wrap_frame("CALL(SEL, (namespace q {, }))"),
            vec![vec!["-DALT"], vec!["-UALT"]],
        ),
        (
            "deferred_call_with_paren_obj",
            wrap_frame("ID(SEL OBJ)"),
            vec![vec!["-DALT"], vec!["-UALT"]],
        ),
        (
            "rescan_comma_from_obj_macro",
            wrap_frame("APPLY(SEL, TWO)"),
            vec![vec!["-DALT"], vec!["-UALT"]],
        ),
        (
            "rescan_comma_from_variadic_macro",
            wrap_frame("APPLY(SEL, NS(,))"),
            vec![vec!["-DALT"], vec!["-UALT"]],
        ),
    ];

    let mut unexpected_certifies = Vec::new();
    for (label, src, flag_sets) in &cases {
        for flags in flag_sets {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), src, flags);
            }
            for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                    with_front_end(dir.as_ref(), compat, flags, src, scope, |u| {
                        let p_before = u.at(after(src, "void keep1();")).unwrap_or_else(|e| {
                            panic!("{label} {flags:?} {compat} {scope:?} before hazard: {e:?}")
                        });
                        assert_eq!(
                            u.name(Some(p_before.opening)),
                            Some("legacy"),
                            "{label} {flags:?} {compat} {scope:?} before hazard opening"
                        );
                        let got = u.at(before(src, "void other();"));
                        if got.is_ok() {
                            unexpected_certifies
                                .push(format!("{label} {flags:?} {compat} {scope:?}: {got:?}"));
                        }
                    });
                }
            }
        }
    }
    assert!(
        unexpected_certifies.is_empty(),
        "expected refusal on all cases, but certified:\n{}",
        unexpected_certifies.join("\n")
    );
}

/// WP-5217: Rule P (platform paste), tested-without-def identifiers,
/// `defined` in macro bodies, `__VA_OPT__`, digraphs, platform conditional
/// includes reading a hot definition, `-include`/`-imacros` hot prefixes, and
/// platform macros directly before a namespace head (H3).
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_rule_p_vaopt_digraph_and_prefix_refusals() {
    let dir = scratch::scratch("wp5217-rulep-vaopt-digraph");
    let sys_dir = dir.join("sys");
    std::fs::create_dir_all(&sys_dir).unwrap();
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    std::fs::write(
        sys_dir.join("syscat.h"),
        "#ifndef SYSCAT_H\n#define SYSCAT_H\n#define SYSCAT(a, b) a ## b\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("plat_pfx.h"),
        "#ifndef PLAT_PFX_H\n#define PLAT_PFX_H\n#define PLAT_ATTR\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("alt_cfg.h"),
        "#ifndef ALT_CFG_H\n#define ALT_CFG_H\n#define BEGIN_V namespace shifted {\n#define END_V }\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("def_cfg.h"),
        "#ifndef DEF_CFG_H\n#define DEF_CFG_H\n#define BEGIN_V\n#define END_V\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("sys_cond_form1.h"),
        "#ifndef SYS_COND_FORM1_H\n#define SYS_COND_FORM1_H\n#ifdef ALT\n#include <alt_cfg.h>\n#else\n#define BEGIN_V\n#define END_V\n#endif\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("sys_cond_form3.h"),
        "#ifndef SYS_COND_FORM3_H\n#define SYS_COND_FORM3_H\n#ifdef ALT\n#define SYS_CFG_HDR <alt_cfg.h>\n#else\n#define SYS_CFG_HDR <def_cfg.h>\n#endif\n#include SYS_CFG_HDR\n#endif\n",
    )
    .unwrap();
    let inc_hot = dir.join("inc_hot.h");
    std::fs::write(&inc_hot, "#define BEGIN_V namespace shifted {\n#define END_V }\n").unwrap();

    let isystem_flag = format!("-isystem{}", sys_dir.display());
    let include_flag = format!("-include{}", inc_hot.display());
    let imacros_flag = format!("-imacros{}", inc_hot.display());

    let check_refusal = |label: &str,
                         src: &str,
                         flag_sets: &[Vec<String>],
                         certify_before: Option<(&str, Option<&str>)>,
                         refuse_before: &str| {
        for flags in flag_sets {
            let frefs: Vec<&str> = flags.iter().map(String::as_str).collect();
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), src, &frefs);
            }
            for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                    with_front_end(dir.as_ref(), compat, &frefs, src, scope, |u| {
                        if let Some((anchor, expected_ns)) = certify_before {
                            let p = u.at(after(src, anchor)).unwrap_or_else(|e| {
                                panic!("{label} {frefs:?} {compat} {scope:?} certify_before: {e:?}")
                            });
                            assert_eq!(
                                u.name(Some(p.opening)),
                                expected_ns,
                                "{label} {frefs:?} {compat} {scope:?} certify_before opening"
                            );
                        }
                        let got = u.at(before(src, refuse_before));
                        assert!(
                            got.is_err(),
                            "{label} {frefs:?} {compat} {scope:?} expected refusal, got {got:?}"
                        );
                    });
                }
            }
        }
    };

    // 1. Platform paste via wrapper macro `X(a, b) SYSCAT(a, b)` and via real `<sys/cdefs.h>`.
    let syscat_wrap_src = "\
#include <syscat.h>
#ifdef ALT
#define VER v2
#else
#define VER v1
#endif
#define BEGIN_v1
#define BEGIN_v2 namespace shifted {
#define END_v1
#define END_v2 }
#define X(a, b) SYSCAT(a, b)
namespace legacy {
void keep1();
X(BEGIN_, VER)
void a();
void other();
X(END_, VER)
}
";
    check_refusal(
        "platform_paste_wrapper",
        syscat_wrap_src,
        &[vec![isystem_flag.clone(), "-UALT".into()], vec![isystem_flag.clone(), "-DALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let syscat_apply_src = "\
#include <syscat.h>
#ifdef ALT
#define VER v2
#else
#define VER v1
#endif
#define BEGIN_v1
#define BEGIN_v2 namespace shifted {
#define END_v1
#define END_v2 }
#define APPLY2(m, a, b) m(a, b)
namespace legacy {
void keep1();
APPLY2(SYSCAT, BEGIN_, VER)
void a();
void other();
APPLY2(SYSCAT, END_, VER)
}
";
    check_refusal(
        "platform_paste_higher_order",
        syscat_apply_src,
        &[vec![isystem_flag.clone(), "-UALT".into()], vec![isystem_flag.clone(), "-DALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let sys_cdefs_concat_src = "\
#include <sys/cdefs.h>
#ifdef ALT
#define VER v2
#else
#define VER v1
#endif
#define BEGIN_v1
#define BEGIN_v2 namespace shifted {
#define END_v1
#define END_v2 }
#define X(a, b) __CONCAT(a, b)
namespace legacy {
void keep1();
X(BEGIN_, VER)
void a();
void other();
X(END_, VER)
}
";
    check_refusal(
        "sys_cdefs_concat",
        sys_cdefs_concat_src,
        &[vec!["-UALT".into()], vec!["-DALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 2. Identifier tested by `#ifdef TAG` with no read definition used in running text.
    let tested_no_def_src = "\
#ifdef TAG
#endif
namespace legacy {
void keep1();
int TAG;
void a();
void other();
}
";
    check_refusal(
        "tested_without_def_used_in_code",
        tested_no_def_src,
        &[vec![], vec!["-DTAG=x; } namespace shifted { int y".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 3. Macro body spelling `defined` refuses the whole unit (even before any use).
    let defined_in_macro_src = "\
#define HAS(x) defined(x)
#define HAS_ALT defined(ALT)
#if HAS_ALT
#define BEGIN_V namespace shifted {
#define END_V }
#else
#define BEGIN_V
#define END_V
#endif
namespace legacy {
void keep1();
BEGIN_V
void a();
void other();
END_V
}
";
    check_refusal(
        "defined_in_macro_refuses_unit",
        defined_in_macro_src,
        &[vec!["-UALT".into()], vec!["-DALT".into()]],
        None,
        "void keep1();",
    );

    // 4. `__VA_OPT__` hazards: unbalanced brace and bare comma inside counted group.
    let va_opt_brace_src = "\
#ifdef ALT
#define VO_OPEN(...) namespace shifted __VA_OPT__({)
#define VO_CLOSE(...) __VA_OPT__(})
#else
#define VO_OPEN(...)
#define VO_CLOSE(...)
#endif
namespace legacy {
void keep1();
VO_OPEN(1)
void a();
void other();
VO_CLOSE(1)
}
";
    check_refusal(
        "va_opt_unbalanced_brace",
        va_opt_brace_src,
        &[vec!["-UALT".into()], vec!["-DALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let va_opt_comma_src = "\
#ifdef ALT
#define SEL(a, b) a b
#define D(x)
#else
#define SEL(a, b) a
#define D(x) x
#endif
#define VO_COMMA(...) SEL(namespace shifted { __VA_OPT__(,) })
namespace legacy {
void keep1();
VO_COMMA(1)
void a();
void other();
D(})
}
";
    check_refusal(
        "va_opt_bare_comma_in_group",
        va_opt_comma_src,
        &[vec!["-UALT".into()], vec!["-DALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 5. Digraphs: `<%` / `%>` brace body and `%:%:` token paste.
    let digraph_brace_src = "\
#ifdef ALT
#define DIG_OPEN namespace shifted <%
#define DIG_CLOSE %>
#else
#define DIG_OPEN
#define DIG_CLOSE
#endif
namespace legacy {
void keep1();
DIG_OPEN
void a();
void other();
DIG_CLOSE
}
";
    check_refusal(
        "digraph_brace_body",
        digraph_brace_src,
        &[vec!["-UALT".into()], vec!["-DALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let digraph_paste_src = "\
#ifdef ALT
#define VER v2
#else
#define VER v1
#endif
#define BEGIN_v1
#define BEGIN_v2 namespace shifted {
#define END_v1
#define END_v2 }
#define DGLUE(a, b) a %:%: b
#define CALL_DGLUE(a, b) DGLUE(a, b)
namespace legacy {
void keep1();
CALL_DGLUE(BEGIN_, VER)
void a();
void other();
CALL_DGLUE(END_, VER)
}
";
    check_refusal(
        "digraph_hashhash_paste",
        digraph_paste_src,
        &[vec!["-UALT".into()], vec!["-DALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 6. Platform conditional-include forms 1 and 3 in the config that reads `alt_cfg.h`.
    let sys_cond_form1_src = "\
#include <sys_cond_form1.h>
namespace legacy {
void keep1();
BEGIN_V
void a();
void other();
END_V
}
";
    check_refusal(
        "platform_cond_include_form1_alt",
        sys_cond_form1_src,
        &[vec![isystem_flag.clone(), "-DALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let sys_cond_form3_src = "\
#include <sys_cond_form3.h>
namespace legacy {
void keep1();
BEGIN_V
void a();
void other();
END_V
}
";
    check_refusal(
        "platform_cond_include_form3_alt",
        sys_cond_form3_src,
        &[vec![isystem_flag.clone(), "-DALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 7. `-include` and `-imacros` files defining hot `BEGIN_V` / `END_V`.
    let prefix_hot_src = "\
namespace legacy {
void keep1();
BEGIN_V
void a();
void other();
END_V
}
";
    check_refusal(
        "forced_include_hot_macro",
        prefix_hot_src,
        &[vec![include_flag], vec![imacros_flag]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 8. Platform macro directly before a namespace head (H3).
    let plat_before_head_src = "\
#include <plat_pfx.h>
void keep1();
PLAT_ATTR namespace legacy {
void a();
void other();
}
";
    check_refusal(
        "platform_macro_before_namespace_head",
        plat_before_head_src,
        &[vec![isystem_flag]],
        Some(("void keep1();", None)),
        "void other();",
    );
}

/// WP-5217: adversarial counterexamples covering unbalanced parentheses in a
/// fixed macro, platform paste with identifier operand, `__VA_OPT__` interior
/// nesting, unstable macros ending the previous sibling, conditionally entered
/// headers with a second `#include`, guard-skipped non-boundary headers in gap,
/// unconfirmed controlling-macro headers, platform-defined names before `(`,
/// bare `#if TAG`, GNU named variadics, tested/undef'd platform names, and
/// parenthesis-delimited group extent.
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_adversarial_amendment_refusals() {
    let dir = scratch::scratch("wp5217-adv-refusals");
    let sys_p = dir.join("sys_paste");
    let sys_b = dir.join("sys_defined");
    let inc_reenter = dir.join("inc_reenter");
    let inc_nonbnd = dir.join("inc_nonbnd");
    let inc_ctrl = dir.join("inc_ctrl");
    for d in [&sys_p, &sys_b, &inc_reenter, &inc_nonbnd, &inc_ctrl] {
        std::fs::create_dir_all(d).unwrap();
    }
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    std::fs::write(
        dir.join("frame.h"),
        "\
#ifdef ALT
#define K(x) x
#define D(x)
#define SEL(a, b) a b
#else
#define K(x)
#define D(x) x
#define SEL(a, b) a
#endif
#define ID(x) x
#define APPLY(m, x) m(x)
",
    )
    .unwrap();
    std::fs::write(
        sys_p.join("sysver.h"),
        "\
#ifndef SYSVER_H
#define SYSVER_H
#define SYS_OPEN(n) LIBNS_OPEN_ ## n
#define SYS_CLOSE(n) LIBNS_CLOSE_ ## n
#define SYSCAT(a, b) a ## b
#define SYS_OPEN_CALL(n) SYSCAT(LIBNS_OPEN_, n)
#define SYS_CLOSE_CALL(n) SYSCAT(LIBNS_CLOSE_, n)
#define REV(a, b) b ## a
#define SYS_OPEN_REV(n) REV(n, LIBNS_OPEN_)
#define SYS_CLOSE_REV(n) REV(n, LIBNS_CLOSE_)
#endif
",
    )
    .unwrap();
    std::fs::write(
        sys_b.join("cfgplat.h"),
        "#ifndef CFGPLAT_H\n#define CFGPLAT_H\n#define plat_note\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        inc_reenter.join("x.h"),
        "#ifndef X_H\n#define X_H\nvoid a();\nvoid other();\n#endif\n",
    )
    .unwrap();
    std::fs::write(inc_nonbnd.join("x.h"), "#ifndef X_H\n#define X_H\nextern \"C\"\n#endif\n")
        .unwrap();
    std::fs::write(
        inc_ctrl.join("lib_ns.h"),
        "#ifndef LIB_NS_BEGIN\n#define LIB_NS_BEGIN namespace lib {\n#define LIB_NS_END }\n#endif\n",
    )
    .unwrap();

    let isys_p = format!("-isystem{}", sys_p.display());
    let isys_b = format!("-isystem{}", sys_b.display());

    let check_refusal = |label: &str,
                         src: &str,
                         flag_sets: &[Vec<String>],
                         certify_before: Option<(&str, Option<&str>)>,
                         refuse_before: &str| {
        for flags in flag_sets {
            let frefs: Vec<&str> = flags.iter().map(String::as_str).collect();
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), src, &frefs);
            }
            for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                    with_front_end(dir.as_ref(), compat, &frefs, src, scope, |u| {
                        if let Some((anchor, expected_ns)) = certify_before {
                            let p = u.at(after(src, anchor)).unwrap_or_else(|e| {
                                panic!("{label} {frefs:?} {compat} {scope:?} certify_before: {e:?}")
                            });
                            assert_eq!(
                                u.name(Some(p.opening)),
                                expected_ns,
                                "{label} {frefs:?} {compat} {scope:?} certify_before opening"
                            );
                        }
                        let got = u.at(before(src, refuse_before));
                        assert!(
                            got.is_err(),
                            "{label} {frefs:?} {compat} {scope:?} expected refusal, got {got:?}"
                        );
                    });
                }
            }
        }
    };

    // 1. Unbalanced `(` in a fixed macro body makes the name unstable.
    let unbal_paren_src = "\
#include \"frame.h\"
#define OPEN ID (
namespace legacy {
void keep1();
OPEN SEL ) (namespace q {, })
void a();
void other();
D(})
}
";
    check_refusal(
        "unbalanced_paren_fixed_macro",
        unbal_paren_src,
        &[vec!["-DALT".into()], vec!["-UALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 2. Platform paste with a non-parameter identifier operand (`PREFIX_ ## n`).
    let plat_ident_paste_src = "\
#include <sysver.h>
#ifdef ALT
#define LIBNS_OPEN_1 namespace shifted {
#define LIBNS_CLOSE_1 }
#else
#define LIBNS_OPEN_1
#define LIBNS_CLOSE_1
#endif
namespace legacy {
void keep1();
SYS_OPEN(1)
void a();
void other();
SYS_CLOSE(1)
}
";
    check_refusal(
        "platform_paste_ident_operand",
        plat_ident_paste_src,
        &[vec![isys_p.clone()], vec![isys_p.clone(), "-DALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 2b. Platform body passing non-parameter identifier to LHS of `SYSCAT(PREFIX_, n)`.
    let plat_call_lhs_src = "\
#include <sysver.h>
#ifdef ALT
#define LIBNS_OPEN_1 namespace shifted {
#define LIBNS_CLOSE_1 }
#else
#define LIBNS_OPEN_1
#define LIBNS_CLOSE_1
#endif
namespace legacy {
void keep1();
SYS_OPEN_CALL(1)
void a();
void other();
SYS_CLOSE_CALL(1)
}
";
    check_refusal(
        "platform_paste_syscat_lhs_ident",
        plat_call_lhs_src,
        &[vec![isys_p.clone()], vec![isys_p.clone(), "-DALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 2c. Platform body passing non-parameter identifier to reversed LHS `REV(n, PREFIX_)`.
    let plat_rev_lhs_src = "\
#include <sysver.h>
#ifdef ALT
#define LIBNS_OPEN_1 namespace shifted {
#define LIBNS_CLOSE_1 }
#else
#define LIBNS_OPEN_1
#define LIBNS_CLOSE_1
#endif
namespace legacy {
void keep1();
SYS_OPEN_REV(1)
void a();
void other();
SYS_CLOSE_REV(1)
}
";
    check_refusal(
        "platform_paste_rev_lhs_ident",
        plat_rev_lhs_src,
        &[vec![isys_p.clone()], vec![isys_p, "-DALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 2d. `<sys/cdefs.h>` `__CONCAT` passed as higher-order macro argument `m`.
    let cdefs_higher_order_src = "\
#include <sys/cdefs.h>
#ifdef ALT
#define VER v2
#else
#define VER v1
#endif
#define BEGIN_v1
#define BEGIN_v2 namespace shifted {
#define END_v1
#define END_v2 }
#define APPLY2(m, a, b) m(a, b)
namespace legacy {
void keep1();
APPLY2(__CONCAT, BEGIN_, VER)
void a();
void other();
APPLY2(__CONCAT, END_, VER)
}
";
    check_refusal(
        "platform_paste_cdefs_concat_as_arg",
        cdefs_higher_order_src,
        &[vec!["-UALT".into()], vec!["-DALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 2e. Empty argument to LHS-of-`##` macro (`INT64_C()` pastes empty + `L` -> identifier `L`).
    let empty_lhs_paste_src = "\
#include <cstdint>
namespace legacy {
void keep1();
int L = 0;
int x = INT64_C();
void other();
}
";
    check_refusal(
        "platform_paste_empty_lhs_arg",
        empty_lhs_paste_src,
        &[vec![]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 3. `__VA_OPT__` interior must be nested on its own (`{ __VA_OPT__( } )`).
    let va_opt_interior_src = "\
#include \"frame.h\"
#define OPENV(...) namespace q { __VA_OPT__( } )
namespace legacy {
void keep1();
OPENV(K(~))
void a();
void other();
D(})
}
";
    check_refusal(
        "va_opt_unbalanced_interior",
        va_opt_interior_src,
        &[vec!["-DALT".into()], vec!["-UALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 4a. Unstable neutral macro ending the previous sibling before a namespace head (H3).
    let prev_sib_head_src = "\
#ifdef ALT
#define END ; extern \"C\"
#else
#define END ;
#endif
void keep0();
void keep1() END
namespace legacy {
void a();
void other();
}
void user() { legacy::a(); legacy::other(); }
";
    check_refusal(
        "unstable_macro_ends_prev_sibling_head",
        prev_sib_head_src,
        &[vec![], vec!["-DALT".into()]],
        Some(("void keep0();", None)),
        "void other();",
    );

    // 4b. Unstable neutral macro ending the previous sibling before `at` (H3).
    let prev_sib_at_src = "\
#ifdef ALT
#define END ; extern \"C\"
#else
#define END ;
#endif
namespace legacy {
void keep0();
void keep1() END
void other();
void a();
}
void user() { legacy::a(); legacy::other(); }
";
    check_refusal(
        "unstable_macro_ends_prev_sibling_at",
        prev_sib_at_src,
        &[vec![], vec!["-DALT".into()]],
        Some(("void keep0();", Some("legacy"))),
        "void other();",
    );

    // 5. Guarded header entered inside an open non-guard arm with a second `#include`.
    let cond_guarded_second_inc_src = "\
void top_keep();
#ifndef ALT
#include \"inc_reenter/x.h\"
#endif
namespace outer {
void keep1();
#include \"inc_reenter/x.h\"
}
";
    let reenter_x_src = "#ifndef X_H\n#define X_H\nvoid a();\nvoid other();\n#endif\n";
    for flags in [vec![], vec!["-DALT".to_owned()]] {
        let frefs: Vec<&str> = flags.iter().map(String::as_str).collect();
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), cond_guarded_second_inc_src, &frefs);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(
                    dir.as_ref(),
                    compat,
                    &frefs,
                    cond_guarded_second_inc_src,
                    scope,
                    |u| {
                        let top_got = u.at(after(cond_guarded_second_inc_src, "void top_keep();"));
                        let p_top = top_got.unwrap_or_else(|e| {
                            panic!("second_inc top {frefs:?} {compat} {scope:?}: {e:?}")
                        });
                        assert_eq!(u.name(Some(p_top.opening)), None);
                        // Query inside `inc_reenter/x.h` right before `void other();`.
                        let x_file = u.file("inc_reenter/x.h");
                        let got = u.check(x_file, before(reenter_x_src, "void other();"));
                        assert!(
                            got.is_err(),
                            "second_inc {frefs:?} {compat} {scope:?}: expected refusal inside x.h, got {got:?}"
                        );
                    },
                );
            }
        }
    }

    // 6. Guard-skipped `#include` in gap `G` whose entered instance does not end at a boundary.
    let guard_skipped_non_boundary_src = "\
void top_keep();
#ifndef ALT
#include \"inc_nonbnd/x.h\"
int q();
#endif
int z();
#include \"inc_nonbnd/x.h\"
namespace legacy {
void a();
void other();
}
void user() { legacy::a(); }
";
    check_refusal(
        "guard_skipped_non_boundary_include_in_gap_default",
        guard_skipped_non_boundary_src,
        &[vec![]],
        Some(("void top_keep();", None)),
        "void other();",
    );
    check_refusal(
        "guard_skipped_non_boundary_include_in_gap_alt",
        guard_skipped_non_boundary_src,
        &[vec!["-DALT".into()]],
        None,
        "void other();",
    );

    // 7. Controlling macro with non-empty body / used in running text is not a confirmed guard.
    let unconfirmed_guard_src = "\
void top_keep();
#include \"inc_ctrl/lib_ns.h\"
LIB_NS_BEGIN
void a();
void other();
LIB_NS_END
";
    check_refusal(
        "unconfirmed_non_empty_guard_header",
        unconfirmed_guard_src,
        &[
            vec![],
            vec![
                "-DLIB_NS_BEGIN=namespace lib { inline namespace v2 {".into(),
                "-DLIB_NS_END=} }".into(),
            ],
        ],
        Some(("void top_keep();", None)),
        "void other();",
    );

    // 8. Platform-defined identifier before `(` inside mention groups does NOT shield B2.
    let plat_before_lparen_src = "\
#include <cfgplat.h>
#define ID(x) x
#define FIRST(a, b) a
#define SECOND(a, b) b
namespace legacy {
void keep1();
#ifdef ALT
ID(FIRST plat_note (namespace q {, }))
#endif
void a();
void other();
#ifdef ALT
ID(SECOND plat_note ({, }))
#endif
}
";
    check_refusal(
        "platform_def_before_lparen_not_shielded",
        plat_before_lparen_src,
        &[vec![isys_b.clone(), "-DALT".into()], vec![isys_b, "-UALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 9. Bare `#if TAG` with no read definition makes `TAG` open.
    let if_tag_src = "\
#if TAG
#error tag set
#endif
namespace legacy {
void keep1();
void TAG(int);
void a();
void other();
#if TAG
#endif
}
";
    check_refusal(
        "bare_if_tag_without_def",
        if_tag_src,
        &[vec![], vec!["-DTAG(x)=TAG(x); } namespace shifted { void z()".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 10. GNU named variadic (`args...`) counts as variadic for `cc` / B3.
    let named_variadic_src = "\
#include \"frame.h\"
#define NSN(args...) namespace q { args }
namespace legacy {
void keep1();
APPLY(SEL, NSN(,))
void a();
void other();
D(})
}
";
    check_refusal(
        "gnu_named_variadic_rescan",
        named_variadic_src,
        &[vec!["-DALT".into()], vec!["-UALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 11. Platform name tested in user text or `-U`'d on command line is open.
    let tested_plat_src = "\
#include <cstddef>
#ifdef NULL
#endif
namespace legacy {
void keep1();
void* p = NULL;
void other();
}
";
    check_refusal(
        "platform_name_tested_in_user_text",
        tested_plat_src,
        &[vec![]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    let undef_plat_use_src = "\
#include <cstdint>
namespace legacy {
void keep1();
long long v = INT64_MAX;
void other();
}
";
    check_refusal(
        "platform_name_cmdline_undef",
        undef_plat_use_src,
        &[vec!["-UINT64_MAX".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );

    // 12. Group extent by parentheses alone: unstable identifier after `( { ) }` is still seen.
    let paren_extent_src = "\
#define ID(x) x
#define DROP(x)
#ifdef ALT
#define U 1
#else
#define U 2
#endif
namespace legacy {
void keep1();
DROP(( { ) } U)
void a();
void other();
}
";
    check_refusal(
        "group_extent_by_parens_alone",
        paren_extent_src,
        &[vec!["-UALT".into()], vec!["-DALT".into()]],
        Some(("void keep1();", Some("legacy"))),
        "void other();",
    );
}

/// WP-5217: positive certifications for balanced conditional macros, `do/while`,
/// statement-level variadics, platform export ladders, stable scope pairs,
/// standard platform macros (`NULL`, `assert`, `errno`, `EOF`, `stdout`,
/// `INT64_MAX`, `INT32_C(5)`), and shielding groups (`LOG("x", f({1, 2}))`).
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_positives_and_platform_macros() {
    let dir = scratch::scratch("wp5217-positives");
    let sys_dir = dir.join("sys");
    std::fs::create_dir_all(&sys_dir).unwrap();
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    std::fs::write(
        dir.join("guarded.h"),
        "#ifndef GUARDED_POS_H\n#define GUARDED_POS_H\nvoid g_fn();\n#endif\n",
    )
    .unwrap();
    std::fs::write(dir.join("once_hdr.h"), "#pragma once\nvoid o_fn();\n").unwrap();
    std::fs::write(
        sys_dir.join("plat_export.h"),
        "\
#ifndef PLAT_EXPORT_H
#define PLAT_EXPORT_H
#ifdef _WIN32
#define PLAT_API __declspec(dllexport)
#elif defined(__GNUC__)
#define PLAT_API __attribute__((visibility(\"default\")))
#else
#define PLAT_API
#endif
#endif
",
    )
    .unwrap();
    let isystem_flag = format!("-isystem{}", sys_dir.display());

    let check_certifies = |label: &str,
                           src: &str,
                           flag_sets: &[Vec<String>],
                           anchor: &str,
                           expected_ns: Option<&str>| {
        for flags in flag_sets {
            let frefs: Vec<&str> = flags.iter().map(String::as_str).collect();
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), src, &frefs);
            }
            for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                    with_front_end(dir.as_ref(), compat, &frefs, src, scope, |u| {
                        let p = u.at(before(src, anchor)).unwrap_or_else(|e| {
                            panic!("{label} {frefs:?} {compat} {scope:?}: expected Ok, got {e:?}")
                        });
                        assert_eq!(
                            u.name(Some(p.opening)),
                            expected_ns,
                            "{label} {frefs:?} {compat} {scope:?} opening"
                        );
                    });
                }
            }
        }
    };

    // 1. Confirmed include guard and `#pragma once`.
    let guards_src = "\
#include \"guarded.h\"
#include \"once_hdr.h\"
#include \"guarded.h\"
#include \"once_hdr.h\"
namespace legacy {
void a();
void other();
}
";
    check_certifies(
        "guards_and_pragma_once",
        guards_src,
        &[vec![]],
        "void other();",
        Some("legacy"),
    );

    // 2. `LOG` defined both ways under `#ifdef DEBUG` (both bodies satisfy Rule B).
    let log_src = "\
#ifdef DEBUG
#define LOG(msg, v) ((void)(msg), (void)(v))
#else
#define LOG(msg, v) ((void)0)
#endif
namespace legacy {
void use() { LOG(\"hi\", 42); }
void other();
}
";
    check_certifies(
        "conditional_log_both_satisfy_b",
        log_src,
        &[vec![], vec!["-DDEBUG".into()]],
        "void other();",
        Some("legacy"),
    );

    // 3. `do { ... } while (0)` conditional macro body.
    let do_while_src = "\
#ifdef DEBUG
#define TRACE(x) do { int _t = (x); (void)_t; } while (0)
#else
#define TRACE(x) do { } while (0)
#endif
namespace legacy {
void use(int n) { TRACE(n); }
void other();
}
";
    check_certifies(
        "do_while_zero_body",
        do_while_src,
        &[vec![], vec!["-DDEBUG".into()]],
        "void other();",
        Some("legacy"),
    );

    // 4. `do { if (on) { __VA_ARGS__; } } while (false)` used as a statement (cc, not in group).
    let stmt_variadic_src = "\
#ifdef DEBUG
#define DBG_RUN(on, ...) do { if (on) { __VA_ARGS__; } } while (false)
#else
#define DBG_RUN(on, ...) do { } while (false)
#endif
namespace legacy {
void ping();
void use(bool b) { DBG_RUN(b, ping()); }
void other();
}
";
    check_certifies(
        "statement_level_variadic_do_while",
        stmt_variadic_src,
        &[vec![], vec!["-DDEBUG".into()]],
        "void other();",
        Some("legacy"),
    );

    // 5. Platform ladder for export/attribute macro.
    let plat_ladder_src = "\
#include <plat_export.h>
namespace legacy {
PLAT_API void exported();
void other();
}
";
    check_certifies(
        "platform_export_attribute_ladder",
        plat_ladder_src,
        &[vec![isystem_flag]],
        "void other();",
        Some("legacy"),
    );

    // 6. Stable unconditional scope macro pair.
    let stable_pair_src = "\
#define BEGIN_V namespace v1 {
#define END_V }
namespace legacy {
BEGIN_V
void a();
void other();
END_V
}
";
    check_certifies("stable_scope_pair", stable_pair_src, &[vec![]], "void other();", Some("v1"));

    // 7. Standard platform macros: `NULL`, `assert`, `errno`, `EOF`, `stdout`,
    //    `INT64_MAX`, `INT32_C(5)`, `INT64_C(5)`, `assert(p != NULL && n < INT64_MAX)`,
    //    `#define MYASSERT(x) assert(x)`, and shielding `LOG("x", f({1, 2}))`.
    let std_null_src =
        "#include <cstddef>\nnamespace legacy {\nvoid* p = NULL;\nvoid other();\n}\n";
    check_certifies("platform_null", std_null_src, &[vec![]], "void other();", Some("legacy"));

    let std_assert_src = "#include <cassert>\nnamespace legacy {\nvoid f(int x) { assert(x > 0); }\nvoid other();\n}\n";
    check_certifies(
        "platform_assert",
        std_assert_src,
        &[vec![], vec!["-DNDEBUG".into()]],
        "void other();",
        Some("legacy"),
    );

    let std_errno_src =
        "#include <cerrno>\nnamespace legacy {\nint get_e() { return errno; }\nvoid other();\n}\n";
    check_certifies("platform_errno", std_errno_src, &[vec![]], "void other();", Some("legacy"));

    let std_eof_stdout_src = "#include <cstdio>\nnamespace legacy {\nint chk() { return stdout != nullptr ? EOF : 0; }\nvoid other();\n}\n";
    check_certifies(
        "platform_eof_and_stdout",
        std_eof_stdout_src,
        &[vec![]],
        "void other();",
        Some("legacy"),
    );

    let std_stdint_src = "\
#include <cstdint>
namespace legacy {
int64_t a = INT64_MAX;
int32_t b = INT32_C(5);
int64_t c = INT64_C(5);
int64_t d = INT64_C(-1);
uint64_t e = UINT64_C(5);
void other();
}
";
    check_certifies(
        "platform_stdint_limits_and_c_macros",
        std_stdint_src,
        &[vec![]],
        "void other();",
        Some("legacy"),
    );

    let std_assert_combo_src = "\
#include <cassert>
#include <cstddef>
#include <cstdint>
#define MYASSERT(x) assert(x)
namespace legacy {
void chk(const void* p, int64_t n) {
  assert(p != NULL && n < INT64_MAX);
  MYASSERT(n >= 0);
}
void other();
}
";
    check_certifies(
        "platform_assert_combo_and_wrapper",
        std_assert_combo_src,
        &[vec![], vec!["-DNDEBUG".into()]],
        "void other();",
        Some("legacy"),
    );

    let shielding_call_src = "\
#ifdef DEBUG
#define LOG(msg, val) ((void)(msg), (void)(val))
#else
#define LOG(msg, val) ((void)0)
#endif
struct Pair { int a; int b; };
int f(Pair p);
namespace legacy {
void use() { LOG(\"x\", f({1, 2})); }
void other();
}
";
    check_certifies(
        "shielding_plain_call_braced_init",
        shielding_call_src,
        &[vec![], vec!["-DDEBUG".into()]],
        "void other();",
        Some("legacy"),
    );
}

/// WP-5217: assumption pins (explicitly documenting the spec assumption each
/// case pins), documented over-refusals, and Fact F pins.
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_assumption_pins_over_refusals_and_fact_f() {
    let dir = scratch::scratch("wp5217-pins-and-overrefusals");
    let sys_dir = dir.join("sys");
    let sys_a = dir.join("sysA");
    std::fs::create_dir_all(&sys_dir).unwrap();
    std::fs::create_dir_all(&sys_a).unwrap();
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    // System headers for A2' assumption pins and system-header TEST over-refusal.
    std::fs::write(
        sys_dir.join("alt_cfg.h"),
        "#ifndef ALT_CFG_H\n#define ALT_CFG_H\n#define BEGIN_V namespace shifted {\n#define END_V }\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("def_cfg.h"),
        "#ifndef DEF_CFG_H\n#define DEF_CFG_H\n#define BEGIN_V\n#define END_V\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("plat_form1.h"),
        "#ifndef PLAT_FORM1_H\n#define PLAT_FORM1_H\n#ifdef ALT\n#include <alt_cfg.h>\n#else\n#define BEGIN_V\n#define END_V\n#endif\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("plat_form2.h"),
        "#ifndef PLAT_FORM2_H\n#define PLAT_FORM2_H\n#if defined(ALT)\n#include <alt_cfg.h>\n#else\n#include <def_cfg.h>\n#endif\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("plat_form3.h"),
        "#ifndef PLAT_FORM3_H\n#define PLAT_FORM3_H\n#ifdef ALT\n#define CFG_HDR <alt_cfg.h>\n#else\n#define CFG_HDR <def_cfg.h>\n#endif\n#include CFG_HDR\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("sys_test.h"),
        "#ifndef SYS_TEST_H\n#define SYS_TEST_H\n#define TEST(a, b) void a ## _ ## b()\n#endif\n",
    )
    .unwrap();
    std::fs::write(sys_a.join("cfgplat.h"), "#ifndef CFGPLAT_H\n#define CFGPLAT_H\n#endif\n")
        .unwrap();
    std::fs::write(
        dir.join("a_guarded.h"),
        "#ifndef A_H\n#define A_H\n#define BEGIN_V namespace v1 {\n#define END_V }\n#endif\n",
    )
    .unwrap();
    let empty_inc = dir.join("empty_inc.h");
    std::fs::write(&empty_inc, "#define BEGIN_V\n#define END_V\n").unwrap();
    std::fs::write(dir.join("factf_inc.h"), "#define G(x) 1\nint G\n").unwrap();

    let isys = format!("-isystem{}", sys_dir.display());
    let isys_a = format!("-isystem{}", sys_a.display());
    let inc_empty = format!("-include{}", empty_inc.display());

    let check_certifies =
        |label: &str, src: &str, flags: &[String], anchor: &str, expected_ns: Option<&str>| {
            let frefs: Vec<&str> = flags.iter().map(String::as_str).collect();
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), src, &frefs);
            }
            for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                    with_front_end(dir.as_ref(), compat, &frefs, src, scope, |u| {
                        let p = u.at(before(src, anchor)).unwrap_or_else(|e| {
                            panic!("{label} {frefs:?} {compat} {scope:?}: expected Ok, got {e:?}")
                        });
                        assert_eq!(
                            u.name(Some(p.opening)),
                            expected_ns,
                            "{label} {frefs:?} {compat} {scope:?} opening"
                        );
                    });
                }
            }
        };

    let check_refuses = |label: &str, src: &str, flags: &[String], anchor: &str| {
        let frefs: Vec<&str> = flags.iter().map(String::as_str).collect();
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &frefs);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &frefs, src, scope, |u| {
                    let got = u.at(before(src, anchor));
                    assert!(
                        got.is_err(),
                        "{label} {frefs:?} {compat} {scope:?}: expected refusal, got {got:?}"
                    );
                });
            }
        }
    };

    // --- Assumption pins ---

    // Assumption pin (A2'): "A name defined only by platform text is trusted
    // when no read definition breaks B, also when another configuration's
    // platform text defines it differently."
    for (label, hdr) in [
        ("assumption_pin_a2_platform_form1", "plat_form1.h"),
        ("assumption_pin_a2_platform_form2", "plat_form2.h"),
        ("assumption_pin_a2_platform_form3", "plat_form3.h"),
    ] {
        let src = format!(
            "#include <{hdr}>\nnamespace legacy {{\nvoid keep1();\nBEGIN_V\nvoid a();\nvoid other();\nEND_V\n}}\n"
        );
        check_certifies(
            label,
            &src,
            &[isys.clone(), "-UALT".into()],
            "void other();",
            Some("legacy"),
        );
    }

    // Assumption pin (A3'): "A `-D` of a name this run does not define and user
    // text never tests is outside A3'."
    let pin_a3_untested_src = "\
#if BEGIN_V_SET
#else
#define BEGIN_V
#define END_V
#endif
namespace legacy {
void keep1();
BEGIN_V
void a();
void other();
END_V
}
";
    check_certifies(
        "assumption_pin_a3_untested_name",
        pin_a3_untested_src,
        &[],
        "void other();",
        Some("legacy"),
    );

    // Assumption pin (A4): "`-D` of a guard macro is outside A4."
    let pin_a4_guard_src = "\
#include \"a_guarded.h\"
namespace legacy {
BEGIN_V
void a();
void other();
END_V
}
";
    check_certifies(
        "assumption_pin_a4_confirmed_guard_hot_macro",
        pin_a4_guard_src,
        &[],
        "void other();",
        Some("v1"),
    );

    // Assumption pin (A3'): "Another forced-include file is outside A3'."
    let pin_a3_empty_inc_src = "\
namespace legacy {
void keep1();
BEGIN_V
void a();
void other();
END_V
}
";
    check_certifies(
        "assumption_pin_a3_empty_forced_include",
        pin_a3_empty_inc_src,
        &[inc_empty],
        "void other();",
        Some("legacy"),
    );

    // Assumption pin (A2'(iii)): "An identifier with no read definition directly
    // before `(` inside a mention's groups is not a macro in C'."
    let pin_a2_undef_before_lparen_src = "\
#include <cfgplat.h>
#define ID(x) x
#define FIRST(a, b) a
#define SECOND(a, b) b
namespace legacy {
void keep1();
#ifdef ALT
ID(FIRST plat_note (namespace q {, }))
#endif
void a();
void other();
#ifdef ALT
ID(SECOND plat_note ({, }))
#endif
}
";
    check_certifies(
        "assumption_pin_a2_iii_undef_before_lparen",
        pin_a2_undef_before_lparen_src,
        &[isys_a],
        "void other();",
        Some("legacy"),
    );

    // --- Documented over-refusals ---

    let over_mylib_api = "\
#ifndef MYLIB_API
#define MYLIB_API
#endif
namespace legacy {
MYLIB_API void f();
void other();
}
";
    check_refuses("over_refusal_ifndef_mylib_api", over_mylib_api, &[], "void other();");

    // --- Rule P static paste closure (`[cpp.concat]`) ---

    let stable_cat = "\
#define CAT(a, b) a ## b
namespace legacy {
int CAT(foo, bar);
void other();
}
";
    check_certifies("stable_user_cat_certifies", stable_cat, &[], "void other();", Some("legacy"));

    let cat_cond_scope = "\
#ifdef ALT
#define BEGIN_V namespace shifted {
#define END_V }
#else
#define BEGIN_V
#define END_V
#endif
#define CAT(a, b) a ## b
namespace legacy {
void keep1();
CAT(BEGIN_, V)
void other();
END_V
}
";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), cat_cond_scope, &["-UALT"]);
        compile_with_clang(cc, dir.as_ref(), cat_cond_scope, &["-DALT"]);
    }
    check_refuses(
        "user_cat_pasting_conditional_scope_macro_refuses",
        cat_cond_scope,
        &["-UALT".into()],
        "void other();",
    );
    check_certifies(
        "user_cat_pasting_conditional_scope_macro_before",
        cat_cond_scope,
        &["-UALT".into()],
        "void keep1();",
        Some("legacy"),
    );

    let cat_open_ver = "\
#define CAT(a, b) a ## b
namespace legacy {
void keep1();
int CAT(foo_, VER);
void other();
}
";
    check_refuses(
        "user_cat_with_open_arg_refuses",
        cat_open_ver,
        &["-DVER=v1".into()],
        "void other();",
    );

    let cat_digraph_brace = "\
#define PASTE(a, b) a ## b
namespace legacy {
void keep1();
namespace inner PASTE(<, %) void f(); PASTE(%, >)
void other();
}
";
    check_refuses(
        "user_cat_pasting_digraph_brace_refuses",
        cat_digraph_brace,
        &[],
        "void other();",
    );

    let cat_func_like_target = "\
#define CALL_TARGET(x) x
#define CAT(a, b) a ## b
namespace legacy {
void keep1();
int y = CAT(CALL_, TARGET)(1);
void other();
}
";
    check_refuses(
        "user_cat_pasting_func_like_macro_refuses",
        cat_func_like_target,
        &[],
        "void other();",
    );

    let over_sys_test = "\
#include <sys_test.h>
namespace legacy {
TEST(foo, bar);
void other();
}
";
    check_refuses("over_refusal_sys_test_paste", over_sys_test, &[isys], "void other();");

    let over_assert_brace = "\
#ifdef DEBUG
#define CHECK(...) ((void)(__VA_ARGS__))
#else
#define CHECK(...) ((void)0)
#endif
struct T { int a; int b; bool operator==(const T&) const = default; };
namespace legacy {
void f(T x) { CHECK(x == T{1, 2}); }
void other();
}
";
    check_refuses("over_refusal_macro_braced_init", over_assert_brace, &[], "void other();");

    let over_assert_paren_brace = "\
#include <cassert>
struct T { int a; int b; bool operator==(const T&) const = default; };
namespace legacy {
void f(T x) { assert((x == T{1, 2})); }
void other();
}
";
    check_refuses(
        "over_refusal_assert_paren_braced_init",
        over_assert_paren_brace,
        &[],
        "void other();",
    );

    let over_data_dir = "\
namespace legacy {
const char* p = DATA_DIR;
void other();
}
";
    check_refuses(
        "over_refusal_cmdline_data_dir",
        over_data_dir,
        &["-DDATA_DIR=\"/tmp\"".into()],
        "void other();",
    );

    // WP-5275 lifts the WP-5217 `#ifdef min / #undef min / #endif` over-refusal
    // because `[cpp.undef]` guarantees `min` is undefined after `#endif` in
    // every configuration, while a conditional `#undef` still refuses.
    let undef_min_shim = "\
#ifdef min
#undef min
#endif
namespace legacy {
int min(int a, int b);
int x = min(1, 2);
void other();
}
";
    check_certifies(
        "ifdef_undef_min_shim_certifies",
        undef_min_shim,
        &[],
        "void other();",
        Some("legacy"),
    );

    let cond_undef_min = "\
#ifdef min
#ifdef EXTRA
#undef min
#endif
#endif
namespace legacy {
int min(int a, int b);
int x = min(1, 2);
void other();
}
";
    check_refuses("cond_undef_min_refuses", cond_undef_min, &[], "void other();");

    // --- Fact F pins ---
    // "A function-like macro is invoked only when `(` is the next raw token of
    // the same file; a directive line or the end of the file ends the search."
    let fact_f_dir_src = "\
#define F(x) 1
int F
#ifdef ALT
(2)
#endif
;
void other();
";
    check_certifies(
        "fact_f_directive_breaks_lparen_default",
        fact_f_dir_src,
        &[],
        "void other();",
        None,
    );
    check_certifies(
        "fact_f_directive_breaks_lparen_alt",
        fact_f_dir_src,
        &["-DALT".into()],
        "void other();",
        None,
    );

    let fact_f_eof_src = "\
#include \"factf_inc.h\"
(2);
void other();
";
    check_certifies("fact_f_file_end_breaks_lparen", fact_f_eof_src, &[], "void other();", None);
}

/// WP-5217: Rule E (entry uniqueness) refusals for unguarded, conditionally
/// entered, conditionally guarded, conditionally `#pragma once`, `#undef`-ed
/// guard, and pre-entry skipped `#include` headers, plus positives for
/// unconditionally entered guarded and `#pragma once` headers included again
/// later in the TU.
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_rule_e_entry_uniqueness() {
    let dir = scratch::scratch("wp5217-rule-e-entry-uniqueness");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let x_unguarded = "void a();\nvoid other();\n";
    let x_guarded = "#ifndef X_GUARD_H\n#define X_GUARD_H\nvoid a();\nvoid other();\n#endif\n";
    let y_reinc_x = "#include \"x_guarded.h\"\n";
    let x_cond_once = "#ifndef ALT\n#pragma once\n#endif\nvoid a();\nvoid other();\n";
    let x_cond_def = "#ifndef X_COND_H\n#ifndef ALT\n#define X_COND_H\n#endif\nvoid a();\nvoid other();\n#endif\n";
    let pos_guarded =
        "#ifndef POS_GUARD_H\n#define POS_GUARD_H\nvoid a();\nvoid other();\n#endif\n";
    let pos_once = "#pragma once\nvoid a();\nvoid other();\n";
    let pos_reinc = "#include \"pos_guarded.h\"\n";

    std::fs::write(dir.join("x_unguarded.h"), x_unguarded).unwrap();
    std::fs::write(dir.join("x_guarded.h"), x_guarded).unwrap();
    std::fs::write(dir.join("y_reinc_x.h"), y_reinc_x).unwrap();
    std::fs::write(dir.join("x_cond_once.h"), x_cond_once).unwrap();
    std::fs::write(dir.join("x_cond_def.h"), x_cond_def).unwrap();
    std::fs::write(dir.join("pos_guarded.h"), pos_guarded).unwrap();
    std::fs::write(dir.join("pos_once.h"), pos_once).unwrap();
    std::fs::write(dir.join("pos_reinc.h"), pos_reinc).unwrap();

    let check_refuses_in_hdr = |label: &str,
                                main_src: &str,
                                hdr_name: &str,
                                hdr_src: &str,
                                flag_sets: &[&[&str]]| {
        for &flags in flag_sets {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), main_src, flags);
            }
            for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                    with_front_end(dir.as_ref(), compat, flags, main_src, scope, |u| {
                        let top_got = u.at(after(main_src, "void top_keep();"));
                        let p_top = top_got.unwrap_or_else(|e| {
                            panic!("{label} {flags:?} {compat} {scope:?} top_keep: {e:?}")
                        });
                        assert_eq!(u.name(Some(p_top.opening)), None);
                        let hfile = u.file(hdr_name);
                        let got = u.check(hfile, before(hdr_src, "void other();"));
                        assert!(
                            got.is_err(),
                            "{label} {flags:?} {compat} {scope:?}: expected refusal in {hdr_name}, got {got:?}"
                        );
                    });
                }
            }
        }
    };

    // 1. Unguarded header entered live, then skipped `#include` under `#ifdef ALT`.
    let unguarded_skipped_src = "\
void top_keep();
#include \"x_unguarded.h\"
#ifdef ALT
namespace outer {
#include \"x_unguarded.h\"
}
#endif
";
    check_refuses_in_hdr(
        "unguarded_with_skipped_reinclude",
        unguarded_skipped_src,
        "x_unguarded.h",
        x_unguarded,
        &[&["-UALT"], &["-DALT"]],
    );

    // 2. Guarded header entered inside `#ifndef ALT`, plus skipped `#include "y_reinc_x.h"`
    //    which includes the same header inside `namespace outer`.
    let cond_entry_transitive_skipped_src = "\
void top_keep();
#ifndef ALT
#include \"x_guarded.h\"
#endif
#ifdef ALT
namespace outer {
#include \"y_reinc_x.h\"
}
#endif
";
    check_refuses_in_hdr(
        "cond_entry_with_transitive_skipped_reinclude",
        cond_entry_transitive_skipped_src,
        "x_guarded.h",
        x_guarded,
        &[&["-UALT"], &["-DALT"]],
    );

    // 3. Conditional `#pragma once` (`#ifndef ALT / #pragma once / #endif`) with second `#include`.
    let cond_pragma_once_src = "\
void top_keep();
#include \"x_cond_once.h\"
namespace outer {
#include \"x_cond_once.h\"
}
";
    check_refuses_in_hdr(
        "conditional_pragma_once",
        cond_pragma_once_src,
        "x_cond_once.h",
        x_cond_once,
        &[&["-UALT"], &["-DALT"]],
    );

    // 4. Guard macro `#define` nested inside an inner conditional (`#ifndef ALT`).
    let cond_guard_define_src = "\
void top_keep();
#include \"x_cond_def.h\"
namespace outer {
#include \"x_cond_def.h\"
}
";
    check_refuses_in_hdr(
        "conditional_guard_define",
        cond_guard_define_src,
        "x_cond_def.h",
        x_cond_def,
        &[&["-UALT"], &["-DALT"]],
    );

    // 5. `#ifdef ALT / #undef X_GUARD_H / #endif` between first and second `#include`.
    let undef_guard_src = "\
void top_keep();
#include \"x_guarded.h\"
#ifdef ALT
#undef X_GUARD_H
#endif
namespace outer {
#include \"x_guarded.h\"
}
";
    check_refuses_in_hdr(
        "undef_guard_between_includes",
        undef_guard_src,
        "x_guarded.h",
        x_guarded,
        &[&["-UALT"], &["-DALT"]],
    );

    // 6. Skipped `#include` of guarded header comes BEFORE the live entry `s0`.
    let skipped_before_live_src = "\
void top_keep();
#ifdef ALT
namespace outer {
#include \"x_guarded.h\"
}
#endif
#include \"x_guarded.h\"
";
    check_refuses_in_hdr(
        "skipped_include_before_live_entry",
        skipped_before_live_src,
        "x_guarded.h",
        x_guarded,
        &[&["-UALT"], &["-DALT"]],
    );

    // 7. Indirect conditional wrapper: `x_guarded.h` is included unconditionally
    // inside `wrap_x.h`, which is itself entered inside `#ifndef ALT`, with a
    // later live `#include "x_guarded.h"` inside `namespace outer`.
    std::fs::write(dir.join("wrap_x.h"), "#include \"x_guarded.h\"\n").unwrap();
    let indirect_cond_entry_src = "\
void top_keep();
#ifndef ALT
#include \"wrap_x.h\"
#endif
namespace outer {
#include \"x_guarded.h\"
}
";
    check_refuses_in_hdr(
        "indirect_conditional_wrapper_reentry",
        indirect_cond_entry_src,
        "x_guarded.h",
        x_guarded,
        &[&["-UALT"], &["-DALT"]],
    );

    // Positives: unconditional guarded header and unconditional `#pragma once` header
    // included again later in the TU still certify at member boundaries inside them.
    let pos_guarded_main = "\
#include \"pos_guarded.h\"
void mid();
#include \"pos_reinc.h\"
#include \"pos_guarded.h\"
";
    let pos_once_main = "\
#include \"pos_once.h\"
void mid();
#include \"pos_once.h\"
";
    for (label, main_src, hdr_name, hdr_src) in [
        (
            "positive_unconditional_guarded_reinclude",
            pos_guarded_main,
            "pos_guarded.h",
            pos_guarded,
        ),
        ("positive_unconditional_once_reinclude", pos_once_main, "pos_once.h", pos_once),
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), main_src, &[]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &[], main_src, scope, |u| {
                    let hfile = u.file(hdr_name);
                    let p = u.check(hfile, before(hdr_src, "void other();")).unwrap_or_else(|e| {
                        panic!("{label} {compat} {scope:?}: expected Ok in {hdr_name}, got {e:?}")
                    });
                    assert_eq!(p.opening, u.ast.tu);
                });
            }
        }
    }
}

/// WP-5217: a translation-unit-scope system header (`-isystem`) that
/// transitively includes a non-system (`-I`) header refuses with
/// `SystemIncludesUserText`, while including the user headers directly refuses
/// with `ConditionalArmChangesScope`.
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_tu_system_header_includes_user_text() {
    let dir = scratch::scratch("wp5217-sys-includes-user");
    let sys_dir = dir.join("sys");
    let usr_dir = dir.join("usr");
    std::fs::create_dir_all(&sys_dir).unwrap();
    std::fs::create_dir_all(&usr_dir).unwrap();
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    std::fs::write(sys_dir.join("wrap_open.h"), "#include \"user_open.h\"\n").unwrap();
    std::fs::write(sys_dir.join("wrap_close.h"), "#include \"user_close.h\"\n").unwrap();
    std::fs::write(usr_dir.join("user_open.h"), "#ifdef ALT\nnamespace shifted {\n#endif\n")
        .unwrap();
    std::fs::write(usr_dir.join("user_close.h"), "#ifdef ALT\n}\n#endif\n").unwrap();

    let isys = format!("-isystem{}", sys_dir.display());
    let iusr = format!("-I{}", usr_dir.display());

    let wrapped_src = "\
void keep1();
#include <wrap_open.h>
void a();
void other();
#include <wrap_close.h>
";
    for alt in ["-UALT", "-DALT"] {
        let flags = [isys.as_str(), iusr.as_str(), alt];
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), wrapped_src, &flags);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &flags, wrapped_src, scope, |u| {
                    let p_before = u.at(after(wrapped_src, "void keep1();")).unwrap_or_else(|e| {
                        panic!("sys_includes_user {alt} {compat} {scope:?} before: {e:?}")
                    });
                    assert_eq!(p_before.opening, u.ast.tu);
                    let got = u.at(before(wrapped_src, "void other();"));
                    if alt == "-UALT" {
                        assert_eq!(
                            got,
                            Err(R::SystemIncludesUserText),
                            "sys_includes_user {alt} {compat} {scope:?} after"
                        );
                    } else {
                        assert_eq!(
                            got,
                            Err(R::OpeningSpansFiles),
                            "sys_includes_user {alt} {compat} {scope:?} after"
                        );
                    }
                });
            }
        }
    }

    // Control: including the same user headers directly refuses with `ConditionalArmChangesScope`
    // under `-UALT` (and `OpeningSpansFiles` under `-DALT`).
    let direct_src = "\
void keep1();
#include \"user_open.h\"
void a();
void other();
#include \"user_close.h\"
";
    for alt in ["-UALT", "-DALT"] {
        let flags = [iusr.as_str(), alt];
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), direct_src, &flags);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &flags, direct_src, scope, |u| {
                    let p_before = u.at(after(direct_src, "void keep1();")).unwrap_or_else(|e| {
                        panic!("direct_control {alt} {compat} {scope:?} before: {e:?}")
                    });
                    assert_eq!(p_before.opening, u.ast.tu);
                    let got = u.at(before(direct_src, "void other();"));
                    if alt == "-UALT" {
                        assert!(
                            matches!(got, Err(R::ConditionalArmChangesScope { .. })),
                            "direct_control {alt} {compat} {scope:?} expected ConditionalArmChangesScope, got {got:?}"
                        );
                    } else {
                        assert_eq!(
                            got,
                            Err(R::OpeningSpansFiles),
                            "direct_control {alt} {compat} {scope:?} after"
                        );
                    }
                });
            }
        }
    }

    // Positive control: a TU-scope system header including another system header
    // (no non-system file) still certifies.
    std::fs::write(sys_dir.join("sys_inner.h"), "void sys_helper();\n").unwrap();
    std::fs::write(sys_dir.join("sys_outer.h"), "#include <sys_inner.h>\n").unwrap();
    let sys_only_src = "\
#include <sys_outer.h>
void a();
void other();
";
    let sys_flags = [isys.as_str(), iusr.as_str()];
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), sys_only_src, &sys_flags);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &sys_flags, sys_only_src, scope, |u| {
                let p = u.at(before(sys_only_src, "void other();")).unwrap_or_else(|e| {
                    panic!("sys_only {compat} {scope:?}: expected Ok, got {e:?}")
                });
                assert_eq!(p.opening, u.ast.tu);
            });
        }
    }
}

/// WP-5217: Rule E shield-point (`σ`) enforcement for pre-shield includes:
/// live and skipped includes before `#define G`, and self-include before a
/// trailing `#pragma once`, each paired with a one-line certifying control.
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_rule_e_preshield_leaks() {
    let dir = scratch::scratch("wp5217-rule-e-preshield");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    // 1. `include_before_guard_define_live` + certifying control (`#define` moved above `#include`).
    let d1 = dir.join("live_guard");
    std::fs::create_dir_all(&d1).unwrap();
    let xg_live = "#ifndef XG_H\n#include \"y.h\"\n#define XG_H\nvoid x1();\nvoid x2();\n#endif\n";
    let y_live = "#ifndef Y_H\n#define Y_H\nnamespace n {\n#include \"xg.h\"\n}\n#endif\n";
    let main_xg = "#include \"xg.h\"\nvoid keep0();\n";
    std::fs::write(d1.join("xg.h"), xg_live).unwrap();
    std::fs::write(d1.join("y.h"), y_live).unwrap();
    for &cc in &clangs {
        compile_with_clang(cc, &d1, main_xg, &[]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&d1, compat, &[], main_xg, scope, |u| {
                let xf = u.file("xg.h");
                assert!(
                    u.check(xf, before(xg_live, "void x2();")).is_err(),
                    "include_before_guard_define_live {compat} {scope:?}"
                );
            });
        }
    }
    let xg_live_ctrl =
        "#ifndef XG_H\n#define XG_H\n#include \"y.h\"\nvoid x1();\nvoid x2();\n#endif\n";
    std::fs::write(d1.join("xg.h"), xg_live_ctrl).unwrap();
    for &cc in &clangs {
        compile_with_clang(cc, &d1, main_xg, &[]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&d1, compat, &[], main_xg, scope, |u| {
                let xf = u.file("xg.h");
                let p = u.check(xf, before(xg_live_ctrl, "void x2();")).unwrap_or_else(|e| {
                    panic!("include_before_guard_define_live control {compat} {scope:?}: {e:?}")
                });
                assert_eq!(p.opening, u.ast.tu);
            });
        }
    }

    // 2. `include_before_guard_define_skipped` (both verbatim and pure-Rule-E pre-`#endif` query)
    //    + certifying control (`#define` moved above the skipped `#include`).
    let d2 = dir.join("skipped_guard");
    std::fs::create_dir_all(&d2).unwrap();
    let xg_skip = "#ifndef XG_H\n#ifdef ALT\n#include \"y.h\"\n#endif\n#define XG_H\nvoid x1();\nvoid x2();\n#endif\n";
    std::fs::write(d2.join("xg.h"), xg_skip).unwrap();
    std::fs::write(d2.join("y.h"), y_live).unwrap();
    for alt in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, &d2, main_xg, &[alt]);
        }
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&d2, compat, &["-UALT"], main_xg, scope, |u| {
                let xf = u.file("xg.h");
                assert!(
                    u.check(xf, before(xg_skip, "void x2();")).is_err(),
                    "include_before_guard_define_skipped {compat} {scope:?}"
                );
            });
        }
    }
    let xg_skip_pure = "#ifndef XG_H\nvoid x1();\nvoid x2();\n#ifdef ALT\n#include \"y.h\"\n#endif\n#define XG_H\n#endif\n";
    std::fs::write(d2.join("xg.h"), xg_skip_pure).unwrap();
    for alt in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, &d2, main_xg, &[alt]);
        }
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&d2, compat, &["-UALT"], main_xg, scope, |u| {
                let xf = u.file("xg.h");
                assert_eq!(
                    u.check(xf, before(xg_skip_pure, "void x2();")),
                    Err(R::ConditionalEntry { file: xf }),
                    "include_before_guard_define_skipped pure {compat} {scope:?}"
                );
            });
        }
    }
    let xg_skip_ctrl = "#ifndef XG_H\n#define XG_H\nvoid x1();\nvoid x2();\n#ifdef ALT\n#include \"y.h\"\n#endif\n#endif\n";
    std::fs::write(d2.join("xg.h"), xg_skip_ctrl).unwrap();
    for alt in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, &d2, main_xg, &[alt]);
        }
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&d2, compat, &["-UALT"], main_xg, scope, |u| {
                let xf = u.file("xg.h");
                let p = u.check(xf, before(xg_skip_ctrl, "void x2();")).unwrap_or_else(|e| {
                    panic!("include_before_guard_define_skipped control {compat} {scope:?}: {e:?}")
                });
                assert_eq!(p.opening, u.ast.tu);
            });
        }
    }

    // 3. `self_include_before_pragma_once` (both verbatim and pure-Rule-E pre-`#if` query)
    //    + certifying control (`#pragma once` moved to line 1).
    let d3 = dir.join("trailing_once");
    std::fs::create_dir_all(&d3).unwrap();
    let xo_trail = "#if defined(ALT) && !defined(INNER)\n#define INNER\nnamespace q {\n#include \"xo.h\"\n}\n#endif\nvoid x1();\nvoid x2();\n#pragma once\n";
    let once_main = "#include \"xo.h\"\nvoid keep0();\n";
    std::fs::write(d3.join("xo.h"), xo_trail).unwrap();
    for alt in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, &d3, once_main, &[alt]);
        }
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&d3, compat, &["-UALT"], once_main, scope, |u| {
                let xf = u.file("xo.h");
                assert!(
                    u.check(xf, before(xo_trail, "void x2();")).is_err(),
                    "self_include_before_pragma_once {compat} {scope:?}"
                );
            });
        }
    }
    let xo_pure = "void x1();\nvoid x2();\n#if defined(ALT) && !defined(INNER)\n#define INNER\nnamespace q {\n#include \"xo.h\"\n}\n#endif\n#pragma once\n";
    std::fs::write(d3.join("xo.h"), xo_pure).unwrap();
    for alt in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, &d3, once_main, &[alt]);
        }
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&d3, compat, &["-UALT"], once_main, scope, |u| {
                let xf = u.file("xo.h");
                assert_eq!(
                    u.check(xf, before(xo_pure, "void x2();")),
                    Err(R::ConditionalEntry { file: xf }),
                    "self_include_before_pragma_once pure {compat} {scope:?}"
                );
            });
        }
    }
    let xo_ctrl = "#pragma once\nvoid x1();\nvoid x2();\n#if defined(ALT) && !defined(INNER)\n#define INNER\nnamespace q {\n#include \"xo.h\"\n}\n#endif\n";
    std::fs::write(d3.join("xo.h"), xo_ctrl).unwrap();
    for alt in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, &d3, once_main, &[alt]);
        }
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(&d3, compat, &["-UALT"], once_main, scope, |u| {
                let xf = u.file("xo.h");
                let p = u.check(xf, before(xo_ctrl, "void x2();")).unwrap_or_else(|e| {
                    panic!("self_include_before_pragma_once control {compat} {scope:?}: {e:?}")
                });
                assert_eq!(p.opening, u.ast.tu);
            });
        }
    }
}

/// WP-5217: Rule E refusal tests and certifying controls for macro-form /
/// built-in `__FILE__` entry operands, main-file self-includes and open sites,
/// `#include_next` path directives, and digraph / line-spliced skipped includes.
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_rule_e_macro_builtin_main_and_directives() {
    let dir = scratch::scratch("wp5217-rule-e-macro-builtin-main");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let guarded_hdr = "#ifndef X_H\n#define X_H\nvoid x1();\nvoid x2();\n#endif\n";
    let unguarded_hdr = "void x1();\nvoid x2();\n";
    std::fs::write(dir.join("x.h"), guarded_hdr).unwrap();
    std::fs::write(dir.join("xu.h"), unguarded_hdr).unwrap();
    std::fs::write(dir.join("alt.h"), "void alt_only();\n").unwrap();
    std::fs::write(dir.join("wrap.h"), "namespace w {\n#include \"x.h\"\n}\n").unwrap();
    std::fs::write(dir.join("p.h"), "#ifndef P_H\n#define P_H\n#include \"x.h\"\n#endif\n")
        .unwrap();

    // Macro-form and `__FILE__` entry directives (E0), each with a certifying control.
    let e0_cases: &[(&str, &str, &str, &str, &str)] = &[
        (
            "entry_macro_operand_selected_by_ifdef",
            "#ifdef ALT\n#define HDR \"alt.h\"\n#else\n#define HDR \"x.h\"\n#endif\n#include HDR\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n",
            "#define HDR \"x.h\"\n#include HDR\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n",
            "x.h",
            "x.h",
        ),
        (
            "entry_macro_operand_one_level_up",
            "#ifdef ALT\n#define PH \"alt.h\"\n#else\n#define PH \"p.h\"\n#endif\n#include PH\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n",
            "#define PH \"p.h\"\n#include PH\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n",
            "x.h",
            "p.h",
        ),
        (
            "entry_macro_operand_nested_macro",
            "#ifdef ALT\n#define INNER \"alt.h\"\n#else\n#define INNER \"x.h\"\n#endif\n#define HDR INNER\n#include HDR\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n",
            "#define INNER \"x.h\"\n#define HDR INNER\n#include HDR\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n",
            "x.h",
            "x.h",
        ),
        (
            "entry_macro_operand_sole_site_unread_wrapper",
            "#ifdef ALT\n#define HDR \"wrap.h\"\n#else\n#define HDR \"x.h\"\n#endif\n#include HDR\nvoid keep0();\n",
            "#define HDR \"x.h\"\n#include HDR\nvoid keep0();\n",
            "x.h",
            "x.h",
        ),
        (
            "entry_builtin_file_operand_after_conditional_line",
            "#line 1 \"x.h\"\n#ifdef ALT\n#line 1 \"alt.h\"\n#endif\n#include __FILE__\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n",
            "#line 1 \"x.h\"\n#ifdef ALT\n#line 1 \"alt.h\"\n#endif\n#include \"x.h\"\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n",
            "x.h",
            "x.h",
        ),
        (
            "entry_fixed_macro_spelling_file_builtin",
            "#define SELF __FILE__\n#line 1 \"x.h\"\n#ifdef ALT\n#line 1 \"alt.h\"\n#endif\n#include SELF\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n",
            "#define SELF \"x.h\"\n#line 1 \"x.h\"\n#ifdef ALT\n#line 1 \"alt.h\"\n#endif\n#include SELF\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n",
            "x.h",
            "x.h",
        ),
    ];

    for &(label, bad_src, ctrl_src, query_hdr, refuse_hdr) in e0_cases {
        for alt in ["-UALT", "-DALT"] {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), bad_src, &[alt]);
                compile_with_clang(cc, dir.as_ref(), ctrl_src, &[alt]);
            }
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &["-UALT"], bad_src, scope, |u| {
                    let qf = u.file(query_hdr);
                    let rf = u.file(refuse_hdr);
                    assert_eq!(
                        u.check(qf, before(guarded_hdr, "void x2();")),
                        Err(R::ConditionalEntry { file: rf }),
                        "{label} {compat} {scope:?}"
                    );
                });
                with_front_end(dir.as_ref(), compat, &["-UALT"], ctrl_src, scope, |u| {
                    let qf = u.file(query_hdr);
                    let p = u
                        .check(qf, before(guarded_hdr, "void x2();"))
                        .unwrap_or_else(|e| panic!("{label} control {compat} {scope:?}: {e:?}"));
                    assert_eq!(p.opening, u.ast.tu);
                });
            }
        }
    }

    // Main-file self-includes and main-file before skipped `#include`, with certifying controls.
    let main_cases: &[(&str, &str, &str)] = &[
        (
            "main_file_self_include_by_file_macro",
            "void keep0(); void x2();\n#if defined(ALT) && !defined(INNER)\n#define INNER\nnamespace outer {\n#include __FILE__\n}\n#endif\n",
            "void keep0(); void x2();\n#if defined(ALT) && !defined(INNER)\n#define INNER\nnamespace outer {\n}\n#endif\n",
        ),
        (
            "main_file_self_include_by_name",
            "void keep0(); void x2();\n#if defined(ALT) && !defined(INNER)\n#define INNER\nnamespace outer {\n#include \"unit.cpp\"\n}\n#endif\n",
            "void keep0(); void x2();\n#if defined(ALT) && !defined(INNER)\n#define INNER\nnamespace outer {\n}\n#endif\n",
        ),
        (
            "main_file_before_skipped_include",
            "void keep0(); void x2();\n#ifdef ALT\n#define ALT_HDR \"alt.h\"\n#include ALT_HDR\n#endif\n",
            "void keep0(); void x2();\n#ifdef ALT\n#endif\n",
        ),
    ];

    for &(label, bad_src, ctrl_src) in main_cases {
        // Ensure `unit.cpp` exists on disk before `compile_with_clang` compiles `check.cpp`
        // for `main_file_self_include_by_name` under `-DALT`.
        std::fs::write(dir.join("unit.cpp"), bad_src).unwrap();
        for alt in ["-UALT", "-DALT"] {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), bad_src, &[alt]);
                compile_with_clang(cc, dir.as_ref(), ctrl_src, &[alt]);
            }
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &["-UALT"], bad_src, scope, |u| {
                    assert_eq!(
                        u.at(before(bad_src, "void x2();")),
                        Err(R::ConditionalEntry { file: u.main }),
                        "{label} -UALT {compat} {scope:?}"
                    );
                });
                with_front_end(dir.as_ref(), compat, &["-UALT"], ctrl_src, scope, |u| {
                    let p = u
                        .at(before(ctrl_src, "void x2();"))
                        .unwrap_or_else(|e| panic!("{label} control {compat} {scope:?}: {e:?}"));
                    assert_eq!(p.opening, u.ast.tu);
                });
            }
        }
    }

    // `#include_next` path directive (E0) + certifying control.
    let dir_a = dir.join("inc_a");
    let dir_b = dir.join("inc_b");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();
    let wa = "#ifndef W_A\n#define W_A\nvoid from_a();\n#include_next <w.h>\n#endif\n";
    let wb = "void x1();\nvoid x2();\n";
    std::fs::write(dir_a.join("w.h"), wa).unwrap();
    std::fs::write(dir_b.join("w.h"), wb).unwrap();
    let inc_next_src = "#ifdef ALT\n#include <w.h>\n#else\n#include \"inc_b/w.h\"\n#endif\nvoid keep0();\nnamespace outer { void keep1();\n#include \"inc_b/w.h\"\n}\n";
    let ia = format!("-I{}", dir_a.display());
    let ib = format!("-I{}", dir_b.display());
    for alt in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), inc_next_src, &[ia.as_str(), ib.as_str(), alt]);
        }
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(
                dir.as_ref(),
                compat,
                &[ia.as_str(), ib.as_str(), "-DALT"],
                inc_next_src,
                scope,
                |u| {
                    let wbf = u.file("inc_b/w.h");
                    assert!(
                        u.check(wbf, before(wb, "void x2();")).is_err(),
                        "include_next_path_directive {compat} {scope:?}"
                    );
                },
            );
        }
    }
    let inc_next_sole = "#include <w.h>\nvoid keep0();\n";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), inc_next_sole, &[ia.as_str(), ib.as_str()]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(
                dir.as_ref(),
                compat,
                &[ia.as_str(), ib.as_str()],
                inc_next_sole,
                scope,
                |u| {
                    let wbf = u.file("inc_b/w.h");
                    assert_eq!(
                        u.check(wbf, before(wb, "void x2();")),
                        Err(R::ConditionalEntry { file: wbf }),
                        "include_next_path_directive sole {compat} {scope:?}"
                    );
                },
            );
        }
    }
    let inc_next_ctrl = "#include \"inc_b/w.h\"\nvoid keep0();\n";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &[], inc_next_ctrl, scope, |u| {
                let wbf = u.file("inc_b/w.h");
                let p = u.check(wbf, before(wb, "void x2();")).unwrap_or_else(|e| {
                    panic!("include_next_path_directive control {compat} {scope:?}: {e:?}")
                });
                assert_eq!(p.opening, u.ast.tu);
            });
        }
    }

    // Skipped `#include` spelled with digraph `%:` or Phase-2 line splice `#inc\\\nlude`,
    // tested both with `#undef X_H` on `x.h` and standalone on unguarded `xu.h`.
    let spelling_cases: &[(&str, &str, &str, &str, &str)] = &[
        (
            "skipped_include_digraph_spelling",
            "#include \"x.h\"\nvoid keep0();\nnamespace outer { void keep1();\n#ifdef ALT\n#undef X_H\n%:include \"x.h\"\n#endif\n}\n",
            "#include \"x.h\"\nvoid keep0();\nnamespace outer { void keep1();\n#ifdef ALT\n#endif\n}\n",
            "x.h",
            guarded_hdr,
        ),
        (
            "skipped_include_digraph_spelling_unguarded",
            "#include \"xu.h\"\nvoid keep0();\n#ifdef ALT\n#define ALT_HDR \"alt.h\"\n%:include ALT_HDR\n#endif\n",
            "#include \"xu.h\"\nvoid keep0();\n#ifdef ALT\n#endif\n",
            "xu.h",
            unguarded_hdr,
        ),
        (
            "skipped_include_spliced_spelling",
            "#include \"x.h\"\nvoid keep0();\nnamespace outer { void keep1();\n#ifdef ALT\n#undef X_H\n#inc\\\nlude \"x.h\"\n#endif\n}\n",
            "#include \"x.h\"\nvoid keep0();\nnamespace outer { void keep1();\n#ifdef ALT\n#endif\n}\n",
            "x.h",
            guarded_hdr,
        ),
        (
            "skipped_include_spliced_spelling_unguarded",
            "#include \"xu.h\"\nvoid keep0();\n#ifdef ALT\n#define ALT_HDR \"alt.h\"\n#inc\\\nlude ALT_HDR\n#endif\n",
            "#include \"xu.h\"\nvoid keep0();\n#ifdef ALT\n#endif\n",
            "xu.h",
            unguarded_hdr,
        ),
    ];

    for &(label, bad_src, ctrl_src, hdr_name, hdr_src) in spelling_cases {
        for alt in ["-UALT", "-DALT"] {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), bad_src, &[alt]);
                compile_with_clang(cc, dir.as_ref(), ctrl_src, &[alt]);
            }
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &["-UALT"], bad_src, scope, |u| {
                    let hf = u.file(hdr_name);
                    assert_eq!(
                        u.check(hf, before(hdr_src, "void x2();")),
                        Err(R::ConditionalEntry { file: hf }),
                        "{label} -UALT {compat} {scope:?}"
                    );
                });
                with_front_end(dir.as_ref(), compat, &["-UALT"], ctrl_src, scope, |u| {
                    let hf = u.file(hdr_name);
                    let p = u
                        .check(hf, before(hdr_src, "void x2();"))
                        .unwrap_or_else(|e| panic!("{label} control {compat} {scope:?}: {e:?}"));
                    assert_eq!(p.opening, u.ast.tu);
                });
            }
        }
    }
}

/// WP-5217: Rule E refusal tests and certifying controls for live system-header
/// re-entry, parent conditional `#pragma once` / tested parent guard,
/// `__has_include` arm entry, `#import` on unguarded files, forced / `-imacros`
/// / prefix entries, skipped-then-live, X-macro two-scope files, unguarded
/// files before skipped includes, and conditional entry with sibling arm include.
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_rule_e_parents_prefix_and_entries() {
    type SingleTuCase<'a> = (&'a str, &'a str, &'a str, &'a str, &'a str, &'a [&'a str]);
    let dir = scratch::scratch("wp5217-rule-e-parents-prefix");
    let sys_dir = dir.join("sys");
    std::fs::create_dir_all(&sys_dir).unwrap();
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let guarded_hdr = "#ifndef X_H\n#define X_H\nvoid x1();\nvoid x2();\n#endif\n";
    let unguarded_hdr = "void x1();\nvoid x2();\n";
    let once_hdr = "#pragma once\nvoid x1();\nvoid x2();\n";
    std::fs::write(dir.join("x.h"), guarded_hdr).unwrap();
    std::fs::write(dir.join("xu.h"), unguarded_hdr).unwrap();
    std::fs::write(dir.join("xo.h"), once_hdr).unwrap();
    std::fs::write(dir.join("alt.h"), "void alt_only();\n").unwrap();
    std::fs::write(dir.join("pre.h"), "#include \"x.h\"\n").unwrap();
    std::fs::write(dir.join("ops.def"), "OP(add)\nOP(sub)\n").unwrap();

    // 1. `system_header_reenters_user_file_live` (both unguarded live re-entry and
    //    guarded conditional-entry with live guard-skipped system-header site).
    std::fs::write(sys_dir.join("sysre.h"), "namespace sysns {\n#include \"xu.h\"\n}\n").unwrap();
    std::fs::write(sys_dir.join("sysre_g.h"), "namespace sysns {\n#include \"x.h\"\n}\n").unwrap();
    let isys = format!("-isystem{}", sys_dir.display());
    let sys_live_src = "#include \"xu.h\"\nvoid keep0();\n#include <sysre.h>\n";
    let sys_live_ctrl = "#include \"xu.h\"\nvoid keep0();\n";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), sys_live_src, &[isys.as_str()]);
        compile_with_clang(cc, dir.as_ref(), sys_live_ctrl, &[isys.as_str()]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &[isys.as_str()], sys_live_src, scope, |u| {
                let xf = u.file("xu.h");
                assert!(
                    u.check(xf, before(unguarded_hdr, "void x2();")).is_err(),
                    "system_header_reenters_user_file_live {compat} {scope:?}"
                );
            });
            with_front_end(dir.as_ref(), compat, &[isys.as_str()], sys_live_ctrl, scope, |u| {
                let xf = u.file("xu.h");
                let p = u.check(xf, before(unguarded_hdr, "void x2();")).unwrap();
                assert_eq!(p.opening, u.ast.tu);
            });
        }
    }
    let sys_live_guarded =
        "#ifndef ALT\n#include \"x.h\"\n#endif\nvoid keep0();\n#include <sysre_g.h>\n";
    let sys_live_guarded_ctrl = "#include \"x.h\"\nvoid keep0();\n#include <sysre_g.h>\n";
    for alt in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), sys_live_guarded, &[isys.as_str(), alt]);
            compile_with_clang(cc, dir.as_ref(), sys_live_guarded_ctrl, &[isys.as_str(), alt]);
        }
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(
                dir.as_ref(),
                compat,
                &[isys.as_str(), "-UALT"],
                sys_live_guarded,
                scope,
                |u| {
                    let xf = u.file("x.h");
                    assert_eq!(
                        u.check(xf, before(guarded_hdr, "void x2();")),
                        Err(R::ConditionalEntry { file: xf }),
                        "system_header_reenters_user_file_live guarded {compat} {scope:?}"
                    );
                },
            );
            with_front_end(
                dir.as_ref(),
                compat,
                &[isys.as_str(), "-UALT"],
                sys_live_guarded_ctrl,
                scope,
                |u| {
                    let xf = u.file("x.h");
                    let p = u.check(xf, before(guarded_hdr, "void x2();")).unwrap();
                    assert_eq!(p.opening, u.ast.tu);
                },
            );
        }
    }

    // 2. `parent_conditional_once_self_include_before_child` + control.
    let p_cond_once = "#ifndef ALT\n#pragma once\n#endif\n#ifndef P_INNER\n#define P_INNER\nnamespace q {\n#include \"p_once.h\"\n}\n#endif\n#include \"x.h\"\n";
    let p_uncond_once = "#pragma once\n#ifndef P_INNER\n#define P_INNER\nnamespace q {\n#include \"p_once_ok.h\"\n}\n#endif\n#include \"x.h\"\n";
    std::fs::write(dir.join("p_once.h"), p_cond_once).unwrap();
    std::fs::write(dir.join("p_once_ok.h"), p_uncond_once).unwrap();
    let p_once_main = "#include \"p_once.h\"\nvoid keep0();\n#include \"x.h\"\n";
    let p_once_ctrl = "#include \"p_once_ok.h\"\nvoid keep0();\n#include \"x.h\"\n";
    for alt in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), p_once_main, &[alt]);
            compile_with_clang(cc, dir.as_ref(), p_once_ctrl, &[alt]);
        }
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &["-UALT"], p_once_main, scope, |u| {
                let xf = u.file("x.h");
                let pf = u.file("p_once.h");
                assert_eq!(
                    u.check(xf, before(guarded_hdr, "void x2();")),
                    Err(R::ConditionalEntry { file: pf }),
                    "parent_conditional_once_self_include_before_child {compat} {scope:?}"
                );
            });
            with_front_end(dir.as_ref(), compat, &["-UALT"], p_once_ctrl, scope, |u| {
                let xf = u.file("x.h");
                let p = u.check(xf, before(guarded_hdr, "void x2();")).unwrap_or_else(|e| {
                    panic!("parent_conditional_once control {compat} {scope:?}: {e:?}")
                });
                assert_eq!(p.opening, u.ast.tu);
            });
        }
    }

    // 3. `parent_guard_tested_elsewhere` + control.
    let p_tested = "#ifndef P_TESTED_H\n#define P_TESTED_H\n#include \"x.h\"\n#endif\n";
    std::fs::write(dir.join("p_tested.h"), p_tested).unwrap();
    let p_tested_main = "#include \"p_tested.h\"\n#ifdef P_TESTED_H\nvoid keep0();\n#endif\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n";
    let p_tested_ctrl = "#include \"p_tested.h\"\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n";
    for flag in ["-UP_TESTED_H", "-DP_TESTED_H"] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), p_tested_main, &[flag]);
        }
    }
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), p_tested_ctrl, &[]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &[], p_tested_main, scope, |u| {
                let xf = u.file("x.h");
                assert_eq!(
                    u.check(xf, before(guarded_hdr, "void x2();")),
                    Err(R::ConditionalEntry { file: xf }),
                    "parent_guard_tested_elsewhere {compat} {scope:?}"
                );
            });
            with_front_end(dir.as_ref(), compat, &[], p_tested_ctrl, scope, |u| {
                let xf = u.file("x.h");
                let p = u.check(xf, before(guarded_hdr, "void x2();")).unwrap();
                assert_eq!(p.opening, u.ast.tu);
            });
        }
    }

    // 4. `has_include_arm_entry`, `import_site_on_unguarded_file`,
    //    `first_site_skipped_later_live`, `unguarded_file_before_skipped_include`,
    //    `conditional_entry_with_sibling_arm_include` — each with certifying control.
    let single_tu_cases: &[SingleTuCase<'_>] = &[
        (
            "has_include_arm_entry",
            "#if __has_include(\"alt_missing.h\")\n#include \"alt_missing.h\"\n#else\n#include \"x.h\"\n#endif\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n",
            "#include \"x.h\"\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n",
            "x.h",
            guarded_hdr,
            &[],
        ),
        (
            "import_site_on_unguarded_file",
            "#ifdef ALT\n#import \"xu.h\"\n#else\n#include \"xu.h\"\n#endif\nvoid keep0();\nnamespace outer { void keep1();\n#ifdef ALT\n#include \"xu.h\"\n#else\n#import \"xu.h\"\n#endif\n}\n",
            "#include \"xo.h\"\nvoid keep0();\nnamespace outer { void keep1();\n#import \"xo.h\"\n}\n",
            "xu.h",
            unguarded_hdr,
            &["-UALT"],
        ),
        (
            "first_site_skipped_later_live",
            "namespace early {\n#ifdef ALT\n#include \"x.h\"\n#endif\n}\n#include \"x.h\"\nvoid keep0();\n",
            "namespace early {\n#ifdef ALT\n#endif\n}\n#include \"x.h\"\nvoid keep0();\n",
            "x.h",
            guarded_hdr,
            &["-UALT"],
        ),
        (
            "unguarded_file_before_skipped_include",
            "#include \"xu.h\"\nvoid keep0();\n#ifdef ALT\n#define ALT_HDR \"alt.h\"\n#include ALT_HDR\n#endif\n",
            "#include \"xo.h\"\nvoid keep0();\n#ifdef ALT\n#define ALT_HDR \"alt.h\"\n#include ALT_HDR\n#endif\n",
            "xu.h",
            unguarded_hdr,
            &["-UALT"],
        ),
        (
            "conditional_entry_with_sibling_arm_include",
            "#ifdef ALT\n#define ALT_HDR \"alt.h\"\n#include ALT_HDR\n#else\n#include \"x.h\"\n#endif\nvoid keep0();\n",
            "#ifdef ALT\n#else\n#include \"x.h\"\n#endif\nvoid keep0();\n",
            "x.h",
            guarded_hdr,
            &["-UALT"],
        ),
    ];

    for &(label, bad_src, ctrl_src, bad_hdr, bad_hdr_src, flags) in single_tu_cases {
        let ctrl_hdr = if bad_hdr == "xu.h" { "xo.h" } else { bad_hdr };
        let ctrl_hdr_src = if bad_hdr == "xu.h" { once_hdr } else { bad_hdr_src };
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), bad_src, flags);
            compile_with_clang(cc, dir.as_ref(), ctrl_src, flags);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, flags, bad_src, scope, |u| {
                    let hf = u.file(bad_hdr);
                    let got = u.check(hf, before(bad_hdr_src, "void x2();"));
                    if label == "import_site_on_unguarded_file" {
                        assert!(
                            matches!(got, Err(R::OutsideIncludeGuard | R::ConditionalEntry { .. })),
                            "{label} {compat} {scope:?}: got {got:?}"
                        );
                    } else {
                        assert_eq!(
                            got,
                            Err(R::ConditionalEntry { file: hf }),
                            "{label} {compat} {scope:?}"
                        );
                    }
                });
                with_front_end(dir.as_ref(), compat, flags, ctrl_src, scope, |u| {
                    let hf = u.file(ctrl_hdr);
                    let p = u
                        .check(hf, before(ctrl_hdr_src, "void x2();"))
                        .unwrap_or_else(|e| panic!("{label} control {compat} {scope:?}: {e:?}"));
                    assert_eq!(p.opening, u.ast.tu);
                });
            }
        }
    }

    // 5. `forced_include_entry_with_second_site`, `imacros_guard_with_second_site`,
    //    and `prefix_entry_with_second_site`, each with a certifying control.
    let second_site_main = "void keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n";
    let second_site_ctrl =
        "#include \"x.h\"\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n";
    let x_path = dir.join("x.h").to_string_lossy().into_owned();
    let pre_path = dir.join("pre.h").to_string_lossy().into_owned();
    let prefix_cases: &[(&str, &[&str], bool)] = &[
        ("forced_include_entry_with_second_site", &["-include", x_path.as_str()], true),
        ("imacros_guard_with_second_site", &["-imacros", x_path.as_str()], false),
        ("prefix_entry_with_second_site", &["-include", pre_path.as_str()], true),
    ];
    for &(label, flags, expect_cond_entry) in prefix_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), second_site_main, flags);
            compile_with_clang(cc, dir.as_ref(), second_site_ctrl, &[]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, flags, second_site_main, scope, |u| {
                    let xf = u.file("x.h");
                    let got = u.check(xf, before(guarded_hdr, "void x2();"));
                    if expect_cond_entry {
                        assert_eq!(
                            got,
                            Err(R::ConditionalEntry { file: xf }),
                            "{label} {compat} {scope:?}"
                        );
                    } else {
                        assert!(got.is_err(), "{label} {compat} {scope:?}: expected refusal");
                    }
                });
                with_front_end(dir.as_ref(), compat, &[], second_site_ctrl, scope, |u| {
                    let xf = u.file("x.h");
                    let p = u.check(xf, before(guarded_hdr, "void x2();")).unwrap();
                    assert_eq!(p.opening, u.ast.tu);
                });
            }
        }
    }

    // 6. `xmacro_file_two_scopes` + certifying control (`xmacro_file_single_site`).
    let xmacro_two = "#define OP(n) void n();\n#include \"ops.def\"\n#undef OP\nnamespace tags {\n#define OP(n) struct n##_tag {};\n#include \"ops.def\"\n#undef OP\n}\n";
    let xmacro_one = "#define OP(n) void n();\n#include \"ops.def\"\n";
    let ops_src = "OP(add)\nOP(sub)\n";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), xmacro_two, &[]);
        compile_with_clang(cc, dir.as_ref(), xmacro_one, &[]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &[], xmacro_two, scope, |u| {
                let of = u.file("ops.def");
                assert!(
                    u.check(of, before(ops_src, "OP(sub)")).is_err(),
                    "xmacro_file_two_scopes {compat} {scope:?}"
                );
            });
            with_front_end(dir.as_ref(), compat, &[], xmacro_one, scope, |u| {
                let of = u.file("ops.def");
                let p = u.check(of, before(ops_src, "OP(sub)")).unwrap_or_else(|e| {
                    panic!("xmacro_file_single_site {compat} {scope:?}: {e:?}")
                });
                assert_eq!(p.opening, u.ast.tu);
            });
        }
    }
}

/// WP-5217: Rule E certifying positives (horizon, symlink `#pragma once`,
/// self-include after shield, single-site conditional, main file with no open
/// site) and explicit assumption pins for A2'(i) and A4.
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_rule_e_certify_and_assumption_pins() {
    let dir = scratch::scratch("wp5217-rule-e-certify-pins");
    let sys_dir = dir.join("sys");
    std::fs::create_dir_all(&sys_dir).unwrap();
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let guarded_hdr = "#ifndef X_H\n#define X_H\nvoid x1();\nvoid x2();\n#endif\n";
    let once_hdr = "#pragma once\nvoid x1();\nvoid x2();\n";
    let self_hdr = "#ifndef XS_H\n#define XS_H\nnamespace inner {\n#include \"xs.h\"\n}\nvoid x1();\nvoid x2();\n#endif\n";
    let unguarded_hdr = "void x1();\nvoid x2();\n";
    std::fs::write(dir.join("x.h"), guarded_hdr).unwrap();
    std::fs::write(dir.join("xo.h"), once_hdr).unwrap();
    std::fs::write(dir.join("xs.h"), self_hdr).unwrap();
    std::fs::write(dir.join("xu.h"), unguarded_hdr).unwrap();
    std::fs::write(
        dir.join("unread.h"),
        "#undef X_H\nnamespace unread_ns {\n#include \"x.h\"\n}\n",
    )
    .unwrap();
    std::fs::write(
        sys_dir.join("sysre.h"),
        "#ifdef ALT\nnamespace sysns {\n#include \"xu.h\"\n}\n#endif\n",
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("xo.h"), dir.join("link.h")).unwrap();

    let cert_hdr_cases: &[(&str, &str, &str, &str, &[&str])] = &[
        (
            "guarded_header_before_conditional_system_include",
            "#include \"x.h\"\n#ifdef _WIN32\n#include <windows.h>\n#endif\nvoid keep0();\n#include \"x.h\"\n",
            "x.h",
            guarded_hdr,
            &[],
        ),
        (
            "once_header_before_conditional_system_include",
            "#include \"xo.h\"\n#ifdef _WIN32\n#include <windows.h>\n#endif\nvoid keep0();\n#include \"xo.h\"\n",
            "xo.h",
            once_hdr,
            &[],
        ),
        (
            "guarded_header_before_main_file_self_include",
            "#include \"x.h\"\nvoid keep0();\n#if defined(ALT) && !defined(INNER)\n#define INNER\nnamespace outer {\n#include __FILE__\n}\n#endif\n",
            "x.h",
            guarded_hdr,
            &["-UALT"],
        ),
        (
            "guarded_header_included_twice",
            "#include \"x.h\"\nvoid keep0();\nnamespace outer { void keep1();\n#include \"x.h\"\n}\n",
            "x.h",
            guarded_hdr,
            &[],
        ),
        #[cfg(unix)]
        (
            "once_header_second_site_through_symlink",
            "#include \"xo.h\"\nvoid keep0();\nnamespace outer { void keep1();\n#include \"link.h\"\n}\n",
            "xo.h",
            once_hdr,
            &[],
        ),
        (
            "self_include_after_guard_define",
            "#include \"xs.h\"\nvoid keep0();\n",
            "xs.h",
            self_hdr,
            &[],
        ),
        (
            "conditional_entry_single_site_no_open_site",
            "#ifndef ALT\n#include \"x.h\"\n#endif\nvoid keep0();\n",
            "x.h",
            guarded_hdr,
            &["-UALT"],
        ),
    ];

    for &(label, main_src, hdr_name, hdr_src, flags) in cert_hdr_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), main_src, flags);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, flags, main_src, scope, |u| {
                    let hf = u.file(hdr_name);
                    let p = u.check(hf, before(hdr_src, "void x2();")).unwrap_or_else(|e| {
                        panic!("{label} {compat} {scope:?}: expected Ok, got {e:?}")
                    });
                    assert_eq!(p.opening, u.ast.tu);
                });
            }
        }
    }

    // `main_file_no_open_site`: main file with no open sites certifies.
    let main_clean = "#include \"x.h\"\nvoid keep0();\nvoid x2();\n";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), main_clean, &[]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &[], main_clean, scope, |u| {
                let p = u
                    .at(before(main_clean, "void x2();"))
                    .unwrap_or_else(|e| panic!("main_file_no_open_site {compat} {scope:?}: {e:?}"));
                assert_eq!(p.opening, u.ast.tu);
            });
        }
    }

    // Assumption pin (A2' i): "a system header whose skipped arm includes a
    // user file is outside A2' (i)".
    let isys = format!("-isystem{}", sys_dir.display());
    let pin_sys_skipped_src = "#include \"xu.h\"\nvoid keep0();\n#include <sysre.h>\n";
    for alt in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), pin_sys_skipped_src, &[isys.as_str(), alt]);
        }
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(
                dir.as_ref(),
                compat,
                &[isys.as_str(), "-UALT"],
                pin_sys_skipped_src,
                scope,
                |u| {
                    let xf = u.file("xu.h");
                    let p = u.check(xf, before(unguarded_hdr, "void x2();")).unwrap_or_else(|e| {
                        panic!(
                            "pin_system_header_skipped_arm_includes_user_file {compat} {scope:?}: {e:?}"
                        )
                    });
                    assert_eq!(p.opening, u.ast.tu);
                },
            );
        }
    }

    // WP-5271 closes the A4 gap for literal skipped `#include "unread.h"`:
    // transitive lexing reads `unread.h`, sees `#undef X_H`, and refuses.
    let literal_unread_undef_src =
        "#include \"x.h\"\nvoid keep0();\n#ifdef ALT\n#include \"unread.h\"\n#endif\n";
    // Assumption pin (A4): a truly unread file (computed `#include UNREAD_HDR`)
    // that `#undef`s a guard and re-includes the header remains outside A4.
    let pin_unread_undef_src = "#include \"x.h\"\nvoid keep0();\n#ifdef ALT\n#define UNREAD_HDR \"unread.h\"\n#include UNREAD_HDR\n#endif\n";
    for src in [literal_unread_undef_src, pin_unread_undef_src] {
        for alt in ["-UALT", "-DALT"] {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), src, &[alt]);
            }
        }
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-UALT"],
                literal_unread_undef_src,
                scope,
                |u| {
                    let xf = u.file("x.h");
                    assert_eq!(
                        u.check(xf, before(guarded_hdr, "void x2();")),
                        Err(R::ConditionalEntry { file: xf }),
                        "literal_unread_file_undefs_guard {compat} {scope:?}"
                    );
                },
            );
            with_front_end(dir.as_ref(), compat, &["-UALT"], pin_unread_undef_src, scope, |u| {
                let xf = u.file("x.h");
                let p = u.check(xf, before(guarded_hdr, "void x2();")).unwrap_or_else(|e| {
                    panic!("pin_unread_file_undefs_guard {compat} {scope:?}: {e:?}")
                });
                assert_eq!(p.opening, u.ast.tu);
            });
        }
    }
}

/// WP-5217: Rule E2 does not treat `#pragma once` in a non-header main file as
/// a shield (mirroring `kiln_pp` / clang's `main_is_header` rule), while an
/// included header's `#pragma once`, a sound macro guard, and a `-x c++-header`
/// main file still shield.
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_rule_e_main_file_pragma_once_self_include() {
    let dir = scratch::scratch("wp5217-main-pragma-once");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let re_hdr = "\
#if defined(ALT) && !defined(INNER)
#define INNER
namespace outer {
#include \"unit.cpp\"
}
#endif
";
    std::fs::write(dir.join("re.h"), re_hdr).unwrap();

    let by_name = "\
#pragma once
void keep0();
void x2();
#if defined(ALT) && !defined(INNER)
#define INNER
namespace outer {
#include \"unit.cpp\"
}
#endif
";
    let by_file = "\
#pragma once
void keep0();
void x2();
#if defined(ALT) && !defined(INNER)
#define INNER
namespace outer {
#include __FILE__
}
#endif
";
    let via_hdr = "\
#pragma once
void keep0();
void x2();
#include \"re.h\"
";

    for (label, src) in [
        ("main_file_pragma_once_self_include_by_name", by_name),
        ("main_file_pragma_once_self_include_by_file", by_file),
        ("main_file_pragma_once_self_include_via_header", via_hdr),
    ] {
        std::fs::write(dir.join("unit.cpp"), src).unwrap();
        for alt in ["-UALT", "-DALT"] {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), src, &[alt]);
            }
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &["-UALT"], src, scope, |u| {
                    assert_eq!(
                        u.at(before(src, "void x2();")),
                        Err(R::ConditionalEntry { file: u.main }),
                        "{label} -UALT {compat} {scope:?}"
                    );
                });
            }
        }
    }

    // Control 1: `#pragma once` in an included header still shields a skipped self-include.
    let inc_once_hdr = "\
#pragma once
void keep0();
void x2();
#if defined(ALT) && !defined(INNER)
#define INNER
namespace outer {
#include \"inc_once.h\"
}
#endif
";
    std::fs::write(dir.join("inc_once.h"), inc_once_hdr).unwrap();
    let inc_once_main = "#include \"inc_once.h\"\nvoid after_inc();\n";
    for alt in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), inc_once_main, &[alt]);
        }
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &["-UALT"], inc_once_main, scope, |u| {
                let hf = u.file("inc_once.h");
                let p = u.check(hf, before(inc_once_hdr, "void x2();")).unwrap_or_else(|e| {
                    panic!("included_header_pragma_once_control {compat} {scope:?}: {e:?}")
                });
                assert_eq!(p.opening, u.ast.tu);
            });
        }
    }

    // Control 2: when `PpOptions::main_is_header` is set (header compilation),
    // `kiln_pp` honors `#pragma once` in the main file and records it in `pp.onces()`.
    for alt in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), by_file, &["-x", "c++-header", alt]);
        }
    }
    for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
        let sm = SourceManager::new();
        let i = Arc::new(Interner::new());
        let main = sm.add_virtual("main_hdr.hpp", by_file.to_owned()).unwrap();
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink);
        let opts = ParseOptions { std: Std::Cxx20, decl_extents: true, ..Default::default() };
        let mut po = PpOptions::new(Std::Cxx20);
        po.pp_record = true;
        po.pp_record_scope = scope;
        po.main_is_header = true;
        let mut pp = Preprocessor::new(&sm, &engine, &i, po);
        pp.enter_main_file(main);
        let (tu, pp) = kiln_parse::parse_preprocessed(
            pp,
            Arc::clone(&i),
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        let rec = pp.record().unwrap();
        let p = placement_admissible(
            &tu.ast,
            &sm,
            rec,
            main,
            u32::try_from(before(by_file, "void x2();")).unwrap(),
        )
        .unwrap_or_else(|e| panic!("main_is_header_pragma_once_positive {scope:?}: {e:?}"));
        assert_eq!(p.opening, tu.ast.tu);
    }
}

/// WP-5217: Rule E excludes a prior `Known` include site that is provably dead
/// in every configuration (`#define G` unconditionally before a whole-file
/// `NotTaken` `#ifndef G` / `#if !defined(G)` instance), while refusing when
/// `#define G` or `#undef G` is conditional.
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_rule_e_provably_dead_prior_instance() {
    let dir = scratch::scratch("wp5217-rule-e-dead-prior");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let dead_g_hdr = "\
#ifndef DEAD_G
#define DEAD_G
void h0();
void h1();
#endif
";
    let dead_g_ifnot_hdr = "\
#if !defined(DEAD_G2)
#define DEAD_G2
void h0();
void h1();
#endif
";
    std::fs::write(dir.join("dead_g.h"), dead_g_hdr).unwrap();
    std::fs::write(dir.join("dead_g_ifnot.h"), dead_g_ifnot_hdr).unwrap();

    // Positives: unconditional `#define G` -> dead `#include` -> `#undef G` -> live `#include`.
    let pos_ifndef = "\
#define DEAD_G
#include \"dead_g.h\"
#undef DEAD_G
#include \"dead_g.h\"
";
    let pos_ifnot = "\
#define DEAD_G2
#include \"dead_g_ifnot.h\"
#undef DEAD_G2
#include \"dead_g_ifnot.h\"
";
    for (label, main_src, hdr_name, hdr_src) in [
        ("provably_dead_ifndef_positive", pos_ifndef, "dead_g.h", dead_g_hdr),
        ("provably_dead_if_not_defined_positive", pos_ifnot, "dead_g_ifnot.h", dead_g_ifnot_hdr),
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), main_src, &[]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &[], main_src, scope, |u| {
                    let hf = u.file(hdr_name);
                    let p = u
                        .check(hf, before(hdr_src, "void h1();"))
                        .unwrap_or_else(|e| panic!("{label} {compat} {scope:?}: {e:?}"));
                    assert_eq!(p.opening, u.ast.tu);
                });
            }
        }
    }

    // Refusal 1: `#define DEAD_G` sits under an `#if` (so 1st include is live under `-DALT`).
    let ref_cond_def = "\
#ifndef ALT
#define DEAD_G
#endif
namespace outer {
#include \"dead_g.h\"
}
#ifndef ALT
#undef DEAD_G
#endif
#include \"dead_g.h\"
";
    // Refusal 2: conditional `#undef DEAD_G` between `#define DEAD_G` and 1st include.
    let ref_cond_undef_before = "\
#define DEAD_G
#ifdef ALT
#undef DEAD_G
#endif
namespace outer {
#include \"dead_g.h\"
}
#ifndef ALT
#undef DEAD_G
#endif
#include \"dead_g.h\"
";
    // Refusal 3: trailing conditional `#undef DEAD_G` + 3rd include after the live 2nd instance.
    let ref_cond_undef_after = "\
#define DEAD_G
#include \"dead_g.h\"
#undef DEAD_G
#include \"dead_g.h\"
#ifdef ALT
#undef DEAD_G
#endif
namespace outer {
#include \"dead_g.h\"
}
";
    for (label, main_src) in [
        ("conditional_define_before_dead_include_refuses", ref_cond_def),
        ("conditional_undef_before_dead_include_refuses", ref_cond_undef_before),
        ("conditional_undef_after_live_include_refuses", ref_cond_undef_after),
    ] {
        for alt in ["-UALT", "-DALT"] {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), main_src, &[alt]);
            }
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &["-UALT"], main_src, scope, |u| {
                    let hf = u.file("dead_g.h");
                    assert_eq!(
                        u.check(hf, before(dead_g_hdr, "void h1();")),
                        Err(R::ConditionalEntry { file: hf }),
                        "{label} -UALT {compat} {scope:?}"
                    );
                });
            }
        }
    }
}

/// WP-5217: Rule P static paste closure hardening tests covering `push_macro` /
/// `pop_macro`, conditional `#define`/`#undef`, scope-keyword formation, Fixed
/// macro rescan (`cc`), `-include` prefix files, and empty / variadic `##`
/// operands.
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_rule_p_static_paste_hardening_attacks() {
    let dir = scratch::scratch("wp5217-rule-p-hardening");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let pref_cat_path = dir.join("prefix_cat.h");
    std::fs::write(&pref_cat_path, "#define CAT(a, b) a ## b\n").unwrap();
    let pref_target_path = dir.join("prefix_target.h");
    std::fs::write(&pref_target_path, "#define PREF_TARGET 7\n").unwrap();
    let inc_pref_cat = format!("-include{}", pref_cat_path.display());
    let inc_pref_target = format!("-include{}", pref_target_path.display());

    // Helper: every refusal case compiles with clang 19/22 and refuses at `void other();`
    // while certifying at `void keep1();` (when `keep1` is present before the paste).
    let check_refusal = |label: &str, src: &str, flags: &[String], alt_flags: Option<&[String]>| {
        let flag_refs: Vec<&str> = flags.iter().map(String::as_str).collect();
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &flag_refs);
            if let Some(af) = alt_flags {
                let af_refs: Vec<&str> = af.iter().map(String::as_str).collect();
                compile_with_clang(cc, dir.as_ref(), src, &af_refs);
            }
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &flag_refs, src, scope, |u| {
                    assert!(
                        u.at(before(src, "void other();")).is_err(),
                        "{label} must refuse at `void other();` ({compat} {scope:?})"
                    );
                });
            }
        }
    };

    // 1. `#pragma push_macro` / `pop_macro` and `_Pragma` (live or skipped).
    let pragma_cat = "\
#define CAT(a, b) a ## b
#ifdef ALT
#pragma push_macro(\"CAT\")
#undef CAT
#define CAT(a, b) x; } namespace shifted { int y
#endif
namespace legacy {
void keep1();
int CAT(foo, bar);
void other();
}
";
    check_refusal(
        "paste_push_macro_on_macro",
        pragma_cat,
        &["-UALT".into()],
        Some(&["-DALT".into()]),
    );

    let pragma_result = "\
#define CAT(a, b) a ## b
#ifdef ALT
#pragma push_macro(\"foobar\")
#pragma pop_macro(\"foobar\")
#endif
namespace legacy {
void keep1();
int CAT(foo, bar);
void other();
}
";
    check_refusal(
        "paste_push_macro_on_result",
        pragma_result,
        &["-UALT".into()],
        Some(&["-DALT".into()]),
    );

    let u_pragma_cat = "\
#define CAT(a, b) a ## b
#ifdef ALT
_Pragma(\"pop_macro(\\\"CAT\\\")\")
#endif
namespace legacy {
void keep1();
int CAT(foo, bar);
void other();
}
";
    check_refusal(
        "paste_u_pragma_pop_macro_skipped",
        u_pragma_cat,
        &["-UALT".into()],
        Some(&["-DALT".into()]),
    );

    // 2. Conditional `#define`/`#undef` of pasted result or input macro, scope
    //    keywords formed by `##`, and Fixed comma-capable macro rescan.
    let cond_def_before = "\
#ifdef ALT
#define foobar x; } namespace shifted { int y
#endif
#define CAT(a, b) a ## b
namespace legacy {
void keep1();
int CAT(foo, bar);
void other();
}
";
    check_refusal(
        "paste_result_cond_defined_before",
        cond_def_before,
        &["-UALT".into()],
        Some(&["-DALT".into()]),
    );

    let cond_def_after = "\
#define CAT(a, b) a ## b
namespace legacy {
void keep1();
int CAT(foo, bar);
void other();
}
#ifdef ALT
#define foobar x; } namespace shifted { int y
#endif
";
    check_refusal(
        "paste_result_cond_defined_after",
        cond_def_after,
        &["-UALT".into()],
        Some(&["-DALT".into()]),
    );

    let cond_undef_cat = "\
#define CAT(a, b) a ## b
namespace legacy {
void keep1();
int CAT(foo, bar);
void other();
}
#ifdef ALT
#undef CAT
#endif
";
    check_refusal(
        "paste_input_macro_cond_undef_skipped",
        cond_undef_cat,
        &["-UALT".into()],
        Some(&["-DALT".into()]),
    );

    let paste_kw_namespace = "\
#define PASTE(a, b) a ## b
namespace legacy {
void keep1();
PASTE(name, space) inner { void f(); }
void other();
}
";
    check_refusal("paste_forms_namespace_keyword", paste_kw_namespace, &[], None);

    let paste_kw_extern = "\
#define PASTE(a, b) a ## b
namespace legacy {
void keep1();
PASTE(ex, tern) \"C\" { void f(); }
void other();
}
";
    check_refusal("paste_forms_extern_keyword", paste_kw_extern, &[], None);

    let paste_fixed_cc_macro = "\
#define FOO_BAR a, b
#define CAT(a, b) a ## b
namespace legacy {
void keep1();
int CAT(FOO_, BAR);
void other();
}
";
    check_refusal("paste_forms_fixed_comma_macro", paste_fixed_cc_macro, &[], None);

    // 3. `-include` prefix file defines the paste macro or the pasted target.
    let prefix_cat_main = "\
namespace legacy {
void keep1();
int CAT(foo, bar);
void other();
}
";
    check_refusal("paste_macro_in_prefix_file", prefix_cat_main, &[inc_pref_cat], None);

    let prefix_target_main = "\
#define CAT(a, b) a ## b
namespace legacy {
void keep1();
int x = CAT(PREF_, TARGET);
void other();
}
";
    check_refusal("paste_result_in_prefix_file", prefix_target_main, &[inc_pref_target], None);

    // 4. Empty `##` operands (left, right, both, middle of 3-chain) and variadic
    //    `, ## __VA_ARGS__`, plus non-empty 3-chain certifying control.
    let empty_left = "\
#define CAT(a, b) a ## b
namespace legacy {
void keep1();
int CAT(, foo);
void other();
}
";
    check_refusal("paste_empty_left_operand", empty_left, &[], None);

    let empty_right = "\
#define CAT(a, b) a ## b
namespace legacy {
void keep1();
int CAT(foo, );
void other();
}
";
    check_refusal("paste_empty_right_operand", empty_right, &[], None);

    let empty_both = "\
#define CAT(a, b) a ## b
namespace legacy {
void keep1();
int x = 1 CAT(, );
void other();
}
";
    check_refusal("paste_empty_both_operands", empty_both, &[], None);

    let empty_middle_chain = "\
#define CAT3(a, b, c) a ## b ## c
namespace legacy {
void keep1();
int CAT3(foo, , bar);
void other();
}
";
    check_refusal("paste_empty_middle_3chain", empty_middle_chain, &[], None);

    let variadic_comma_paste = "\
#define CALL_VA(f, ...) f(1, ## __VA_ARGS__)
namespace legacy {
void sink(int);
void keep1();
void g() { CALL_VA(sink); }
void other();
}
";
    check_refusal("paste_variadic_comma_va_args", variadic_comma_paste, &[], None);

    let nonempty_3chain = "\
#define CAT3(a, b, c) a ## b ## c
namespace legacy {
void keep1();
int CAT3(foo, _, bar);
void other();
}
";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), nonempty_3chain, &[]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &[], nonempty_3chain, scope, |u| {
                let p = u
                    .at(before(nonempty_3chain, "void other();"))
                    .unwrap_or_else(|e| panic!("nonempty_3chain {compat} {scope:?}: {e:?}"));
                assert_eq!(u.name(Some(p.opening)), Some("legacy"));
            });
        }
    }
}

/// WP-5217: Rule E provably-dead prior-site hardening tests covering
/// `push_macro`/`pop_macro`, `-include` prefix files, intervening user/skipped/
/// system headers, compound `#if !defined(G) || defined(ALT)`, `#else` arms,
/// and leading tokens before `#ifndef G`.
#[test]
#[allow(clippy::too_many_lines)]
fn config_scope_rule_e_provably_dead_hardening_attacks() {
    type DeadAttackCase<'a> = (&'a str, &'a str, &'a str, &'a str, Vec<String>, bool);
    let dir = scratch::scratch("wp5217-rule-e-dead-hardening");
    let sys_dir = dir.join("sys");
    std::fs::create_dir_all(&sys_dir).unwrap();
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let dead_g_hdr = "\
#ifndef DEAD_G
#define DEAD_G
void h0();
void h1();
#endif
";
    let compound_hdr = "\
#if !defined(DEAD_G) || defined(ALT)
#define DEAD_G
void h0();
void h1();
#endif
";
    let with_else_hdr = "\
#ifndef DEAD_G
#define DEAD_G
void h0();
void h1();
#else
void alt_only();
#endif
";
    let with_lead_hdr = "\
void lead_decl();
#ifndef DEAD_G
#define DEAD_G
void h0();
void h1();
#endif
";
    std::fs::write(dir.join("dead_g.h"), dead_g_hdr).unwrap();
    std::fs::write(dir.join("compound_g.h"), compound_hdr).unwrap();
    std::fs::write(dir.join("else_g.h"), with_else_hdr).unwrap();
    std::fs::write(dir.join("lead_g.h"), with_lead_hdr).unwrap();
    std::fs::write(dir.join("helper_undef.h"), "#ifdef ALT\n#undef DEAD_G\n#endif\n").unwrap();
    std::fs::write(dir.join("maybe_undef.h"), "#undef DEAD_G\n").unwrap();
    std::fs::write(sys_dir.join("sys_undef.h"), "#ifdef ALT\n#undef DEAD_G\n#endif\n").unwrap();
    let pref_def_path = dir.join("pref_def_g.h");
    std::fs::write(&pref_def_path, "#define DEAD_G\n").unwrap();
    let pref_inc_path = dir.join("pref_inc_g.h");
    std::fs::write(&pref_inc_path, "#define DEAD_G\n#include \"dead_g.h\"\n").unwrap();

    let isys = format!("-isystem{}", sys_dir.display());
    let inc_pref_def = format!("-include{}", pref_def_path.display());
    let inc_pref_inc = format!("-include{}", pref_inc_path.display());

    // 1. `#pragma pop_macro("DEAD_G")` and `_Pragma` in skipped arms.
    let pragma_pop = "\
#pragma push_macro(\"DEAD_G\")
#define DEAD_G
#ifdef ALT
#pragma pop_macro(\"DEAD_G\")
#endif
namespace outer {
#include \"dead_g.h\"
}
#ifndef ALT
#undef DEAD_G
#endif
#include \"dead_g.h\"
";
    let u_pragma_pop = "\
#pragma push_macro(\"DEAD_G\")
#define DEAD_G
#ifdef ALT
_Pragma(\"pop_macro(\\\"DEAD_G\\\")\")
#endif
namespace outer {
#include \"dead_g.h\"
}
#ifndef ALT
#undef DEAD_G
#endif
#include \"dead_g.h\"
";

    // 2. Intervening user header, skipped `#include`, and system header.
    let via_user_helper = "\
#define DEAD_G
#include \"helper_undef.h\"
namespace outer {
#include \"dead_g.h\"
}
#ifndef ALT
#undef DEAD_G
#endif
#include \"dead_g.h\"
";
    let via_skipped_inc = "\
#define DEAD_G
#ifdef ALT
#include \"maybe_undef.h\"
#endif
namespace outer {
#include \"dead_g.h\"
}
#ifndef ALT
#undef DEAD_G
#endif
#include \"dead_g.h\"
";
    let via_sys_hdr = "\
#define DEAD_G
#include <sys_undef.h>
namespace outer {
#include \"dead_g.h\"
}
#ifndef ALT
#undef DEAD_G
#endif
#include \"dead_g.h\"
";

    // 3. Compound `#if !defined(DEAD_G) || defined(ALT)` (live under `-DALT`).
    let compound_main = "\
#define DEAD_G
namespace outer {
#include \"compound_g.h\"
}
#undef DEAD_G
#include \"compound_g.h\"
";

    // 4. `#else` arm in dead header and leading token before `#ifndef DEAD_G`.
    let else_main = "\
#define DEAD_G
#include \"else_g.h\"
#undef DEAD_G
#include \"else_g.h\"
";
    let lead_main = "\
#define DEAD_G
#include \"lead_g.h\"
#undef DEAD_G
#include \"lead_g.h\"
";

    // 5. `-include` prefix file supplying `#define DEAD_G` or the dead `#include`.
    let pref_def_main = "\
#include \"dead_g.h\"
#undef DEAD_G
#include \"dead_g.h\"
";
    let pref_inc_main = "\
#undef DEAD_G
#include \"dead_g.h\"
";

    let cases: &[DeadAttackCase<'_>] = &[
        ("dead_pragma_pop_macro", pragma_pop, "dead_g.h", dead_g_hdr, vec!["-UALT".into()], true),
        (
            "dead_u_pragma_pop_macro",
            u_pragma_pop,
            "dead_g.h",
            dead_g_hdr,
            vec!["-UALT".into()],
            true,
        ),
        (
            "dead_intervening_user_helper",
            via_user_helper,
            "dead_g.h",
            dead_g_hdr,
            vec!["-UALT".into()],
            true,
        ),
        (
            "dead_intervening_skipped_inc",
            via_skipped_inc,
            "dead_g.h",
            dead_g_hdr,
            vec!["-UALT".into()],
            true,
        ),
        (
            "dead_intervening_sys_hdr",
            via_sys_hdr,
            "dead_g.h",
            dead_g_hdr,
            vec![isys.clone(), "-UALT".into()],
            true,
        ),
        (
            "dead_compound_or_alt_guard",
            compound_main,
            "compound_g.h",
            compound_hdr,
            vec!["-UALT".into()],
            true,
        ),
        ("dead_header_with_else", else_main, "else_g.h", with_else_hdr, vec![], false),
        ("dead_header_with_leading_decl", lead_main, "lead_g.h", with_lead_hdr, vec![], false),
        ("dead_define_in_prefix", pref_def_main, "dead_g.h", dead_g_hdr, vec![inc_pref_def], false),
        (
            "dead_include_in_prefix",
            pref_inc_main,
            "dead_g.h",
            dead_g_hdr,
            vec![inc_pref_inc],
            false,
        ),
    ];

    for (label, main_src, hdr_name, hdr_src, flags, has_alt) in cases {
        let flag_refs: Vec<&str> = flags.iter().map(String::as_str).collect();
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), main_src, &flag_refs);
            if *has_alt {
                let dalt: Vec<&str> =
                    flag_refs.iter().map(|&f| if f == "-UALT" { "-DALT" } else { f }).collect();
                compile_with_clang(cc, dir.as_ref(), main_src, &dalt);
            }
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &flag_refs, main_src, scope, |u| {
                    let hf = u.file(hdr_name);
                    let res = u.check(hf, before(hdr_src, "void h1();"));
                    if *hdr_name == "dead_g.h" {
                        assert_eq!(
                            res,
                            Err(R::ConditionalEntry { file: hf }),
                            "{label} {compat} {scope:?}"
                        );
                    } else {
                        assert!(
                            matches!(
                                res,
                                Err(R::ConditionalEntry { file } ) if file == hf
                            ) || res == Err(R::OutsideIncludeGuard),
                            "{label} {compat} {scope:?}: got {res:?}"
                        );
                    }
                });
            }
        }
    }
}

/// WP-5271: Provably-inert skipped `#include`s (Repros 1–3, transitive Repro 3,
/// already-entered unrelated header, and system-style `<...>` user header) at
/// clang compat 19 and 22 in both `Structure` and `Full` scopes.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5271_repros_and_transitive_conditional_entry() {
    let dir = scratch::scratch("wp5271-repros");
    let inc_dir = dir.join("inc");
    std::fs::create_dir_all(&inc_dir).unwrap();
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    std::fs::write(dir.join("optional.h"), "int external();\n").unwrap();
    let root_h = "#pragma once\nnamespace legacy {\nint move();\nint stay();\n}\n";
    std::fs::write(dir.join("root.h"), root_h).unwrap();
    std::fs::write(dir.join("wrapper.h"), "#include \"root.h\"\n").unwrap();
    std::fs::write(dir.join("common.h"), "#pragma once\nint common_fn();\n").unwrap();
    std::fs::write(
        inc_dir.join("proj_config.h"),
        "#pragma once\n#ifdef NESTED_OPT\n#define PROJ_VER 2\n#else\n#define PROJ_VER 1\n#endif\nint proj_init();\n",
    )
    .unwrap();
    let inc_flag = format!("-I{}", inc_dir.display());

    // Repro (1): `#ifdef ALT / #include "optional.h" / #endif` before sibling + `namespace legacy`.
    let repro1 = "\
#ifdef ALT
#include \"optional.h\"
#endif
int before_legacy();
namespace legacy {
int move();
int stay();
}
";
    // Repro (2): same WITHOUT `int before_legacy();` (skipped `#include` in `G(legacy)` head gap).
    let repro2 = "\
#ifdef ALT
#include \"optional.h\"
#endif
namespace legacy {
int move();
int stay();
}
";
    // Already-entered live elsewhere (unrelated to `at`).
    let live_elsewhere = "\
#include \"common.h\"
#ifdef ALT
#include \"common.h\"
#endif
namespace legacy {
int move();
int stay();
}
";
    // Corpus-shape `<...>` include in `-I` with nested `#ifdef`, `#pragma once`, `#define`s.
    let angle_user_hdr = "\
#ifdef ALT
#include <proj_config.h>
#endif
namespace proj {
int move();
int stay();
}
";

    for &(label, src, ns_name, extra_flags) in &[
        ("repro1", repro1, "legacy", &[][..]),
        ("repro2", repro2, "legacy", &[][..]),
        ("live_elsewhere", live_elsewhere, "legacy", &[][..]),
        ("angle_user_hdr", angle_user_hdr, "proj", &[inc_flag.as_str()][..]),
    ] {
        for alt in ["-UALT", "-DALT"] {
            let mut flags: Vec<&str> = extra_flags.to_vec();
            flags.push(alt);
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), src, &flags);
            }
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                for alt in ["-UALT", "-DALT"] {
                    let mut flags: Vec<&str> = extra_flags.to_vec();
                    flags.push(alt);
                    with_front_end(dir.as_ref(), compat, &flags, src, scope, |u| {
                        let ns = u.ns(ns_name);
                        let at_stay = before(src, "int stay();");
                        let ev_tu = u.at_ev(at_stay).unwrap_or_else(|e| {
                            panic!("{label} {alt} {compat} {scope:?} TU-wide: {e:?}")
                        });
                        assert_eq!(ev_tu.placement.opening, ns);
                        assert_eq!(u.name(ev_tu.placement.prev), Some("move"));
                        assert_eq!(u.name(ev_tu.placement.next), Some("stay"));
                        let ev_sc = u.at_in_ev(at_stay, ns).unwrap_or_else(|e| {
                            panic!("{label} {alt} {compat} {scope:?} scoped: {e:?}")
                        });
                        assert_eq!(ev_sc.placement, ev_tu.placement);
                        if alt == "-UALT" {
                            assert!(
                                ev_tu.assumptions.contains(PlacementAssumptions::R1_TRANSITIVE_LEX),
                                "{label} TU-wide should record R1-transitive-lex"
                            );
                        }
                    });
                }
            }
        }
    }

    // Repro (3) & Transitive Repro (3): skipped `#include "root.h"` (or `"wrapper.h"` -> `"root.h"`)
    // inside `namespace early` before live `#include "root.h"`:
    // MUST KEEP REFUSING TU-wide with `ConditionalEntry { file: root.h }`, while scoped(`outer=legacy`) is `Ok`.
    let repro3 = "\
namespace early {
#ifdef ALT
#include \"root.h\"
#endif
}
#include \"root.h\"
";
    let repro3_transitive = "\
namespace early {
#ifdef ALT
#include \"wrapper.h\"
#endif
}
#include \"root.h\"
";
    for &(label, src) in &[("repro3", repro3), ("repro3_transitive", repro3_transitive)] {
        for alt in ["-UALT", "-DALT"] {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), src, &[alt]);
            }
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &["-UALT"], src, scope, |u| {
                    let rf = u.file("root.h");
                    let legacy = u.ns("legacy");
                    let at_stay = before(root_h, "int stay();");
                    assert_eq!(
                        u.check(rf, at_stay),
                        Err(R::ConditionalEntry { file: rf }),
                        "{label} {compat} {scope:?} TU-wide must refuse ConditionalEntry"
                    );
                    let p_sc = u.check_in(rf, at_stay, legacy).unwrap_or_else(|e| {
                        panic!("{label} {compat} {scope:?} scoped(legacy) should pass: {e:?}")
                    });
                    assert_eq!(p_sc.opening, legacy);
                });
            }
        }
    }
}

/// WP-5271: Adversarial skipped-`#include` soundness tests (unbalanced braces,
/// macro-defined braces in outer TU or skipped file, transitive unbalanced,
/// macro-form `#include`, `#include_next`, unresolvable literal `#include`
/// under A1/A3', include cycles, `-iquote` vs `-I` precedence, `__has_include`
/// nested unbalanced target, non-boundary head gap, and `NoIncludes` fail-closed).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5271_adversarial_skipped_include_attacks() {
    let dir = scratch::scratch("wp5271-adversarial");
    let q_dir = dir.join("q_dir");
    let i_dir = dir.join("i_dir");
    let q_dir2 = dir.join("q_dir2");
    let i_dir2 = dir.join("i_dir2");
    for d in [&q_dir, &i_dir, &q_dir2, &i_dir2] {
        std::fs::create_dir_all(d).unwrap();
    }
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    std::fs::write(dir.join("optional.h"), "int external();\n").unwrap();
    std::fs::write(dir.join("unbal_open.h"), "namespace extra {\n").unwrap();
    std::fs::write(dir.join("unbal_neg.h"), "} {\n").unwrap();
    std::fs::write(dir.join("def_hot.h"), "#define OPEN_NS namespace shifted {\n").unwrap();
    std::fs::write(dir.join("use_outer_open.h"), "OUTER_OPEN\nint x();\n}\n").unwrap();
    std::fs::write(dir.join("self_open.h"), "#define SELF_OPEN {\nSELF_OPEN\n}\n").unwrap();
    std::fs::write(dir.join("trans_bad_a.h"), "int a();\n#include \"unbal_open.h\"\n").unwrap();
    std::fs::write(
        dir.join("has_inc_bad.h"),
        "#if __has_include(\"unbal_open.h\")\n#include \"unbal_open.h\"\n#endif\n",
    )
    .unwrap();
    std::fs::write(dir.join("non_boundary.h"), "extern \"C\"\n").unwrap();

    // Cycles: inert cycle vs unbalanced cycle.
    std::fs::write(
        dir.join("cyc_a.h"),
        "#ifndef CYC_A\n#define CYC_A\n#include \"cyc_b.h\"\nint cyc_a();\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("cyc_b.h"),
        "#ifndef CYC_B\n#define CYC_B\n#include \"cyc_a.h\"\nint cyc_b();\n#endif\n",
    )
    .unwrap();
    std::fs::write(dir.join("cyc_bad_a.h"), "#include \"cyc_bad_b.h\"\nint ok_a();\n").unwrap();
    std::fs::write(dir.join("cyc_bad_b.h"), "#include \"cyc_bad_a.h\"\nnamespace broken {\n")
        .unwrap();

    // `-iquote` vs `-I` precedence dirs.
    std::fs::write(q_dir.join("prec.h"), "namespace bad_from_iquote {\n").unwrap();
    std::fs::write(i_dir.join("prec.h"), "int good_from_i();\n").unwrap();
    std::fs::write(q_dir2.join("prec2.h"), "int good_from_iquote();\n").unwrap();
    std::fs::write(i_dir2.join("prec2.h"), "namespace bad_from_i {\n").unwrap();

    // Refusal cases (TU-wide must refuse with `ConditionalArmChangesScope`).
    let refusal_cases: &[(&str, &str)] = &[
        (
            "unbalanced_lbrace",
            "#ifdef ALT\n#include \"unbal_open.h\"\n#endif\nint before_legacy();\nnamespace legacy {\nint move();\nint stay();\n}\n",
        ),
        (
            "negative_prefix_depth",
            "#ifdef ALT\n#include \"unbal_neg.h\"\n#endif\nint before_legacy();\nnamespace legacy {\nint move();\nint stay();\n}\n",
        ),
        (
            "skipped_defines_hot_macro_used_later",
            "#ifdef ALT\n#include \"def_hot.h\"\n#endif\n#ifdef ALT\nOPEN_NS\n#endif\nint before_legacy();\nnamespace legacy {\nint move();\nint stay();\n}\n#ifdef ALT\n}\n#endif\n",
        ),
        (
            "outer_tu_macro_brace_in_skipped_file",
            "#define OUTER_OPEN {\n#ifdef ALT\n#include \"use_outer_open.h\"\n#endif\nint before_legacy();\nnamespace legacy {\nint move();\nint stay();\n}\n",
        ),
        (
            "self_defined_macro_brace_in_skipped_file",
            "#ifdef ALT\n#include \"self_open.h\"\n#endif\nint before_legacy();\nnamespace legacy {\nint move();\nint stay();\n}\n",
        ),
        (
            "transitive_unbalanced",
            "#ifdef ALT\n#include \"trans_bad_a.h\"\n#endif\nint before_legacy();\nnamespace legacy {\nint move();\nint stay();\n}\n",
        ),
        (
            "macro_form_computed_include",
            "#ifdef ALT\n#define COMP_HDR \"optional.h\"\n#include COMP_HDR\n#endif\nint before_legacy();\nnamespace legacy {\nint move();\nint stay();\n}\n",
        ),
        (
            "skipped_include_next",
            "#ifdef ALT\n#include_next \"optional.h\"\n#endif\nint before_legacy();\nnamespace legacy {\nint move();\nint stay();\n}\n",
        ),
        (
            "unbalanced_cycle",
            "#ifdef ALT\n#include \"cyc_bad_a.h\"\n#endif\nint before_legacy();\nnamespace legacy {\nint move();\nint stay();\n}\n",
        ),
        (
            "has_include_guarded_unbalanced_in_target",
            "#ifdef ALT\n#include \"has_inc_bad.h\"\n#endif\nint before_legacy();\nnamespace legacy {\nint move();\nint stay();\n}\n",
        ),
        (
            "non_boundary_in_head_gap",
            "#ifdef ALT\n#include \"non_boundary.h\"\n#endif\nnamespace legacy {\nint move();\nint stay();\n}\n",
        ),
    ];

    for &(label, src) in refusal_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-UALT"]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &["-UALT"], src, scope, |u| {
                    let at_stay = before(src, "int stay();");
                    assert!(
                        matches!(u.at(at_stay), Err(R::ConditionalArmChangesScope { .. })),
                        "{label} {compat} {scope:?}: expected ConditionalArmChangesScope, got {:?}",
                        u.at(at_stay)
                    );
                });
            }
        }
    }

    // Inert cycle (`cyc_a.h` <-> `cyc_b.h`) terminates cleanly and certifies `Ok`.
    let inert_cycle_src = "\
#ifdef ALT
#include \"cyc_a.h\"
#endif
namespace legacy {
int move();
int stay();
}
";
    for alt in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), inert_cycle_src, &[alt]);
        }
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-UALT"],
            inert_cycle_src,
            PpRecordScope::Structure,
            |u| {
                let legacy = u.ns("legacy");
                let at_stay = before(inert_cycle_src, "int stay();");
                assert_eq!(u.at(at_stay).unwrap().opening, legacy);
                assert_eq!(u.at_in(at_stay, legacy).unwrap().opening, legacy);
            },
        );
    }

    // Rule (i): unresolvable literal `#include` (quoted AND angle) certifies `Ok`
    // with `A1/A3'-unresolvable` (TU-wide and scoped).
    let unres_quoted = "\
#if __has_include(\"does_not_exist_5271.h\")
#include \"does_not_exist_5271.h\"
#endif
namespace legacy {
int move();
int stay();
}
";
    let unres_angle = "\
#ifdef _MSC_VER
#include <does_not_exist_5271.h>
#endif
namespace legacy {
int move();
int stay();
}
";
    for &(label, src) in &[("unres_quoted", unres_quoted), ("unres_angle", unres_angle)] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &[]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &[], src, scope, |u| {
                    let legacy = u.ns("legacy");
                    let at_stay = before(src, "int stay();");
                    let ev_tu = u
                        .at_ev(at_stay)
                        .unwrap_or_else(|e| panic!("{label} {compat} {scope:?} TU-wide: {e:?}"));
                    assert_eq!(ev_tu.placement.opening, legacy);
                    assert!(
                        ev_tu.assumptions.contains(PlacementAssumptions::A1_A3_UNRESOLVABLE),
                        "{label} TU-wide must record A1/A3'-unresolvable"
                    );
                    assert!(ev_tu.assumptions.tags().contains(&"A1/A3'-unresolvable"));
                    let ev_sc = u
                        .at_in_ev(at_stay, legacy)
                        .unwrap_or_else(|e| panic!("{label} {compat} {scope:?} scoped: {e:?}"));
                    assert!(ev_sc.assumptions.contains(PlacementAssumptions::A1_A3_UNRESOLVABLE));
                });
            }
        }
    }

    // `-iquote` vs `-I` precedence fidelity.
    let iq1 = format!("-iquote{}", q_dir.display());
    let ii1 = format!("-I{}", i_dir.display());
    let iq2 = format!("-iquote{}", q_dir2.display());
    let ii2 = format!("-I{}", i_dir2.display());
    let prec_quoted_bad = "#ifdef ALT\n#include \"prec.h\"\n#endif\nnamespace legacy {\nint move();\nint stay();\n}\n";
    let prec_angle_good =
        "#ifdef ALT\n#include <prec.h>\n#endif\nnamespace legacy {\nint move();\nint stay();\n}\n";
    let prec_quoted_good = "#ifdef ALT\n#include \"prec2.h\"\n#endif\nnamespace legacy {\nint move();\nint stay();\n}\n";
    let prec_angle_bad =
        "#ifdef ALT\n#include <prec2.h>\n#endif\nnamespace legacy {\nint move();\nint stay();\n}\n";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &[iq1.as_str(), ii1.as_str(), "-UALT"],
            prec_quoted_bad,
            PpRecordScope::Structure,
            |u| {
                assert!(matches!(
                    u.at(before(prec_quoted_bad, "int stay();")),
                    Err(R::ConditionalArmChangesScope { .. })
                ));
            },
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &[iq1.as_str(), ii1.as_str(), "-UALT"],
            prec_angle_good,
            PpRecordScope::Structure,
            |u| {
                let legacy = u.ns("legacy");
                assert_eq!(u.at(before(prec_angle_good, "int stay();")).unwrap().opening, legacy);
            },
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &[iq2.as_str(), ii2.as_str(), "-UALT"],
            prec_quoted_good,
            PpRecordScope::Structure,
            |u| {
                let legacy = u.ns("legacy");
                assert_eq!(u.at(before(prec_quoted_good, "int stay();")).unwrap().opening, legacy);
            },
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &[iq2.as_str(), ii2.as_str(), "-UALT"],
            prec_angle_bad,
            PpRecordScope::Structure,
            |u| {
                assert!(matches!(
                    u.at(before(prec_angle_bad, "int stay();")),
                    Err(R::ConditionalArmChangesScope { .. })
                ));
            },
        );
    }

    // `NoIncludes` (no include lookup attached) MUST fail closed (never claim `NotFound`).
    let sm = SourceManager::new();
    let i = Arc::new(Interner::new());
    let main = sm.add_virtual("no_inc.cpp", unres_quoted.to_owned()).unwrap();
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink);
    let opts = ParseOptions { std: Std::Cxx20, decl_extents: true, ..Default::default() };
    let mut po = PpOptions::new(Std::Cxx20);
    po.pp_record = true;
    po.pp_record_scope = PpRecordScope::Structure;
    let mut pp = Preprocessor::new(&sm, &engine, &i, po);
    pp.enter_main_file(main);
    let (tu, pp) = kiln_parse::parse_preprocessed(
        pp,
        Arc::clone(&i),
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    );
    let rec = pp.record().unwrap();
    assert!(
        matches!(
            placement_admissible(
                &tu.ast,
                &sm,
                rec,
                main,
                u32::try_from(before(unres_quoted, "int stay();")).unwrap()
            ),
            Err(R::ConditionalArmChangesScope { .. })
        ),
        "NoIncludes must fail closed and never claim A1/A3'-unresolvable"
    );
}

/// WP-5271: Guard-skipped re-entry with inert skipped `#include` (exact minimal
/// H4 repro + `int boundary();` variant + strict A4 guard & `#pragma once`
/// positive and adversarial negative controls) at compat 19 and 22.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5271_guard_skipped_reentry_with_inert_skipped_include() {
    let dir = scratch::scratch("wp5271-guard-reentry");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    // 1. Exact minimal H4 repro + `int boundary();` variant.
    let compiler_h = "#ifndef COMPILER_H\n#define COMPILER_H\n#if defined(ALT)\n#include \"optional.h\"\n#endif\n#endif\n";
    let compiler_boundary_h = "#ifndef COMPILER_B_H\n#define COMPILER_B_H\n#if defined(ALT)\n#include \"optional.h\"\n#endif\nint boundary();\n#endif\n";
    let root_h = "#include \"compiler.h\"\nnamespace legacy {\nint move();\nint stay();\n}\n";
    let root_b_h = "#include \"compiler_b.h\"\nnamespace legacy {\nint move();\nint stay();\n}\n";
    let main_src = "#include \"compiler.h\"\n#include \"root.h\"\n";
    let main_b_src = "#include \"compiler_b.h\"\n#include \"root_b.h\"\n";

    std::fs::write(dir.join("optional.h"), "int optional();\n").unwrap();
    std::fs::write(dir.join("compiler.h"), compiler_h).unwrap();
    std::fs::write(dir.join("compiler_b.h"), compiler_boundary_h).unwrap();
    std::fs::write(dir.join("root.h"), root_h).unwrap();
    std::fs::write(dir.join("root_b.h"), root_b_h).unwrap();

    for &(label, msrc, rname, rsrc) in &[
        ("minimal_repro", main_src, "root.h", root_h),
        ("boundary_variant", main_b_src, "root_b.h", root_b_h),
    ] {
        for alt in ["-UALT", "-DALT"] {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), msrc, &[alt]);
            }
            for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                    with_front_end(dir.as_ref(), compat, &[alt], msrc, scope, |u| {
                        let rf = u.file(rname);
                        let legacy = u.ns("legacy");
                        let at_stay = before(rsrc, "int stay();");
                        let p_tu = u.check(rf, at_stay).unwrap_or_else(|e| {
                            panic!("{label} {alt} {compat} {scope:?} TU-wide: {e:?}")
                        });
                        assert_eq!(p_tu.opening, legacy);
                        let p_sc = u.check_in(rf, at_stay, legacy).unwrap_or_else(|e| {
                            panic!("{label} {alt} {compat} {scope:?} scoped: {e:?}")
                        });
                        assert_eq!(p_sc.opening, legacy);
                    });
                }
            }
        }
    }

    // 2. Negative twins with unbalanced `optional_bad.h` (`namespace extra {`):
    //    (a) directly in `root_direct_bad.h`: refuses TU-wide AND scoped;
    //    (b) in `compiler_bad.h` whose first entry in `main` is conditional (`#ifdef FIRST`):
    //        refuses TU-wide AND scoped (re-entry in `root` is NOT dominated!);
    //    (c) in `compiler_bad.h` entered unconditionally in `main`:
    //        TU-wide refuses `ConditionalArmChangesScope`, while scoped(`outer=legacy`)
    //        certifies `Ok` with `A4_GUARD_REENTRY` (dominating strict A4 guard).
    std::fs::write(dir.join("optional_bad.h"), "namespace extra {\n").unwrap();
    let root_direct_bad = "#if defined(ALT)\n#include \"optional_bad.h\"\n#endif\nnamespace legacy {\nint move();\nint stay();\n}\n";
    std::fs::write(dir.join("root_direct_bad.h"), root_direct_bad).unwrap();
    let compiler_bad = "#ifndef COMPILER_BAD_H\n#define COMPILER_BAD_H\n#if defined(ALT)\n#include \"optional_bad.h\"\n#endif\n#endif\n";
    std::fs::write(dir.join("compiler_bad.h"), compiler_bad).unwrap();
    let root_bad_reentry =
        "#include \"compiler_bad.h\"\nnamespace legacy {\nint move();\nint stay();\n}\n";
    std::fs::write(dir.join("root_bad_reentry.h"), root_bad_reentry).unwrap();

    let main_direct_bad = "#include \"root_direct_bad.h\"\n";
    let main_cond_first_bad =
        "#ifdef FIRST\n#include \"compiler_bad.h\"\n#endif\n#include \"root_bad_reentry.h\"\n";
    let main_uncond_first_bad = "#include \"compiler_bad.h\"\n#include \"root_bad_reentry.h\"\n";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), main_direct_bad, &["-UALT"]);
        compile_with_clang(cc, dir.as_ref(), main_cond_first_bad, &["-DFIRST", "-UALT"]);
        compile_with_clang(cc, dir.as_ref(), main_uncond_first_bad, &["-UALT"]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-UALT"],
            main_direct_bad,
            PpRecordScope::Structure,
            |u| {
                let rf = u.file("root_direct_bad.h");
                let legacy = u.ns("legacy");
                let at_stay = before(root_direct_bad, "int stay();");
                assert!(matches!(u.check(rf, at_stay), Err(R::ConditionalArmChangesScope { .. })));
                assert!(matches!(
                    u.check_in(rf, at_stay, legacy),
                    Err(R::ConditionalArmChangesScope { .. })
                ));
            },
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &["-DFIRST", "-UALT"],
            main_cond_first_bad,
            PpRecordScope::Structure,
            |u| {
                let rf = u.file("root_bad_reentry.h");
                let legacy = u.ns("legacy");
                let at_stay = before(root_bad_reentry, "int stay();");
                assert!(u.check(rf, at_stay).is_err());
                assert_eq!(u.check_in(rf, at_stay, legacy), Err(R::UnknownText));
            },
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &["-UALT"],
            main_uncond_first_bad,
            PpRecordScope::Structure,
            |u| {
                let rf = u.file("root_bad_reentry.h");
                let legacy = u.ns("legacy");
                let at_stay = before(root_bad_reentry, "int stay();");
                assert!(
                    matches!(
                        u.check(rf, at_stay),
                        Err(R::ConditionalArmChangesScope { .. } | R::ConditionalEntry { .. })
                    ),
                    "TU-wide must refuse via Rule E or includer R3, got {:?}",
                    u.check(rf, at_stay)
                );
                let ev_sc = u.check_in_ev(rf, at_stay, legacy).unwrap();
                assert_eq!(ev_sc.placement.opening, legacy);
                assert!(ev_sc.assumptions.contains(PlacementAssumptions::A4_GUARD_REENTRY));
            },
        );
    }

    // 3. Strict A4 guard negative controls (non-empty guard `#define G 1`,
    //    `#undef G`, and conditional extra `#define G`), plus `#pragma once`
    //    dominating positive & conditional-first negative.
    let nb_nonempty = "#ifndef NB_ONE_H\n#define NB_ONE_H 1\n#ifdef ALT\n#include_next \"optional.h\"\n#endif\n#endif\n";
    let nb_undef = "#ifndef NB_UNDEF_H\n#define NB_UNDEF_H\n#ifdef ALT\n#include_next \"optional.h\"\n#endif\n#endif\n";
    let nb_once = "#pragma once\n#ifdef ALT\n#include_next \"optional.h\"\n#endif\n";
    std::fs::write(dir.join("nb_nonempty.h"), nb_nonempty).unwrap();
    std::fs::write(dir.join("nb_undef.h"), nb_undef).unwrap();
    std::fs::write(dir.join("nb_once.h"), nb_once).unwrap();
    let root_ne = "#include \"nb_nonempty.h\"\nnamespace legacy {\nint move();\nint stay();\n}\n";
    let root_ud = "#include \"nb_undef.h\"\nnamespace legacy {\nint move();\nint stay();\n}\n";
    let root_po = "#include \"nb_once.h\"\nnamespace legacy {\nint move();\nint stay();\n}\n";
    std::fs::write(dir.join("root_ne.h"), root_ne).unwrap();
    std::fs::write(dir.join("root_ud.h"), root_ud).unwrap();
    std::fs::write(dir.join("root_po.h"), root_po).unwrap();

    let main_ne = "#include \"nb_nonempty.h\"\n#include \"root_ne.h\"\n";
    let main_ud =
        "#include \"nb_undef.h\"\n#ifdef ALT\n#undef NB_UNDEF_H\n#endif\n#include \"root_ud.h\"\n";
    let main_extra_def =
        "#ifdef ALT\n#define NB_UNDEF_H\n#endif\n#include \"nb_undef.h\"\n#include \"root_ud.h\"\n";
    let main_po_uncond = "#include \"nb_once.h\"\n#include \"root_po.h\"\n";
    let main_po_cond = "#ifdef FIRST\n#include \"nb_once.h\"\n#endif\n#include \"root_po.h\"\n";

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for &(label, msrc, rname, rsrc, flags) in &[
            ("nonempty_guard", main_ne, "root_ne.h", root_ne, &["-UALT"][..]),
            ("undef_guard", main_ud, "root_ud.h", root_ud, &["-UALT"][..]),
            ("extra_define_guard", main_extra_def, "root_ud.h", root_ud, &["-UALT"][..]),
            (
                "pragma_once_cond_first",
                main_po_cond,
                "root_po.h",
                root_po,
                &["-DFIRST", "-UALT"][..],
            ),
        ] {
            with_front_end(dir.as_ref(), compat, flags, msrc, PpRecordScope::Structure, |u| {
                let rf = u.file(rname);
                let legacy = u.ns("legacy");
                let at_stay = before(rsrc, "int stay();");
                assert!(u.check(rf, at_stay).is_err(), "{label} {compat} TU-wide must refuse");
                assert_eq!(
                    u.check_in(rf, at_stay, legacy),
                    Err(R::UnknownText),
                    "{label} {compat} scoped must refuse non-A4/non-dominated guard re-entry"
                );
            });
        }
        with_front_end(
            dir.as_ref(),
            compat,
            &["-UALT"],
            main_po_uncond,
            PpRecordScope::Structure,
            |u| {
                let rf = u.file("root_po.h");
                let legacy = u.ns("legacy");
                let at_stay = before(root_po, "int stay();");
                let ev_sc = u.check_in_ev(rf, at_stay, legacy).unwrap();
                assert_eq!(ev_sc.placement.opening, legacy);
                assert!(ev_sc.assumptions.contains(PlacementAssumptions::A4_GUARD_REENTRY));
            },
        );
    }

    // 4. Guard `#undef`'d or `push_macro`-tainted only inside a skipped
    //    include's closure MUST refuse A4 guard re-entry both TU-wide and scoped.
    let f_non_boundary = "#ifndef F_GUARD_H\n#define F_GUARD_H\ninline\n#endif\n";
    let undef_f_hdr = "#undef F_GUARD_H\n";
    let push_undef_f_hdr = "#pragma push_macro(\"F_GUARD_H\")\n#undef F_GUARD_H\n";
    std::fs::write(dir.join("f_guard.h"), f_non_boundary).unwrap();
    std::fs::write(dir.join("undef_f_guard.h"), undef_f_hdr).unwrap();
    std::fs::write(dir.join("push_undef_f_guard.h"), push_undef_f_hdr).unwrap();
    let main_skipped_undef_f = "\
#include \"f_guard.h\"
int g();
#ifdef ALT
#include \"undef_f_guard.h\"
#endif
#include \"f_guard.h\"
namespace legacy { int move(); int stay(); }
";
    let main_skipped_push_undef_f = "\
#include \"f_guard.h\"
int g();
#ifdef ALT
#include \"push_undef_f_guard.h\"
#endif
#include \"f_guard.h\"
namespace legacy { int move(); int stay(); }
";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), main_skipped_undef_f, &["-UALT"]);
        compile_with_clang(cc, dir.as_ref(), main_skipped_push_undef_f, &["-UALT"]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for &(label, msrc) in &[
            ("skipped_inc_undef_guard", main_skipped_undef_f),
            ("skipped_inc_push_macro_undef_guard", main_skipped_push_undef_f),
        ] {
            with_front_end(dir.as_ref(), compat, &["-UALT"], msrc, PpRecordScope::Structure, |u| {
                let legacy = u.ns("legacy");
                let at_stay = before(msrc, "int stay();");
                assert_eq!(
                    u.at(at_stay),
                    Err(R::UnknownText),
                    "{label} {compat} TU-wide must refuse UnknownText"
                );
                assert_eq!(
                    u.at_in(at_stay, legacy),
                    Err(R::UnknownText),
                    "{label} {compat} scoped must refuse UnknownText"
                );
            });
        }
    }
}

/// WP-5271: `Compiler.h`-shaped fixture combining Rule (i) (`A1/A3'-unresolvable`),
/// Rule (ii) (`A2'-platform` for angle `<...>` in `-isystem` without lexing),
/// and guard-skipped re-entry in `root.h` before `namespace proj { ... }`,
/// plus negative controls for `#include_next`, macro-form `#include`, quoted
/// `"..."` in `-isystem`, and angle `<...>` in `-I`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5271_compiler_header_unresolvable_and_platform_assumptions() {
    let dir = scratch::scratch("wp5271-compiler-hdr");
    let sys_dir = dir.join("sys_inc");
    let user_inc_dir = dir.join("user_inc");
    std::fs::create_dir_all(sys_dir.join("sanitizer")).unwrap();
    std::fs::create_dir_all(&user_inc_dir).unwrap();
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    // Put deliberately unbalanced braces in `sys_inc/sanitizer/asan_interface.h`
    // to prove angle `<sanitizer/asan_interface.h>` in `-isystem` is NOT lexed
    // (trusted under A2'(i)), while quoted `"sanitizer/asan_interface.h"` IS
    // lexed and refuses!
    std::fs::write(
        sys_dir.join("sanitizer/asan_interface.h"),
        "/* platform header under -isystem */\nnamespace platform_only_unbal {\n",
    )
    .unwrap();
    std::fs::write(user_inc_dir.join("user_bad.h"), "namespace user_unbal {\n").unwrap();

    let compiler_h = "\
#ifndef COMPILER_FIXTURE_H
#define COMPILER_FIXTURE_H
#if defined(_MSC_VER)
#include <nonexistent_sal.h>
#endif
#if defined(ENABLE_SANITIZER)
#include <sanitizer/asan_interface.h>
#endif
#endif
";
    let root_h = "\
#include \"compiler_fixture.h\"
namespace proj {
int move();
int stay();
}
";
    let main_src = "#include \"compiler_fixture.h\"\n#include \"root.h\"\n";
    std::fs::write(dir.join("compiler_fixture.h"), compiler_h).unwrap();
    std::fs::write(dir.join("root.h"), root_h).unwrap();

    let isys = format!("-isystem{}", sys_dir.display());
    let iuser = format!("-I{}", user_inc_dir.display());
    let base_flags = [isys.as_str(), iuser.as_str(), "-U_MSC_VER", "-UENABLE_SANITIZER"];

    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), main_src, &base_flags);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &base_flags, main_src, scope, |u| {
                let rf = u.file("root.h");
                let proj = u.ns("proj");
                let at_stay = before(root_h, "int stay();");

                let ev_tu = u.check_ev(rf, at_stay).unwrap_or_else(|e| {
                    panic!("compiler fixture {compat} {scope:?} TU-wide: {e:?}")
                });
                assert_eq!(ev_tu.placement.opening, proj);
                assert!(
                    ev_tu.assumptions.contains(PlacementAssumptions::A1_A3_UNRESOLVABLE),
                    "TU-wide must record A1/A3'-unresolvable: {:?}",
                    ev_tu.assumptions.tags()
                );
                assert!(
                    ev_tu.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                    "TU-wide must record A2'-platform: {:?}",
                    ev_tu.assumptions.tags()
                );
                let tags = ev_tu.assumptions.tags();
                assert!(tags.contains(&"A1/A3'-unresolvable"));
                assert!(tags.contains(&"A2'-platform"));

                let ev_sc = u.check_in_ev(rf, at_stay, proj).unwrap_or_else(|e| {
                    panic!("compiler fixture {compat} {scope:?} scoped: {e:?}")
                });
                assert_eq!(ev_sc.placement.opening, proj);
                assert!(
                    ev_sc.assumptions.contains(PlacementAssumptions::A1_A3_UNRESOLVABLE),
                    "scoped must record A1/A3'-unresolvable: {:?}",
                    ev_sc.assumptions.tags()
                );
                assert!(
                    ev_sc.assumptions.contains(PlacementAssumptions::A2_PLATFORM),
                    "scoped must record A2'-platform: {:?}",
                    ev_sc.assumptions.tags()
                );
            });
        }
    }

    // Negative controls:
    // 1. `#include_next` stays refused.
    // 2. Macro-form `#include SAL_HDR` stays refused.
    // 3. Quoted `"sanitizer/asan_interface.h"` (even in `-isystem`) is lexed and refuses!
    // 4. Angle `<user_bad.h>` in `-I` (NOT `-isystem`/resource-dir) is lexed and refuses!
    let neg_cases: &[(&str, &str)] = &[
        (
            "include_next_refused",
            "#if defined(_MSC_VER)\n#include_next <nonexistent_sal.h>\n#endif\nnamespace proj {\nint move();\nint stay();\n}\n",
        ),
        (
            "macro_form_refused",
            "#if defined(_MSC_VER)\n#include SAL_HDR\n#endif\nnamespace proj {\nint move();\nint stay();\n}\n",
        ),
        (
            "quoted_in_isystem_still_lexed_and_refused",
            "#if defined(ENABLE_SANITIZER)\n#include \"sanitizer/asan_interface.h\"\n#endif\nnamespace proj {\nint move();\nint stay();\n}\n",
        ),
        (
            "angle_in_user_I_still_lexed_and_refused",
            "#if defined(ENABLE_SANITIZER)\n#include <user_bad.h>\n#endif\nnamespace proj {\nint move();\nint stay();\n}\n",
        ),
    ];
    for &(label, src) in neg_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &base_flags);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &base_flags, src, scope, |u| {
                    let proj = u.ns("proj");
                    let at_stay = before(src, "int stay();");
                    assert!(
                        matches!(u.at(at_stay), Err(R::ConditionalArmChangesScope { .. })),
                        "{label} {compat} {scope:?} TU-wide must refuse, got {:?}",
                        u.at(at_stay)
                    );
                    assert!(
                        matches!(u.at_in(at_stay, proj), Err(R::ConditionalArmChangesScope { .. })),
                        "{label} {compat} {scope:?} scoped must refuse, got {:?}",
                        u.at_in(at_stay, proj)
                    );
                });
            }
        }
    }
}

/// WP-5274 Rules (1) & (2): differing-definition head-neutral macros
/// (`R2_HEAD_NEUTRAL_MACRO`), feature-test operator & wrapper operand
/// exemptions (`A3_FEATURE_TEST_OPERAND`), balanced `do { ... } while (0)`
/// function-like macros, Hazard Control, and negative controls.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5274_head_neutral_macros_and_feature_test_operands() {
    let dir = scratch::scratch("wp5274-head-neutral-and-ft");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    // Fixture (a): differing-definition attribute macro + wrapper feature test.
    let attr_src = "\
#define HAS_ATTR(x) __has_cpp_attribute(x)
#if HAS_ATTR(nodiscard) >= 201907L
#define ATTR [[nodiscard]]
#else
#define ATTR
#endif
ATTR int check();
namespace legacy { int move(); int stay(); }
";
    let attr_in_ns = "\
#define HAS_ATTR(x) __has_cpp_attribute(x)
#if HAS_ATTR(nodiscard) >= 201907L
#define ATTR [[nodiscard]]
#else
#define ATTR
#endif
namespace legacy { ATTR int move(); int stay(); }
";

    // Fixture (b): wrapper feature-test operand `gnu::visibility` + differing-def
    // visibility attribute macro.
    let vis_src = "\
#define HAS_ATTR(x) __has_cpp_attribute(x)
#if HAS_ATTR(gnu::visibility)
#endif
#if !(defined(_AIX) && defined(__GNUC__) && !defined(__clang__))
#define VIS __attribute__((visibility(\"hidden\")))
#else
#define VIS
#endif
VIS int checked;
namespace legacy { int move(); int stay(); }
";
    let vis_in_ns = "\
#define HAS_ATTR(x) __has_cpp_attribute(x)
#if HAS_ATTR(gnu::visibility)
#endif
#if !(defined(_AIX) && defined(__GNUC__) && !defined(__clang__))
#define VIS __attribute__((visibility(\"hidden\")))
#else
#define VIS
#endif
namespace legacy { VIS int move(); int stay(); }
";

    for &(label, src, expect_sc_tags) in &[
        ("fixture_a", attr_src, false),
        ("fixture_a_in_ns", attr_in_ns, true),
        ("fixture_b", vis_src, false),
        ("fixture_b_in_ns", vis_in_ns, true),
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-std=c++17"]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, scope, |u| {
                    let legacy = u.ns("legacy");
                    let at_stay = before(src, "int stay();");
                    let ev_tu = u
                        .at_ev(at_stay)
                        .unwrap_or_else(|e| panic!("{label} {compat} {scope:?} TU-wide: {e:?}"));
                    assert_eq!(ev_tu.placement.opening, legacy);
                    assert!(
                        ev_tu.assumptions.contains(PlacementAssumptions::R2_HEAD_NEUTRAL_MACRO),
                        "{label} {compat} TU-wide missing R2_HEAD_NEUTRAL_MACRO: {:?}",
                        ev_tu.assumptions.tags()
                    );
                    assert!(
                        ev_tu.assumptions.contains(PlacementAssumptions::A3_FEATURE_TEST_OPERAND),
                        "{label} {compat} TU-wide missing A3_FEATURE_TEST_OPERAND: {:?}",
                        ev_tu.assumptions.tags()
                    );
                    let tags = ev_tu.assumptions.tags();
                    assert!(tags.contains(&"R2-head-neutral-macro"));
                    assert!(tags.contains(&"A3'-feature-test-operand"));

                    let ev_sc = u
                        .at_in_ev(at_stay, legacy)
                        .unwrap_or_else(|e| panic!("{label} {compat} {scope:?} scoped: {e:?}"));
                    assert_eq!(ev_sc.placement.opening, legacy);
                    if expect_sc_tags {
                        assert!(
                            ev_sc.assumptions.contains(PlacementAssumptions::R2_HEAD_NEUTRAL_MACRO)
                        );
                        assert!(
                            ev_sc
                                .assumptions
                                .contains(PlacementAssumptions::A3_FEATURE_TEST_OPERAND)
                        );
                    }
                });
            }
        }
    }

    // Fixture (g): balanced `do { ... } while (0)` function-like differing-def
    // macro (`MY_UNREACHABLE`), tested across default, `-DNDEBUG`, and
    // `-DNDEBUG -DMY_UNREACHABLE_OPTIMIZE=1`.
    let unreachable_src = "\
void unreachable_impl(const char *msg = nullptr);
#ifndef NDEBUG
#define MY_UNREACHABLE(msg) do { unreachable_impl(msg); } while (0)
#elif defined(MY_UNREACHABLE_OPTIMIZE)
#define MY_UNREACHABLE(msg) do { __builtin_unreachable(); } while (0)
#else
#define MY_UNREACHABLE(msg) do { unreachable_impl(); } while (0)
#endif
inline void helper(int x) {
  if (x < 0)
    MY_UNREACHABLE(\"bad\");
}
namespace legacy { int move(); int stay(); }
";
    for flags in [
        &["-std=c++17"][..],
        &["-std=c++17", "-DNDEBUG"][..],
        &["-std=c++17", "-DNDEBUG", "-DMY_UNREACHABLE_OPTIMIZE=1"][..],
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), unreachable_src, flags);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, flags, unreachable_src, scope, |u| {
                    let legacy = u.ns("legacy");
                    let at_stay = before(unreachable_src, "int stay();");
                    let ev_tu = u.at_ev(at_stay).unwrap_or_else(|e| {
                        panic!("fixture_g {flags:?} {compat} {scope:?} TU-wide: {e:?}")
                    });
                    assert_eq!(ev_tu.placement.opening, legacy);
                    assert!(
                        ev_tu.assumptions.contains(PlacementAssumptions::R2_HEAD_NEUTRAL_MACRO),
                        "fixture_g {flags:?} {compat} TU-wide missing R2_HEAD_NEUTRAL_MACRO: {:?}",
                        ev_tu.assumptions.tags()
                    );
                    let ev_sc = u.at_in_ev(at_stay, legacy).unwrap_or_else(|e| {
                        panic!("fixture_g {flags:?} {compat} {scope:?} scoped: {e:?}")
                    });
                    assert_eq!(ev_sc.placement.opening, legacy);
                });
            }
        }
    }

    // HAZARD CONTROL: MUST KEEP REFUSING BOTH TU-wide AND scoped (in both
    // `-UALT` and `-DALT`, and even with A5 ON!).
    let hazard_control = "\
#ifdef ALT
#define ATTR namespace hidden {
#define END }
#else
#define ATTR
#define END
#endif
ATTR
namespace legacy { int move(); int stay(); }
END
";
    let a5_on = PlacementOptions::with_a5_discover_all();
    for flag in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), hazard_control, &["-std=c++17", flag]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(
                    dir.as_ref(),
                    compat,
                    &["-std=c++17", flag],
                    hazard_control,
                    scope,
                    |u| {
                        let legacy = u.ns("legacy");
                        let at_stay = before(hazard_control, "int stay();");
                        assert!(
                            u.at(at_stay).is_err(),
                            "hazard_control {flag} {compat} {scope:?} TU-wide must refuse"
                        );
                        assert!(
                            u.at_in(at_stay, legacy).is_err(),
                            "hazard_control {flag} {compat} {scope:?} scoped must refuse"
                        );
                        assert!(
                            u.at_opts(at_stay, &a5_on).is_err(),
                            "hazard_control {flag} {compat} {scope:?} A5-ON TU-wide must refuse"
                        );
                        assert!(
                            u.at_in_opts(at_stay, legacy, &a5_on).is_err(),
                            "hazard_control {flag} {compat} {scope:?} A5-ON scoped must refuse"
                        );
                    },
                );
            }
        }
    }

    // Required negative controls for Rules (1) & (2):
    let neg_cases: &[(&str, &str, &[&str])] = &[
        // Differing def where one arm has a brace (`{`).
        (
            "diff_def_with_brace",
            "#ifdef ALT\n#define BAD {\n#else\n#define BAD\n#endif\nBAD\nvoid f();\n#ifdef ALT\n}\n#endif\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        // Differing def where one arm has a scope keyword (`extern`).
        (
            "diff_def_with_scope_keyword",
            "#ifdef ALT\n#define BAD extern \"C\"\n#else\n#define BAD\n#endif\nBAD void f();\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        // Function-like differing-def macro invoked with unbalanced `{` & `namespace`.
        (
            "func_like_wrap_namespace_open",
            "#ifdef ALT\n#define WRAP(x) x\n#else\n#define WRAP(x)\n#endif\nWRAP(namespace hidden {)\nvoid f();\nWRAP(})\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        // Function-like differing-def macro invoked with scope keyword `extern`.
        (
            "func_like_wrap_extern_kw",
            "#ifdef ALT\n#define WRAP(x) x\n#else\n#define WRAP(x)\n#endif\nWRAP(extern \"C\") void f();\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        // Function-like differing-def macro invoked with a Fixed macro expanding to `extern "C"`.
        (
            "func_like_wrap_indirect_extern_kw",
            "#define EXT_C extern \"C\"\n#ifdef ALT\n#define WRAP(x) x\n#else\n#define WRAP(x)\n#endif\nWRAP(EXT_C) void f();\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        // Feature-test wrapper that ALSO tests `defined(x)` outside `__has_cpp_attribute`.
        (
            "bad_ft_wrapper_with_defined",
            "#define BAD(x) (__has_cpp_attribute(x) && defined(x))\n#if BAD(visibility)\n#endif\n#ifdef ALT\n#define VIS __attribute__((visibility(\"hidden\")))\n#else\n#define VIS\n#endif\nVIS int checked;\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        // Feature-test wrapper that ALSO evaluates `x` outside `__has_cpp_attribute`.
        (
            "bad_ft_wrapper_uses_param_outside",
            "#define BAD(x) (__has_cpp_attribute(x) && x)\n#if BAD(visibility)\n#endif\n#ifdef ALT\n#define VIS __attribute__((visibility(\"hidden\")))\n#else\n#define VIS\n#endif\nVIS int checked;\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        // Conditionally redefined feature-test wrapper must NOT exempt operand.
        (
            "cond_redefined_ft_wrapper",
            "#ifdef ALT\n#define HAS_ATTR(x) x\n#else\n#define HAS_ATTR(x) __has_cpp_attribute(x)\n#endif\n#if HAS_ATTR(visibility)\n#endif\n#ifdef ALT\n#define VIS __attribute__((visibility(\"hidden\")))\n#else\n#define VIS\n#endif\nVIS int checked;\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        // Explicit `defined(visibility)` STILL marks `visibility` open despite `HAS_ATTR`.
        (
            "explicit_defined_still_taints_operand",
            "#define HAS_ATTR(x) __has_cpp_attribute(x)\n#if HAS_ATTR(gnu::visibility)\n#endif\n#if defined(visibility)\n#endif\n#ifdef ALT\n#define VIS __attribute__((visibility(\"hidden\")))\n#else\n#define VIS\n#endif\nVIS int checked;\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
    ];
    for &(label, src, flags) in neg_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, flags);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, flags, src, PpRecordScope::Structure, |u| {
                let at_stay = before(src, "int stay();");
                assert!(
                    u.at(at_stay).is_err(),
                    "{label} {compat} TU-wide must refuse, got {:?}",
                    u.at(at_stay)
                );
            });
        }
        let expected = match label {
            "bad_ft_wrapper_uses_param_outside" => 206,
            "explicit_defined_still_taints_operand" => 245,
            "cond_redefined_ft_wrapper" => 255,
            _ => continue,
        };
        assert_eq!(before(src, "int stay();"), expected, "{label}");
        assert_wp5295_known_visibility(dir.as_ref(), src, expected);
    }
}

fn assert_wp5295_known_visibility(dir: &std::path::Path, src: &str, cut: usize) {
    let allow = PlacementOptions::with_a5_allowlist(["visibility"]);
    let allow_a6 = allow.clone().with_a6_observed_configurations(true);
    let discover = PlacementOptions::with_a5_discover_all();
    let discover_a6 = discover.clone().with_a6_observed_configurations(true);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for flag in ["-UALT", "-DALT"] {
            with_front_end(
                dir,
                compat,
                &["-std=c++17", flag],
                src,
                PpRecordScope::Structure,
                |u| {
                    let allowed = u.at_opts(cut, &allow).unwrap();
                    assert_eq!(allowed.placement.opening, u.ns("legacy"));
                    assert_eq!(
                        allowed.assumed_external_macros,
                        AssumedExternalMacros::Known(["visibility".to_owned()].into())
                    );
                    assert!(
                        allowed
                            .assumptions
                            .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
                    );
                    assert_eq!(allowed.assumed_observed_arms, AssumedObservedArms::None);
                    for options in [&allow_a6, &discover, &discover_a6] {
                        assert_eq!(
                            u.at_opts(cut, options),
                            Ok(allowed.clone()),
                            "{compat} {flag} {cut}"
                        );
                    }
                    let a6 = u.at_opts(cut, &PlacementOptions::with_a6());
                    if flag == "-UALT" {
                        assert!(
                            a6.unwrap().assumed_observed_arms.known().is_some(),
                            "{compat} {cut}"
                        );
                    } else {
                        assert!(a6.is_err(), "{compat} {cut}");
                    }
                },
            );
        }
    }
}

/// WP-5274 Rule (3) & Addition (d): paired identical-condition chains
/// (fixtures `(c)` and nested `(c')`), paired linkage macros (fixture `(d)`),
/// cut-between-pair refusals, and all invariance/structure negative controls.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5274_paired_chains_and_paired_linkage_macros() {
    let dir = scratch::scratch("wp5274-paired-chains");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    // Fixture (c): paired `#ifdef __cplusplus` `extern "C"` chains.
    let extern_cxx = "\
#ifdef __cplusplus
extern \"C\" {
#endif
void f();
#ifdef __cplusplus
}
#endif
namespace legacy { int move(); int stay(); }
";
    // Equivalent normalized spelling (`#ifdef __cplusplus` <-> `#if defined(__cplusplus)`).
    let extern_cxx_norm = "\
#ifdef __cplusplus
extern \"C\" {
#endif
void f();
#if defined(__cplusplus)
}
#endif
namespace legacy { int move(); int stay(); }
";
    // Fixture (c'): nested paired chains inside `#ifdef ASAN_BUILD ... #endif`.
    let nested_asan = "\
#ifdef ASAN_BUILD
#ifdef __cplusplus
extern \"C\" {
#endif
void f();
#ifdef __cplusplus
}
#endif
#endif
namespace legacy { int move(); int stay(); }
";
    // Fixture (d): paired linkage macros (`C_BEGIN` / `C_END`).
    let paired_macro_src = "\
#ifdef __cplusplus
#define C_BEGIN extern \"C\" {
#define C_END }
#else
#define C_BEGIN
#define C_END
#endif
C_BEGIN
void f();
C_END
namespace legacy { int move(); int stay(); }
";
    // Header-defined paired linkage macros + header-contained paired chains +
    // skipped-include paired chains.
    std::fs::write(
        dir.join("extern_c_defs.h"),
        "\
#ifndef EXTERN_C_DEFS_H
#define EXTERN_C_DEFS_H
#ifdef __cplusplus
#define HDR_C_BEGIN extern \"C\" {
#define HDR_C_END }
#else
#define HDR_C_BEGIN
#define HDR_C_END
#endif
#endif
",
    )
    .unwrap();
    std::fs::write(
        dir.join("c_api.h"),
        "\
#ifndef C_API_H
#define C_API_H
#ifdef __cplusplus
extern \"C\" {
#endif
void api_fn();
#ifdef __cplusplus
}
#endif
#endif
",
    )
    .unwrap();
    let paired_macro_hdr_main = "\
#include \"extern_c_defs.h\"
HDR_C_BEGIN
void f();
HDR_C_END
namespace legacy { int move(); int stay(); }
";
    let included_chain_main = "\
#include \"c_api.h\"
namespace legacy { int move(); int stay(); }
";
    let skipped_chain_main = "\
#ifdef ALT_C_API
#include \"c_api.h\"
#endif
namespace legacy { int move(); int stay(); }
";

    for &(label, src, flags, check_between_f) in &[
        ("fixture_c", extern_cxx, &["-std=c++17"][..], true),
        ("fixture_c_norm", extern_cxx_norm, &["-std=c++17"][..], true),
        ("fixture_c_prime_on", nested_asan, &["-std=c++17", "-DASAN_BUILD"][..], true),
        ("fixture_c_prime_off", nested_asan, &["-std=c++17", "-UASAN_BUILD"][..], false),
        ("fixture_d", paired_macro_src, &["-std=c++17"][..], true),
        ("fixture_d_hdr", paired_macro_hdr_main, &["-std=c++17"][..], true),
        ("included_chain", included_chain_main, &["-std=c++17"][..], false),
        ("skipped_chain", skipped_chain_main, &["-std=c++17", "-UALT_C_API"][..], false),
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, flags);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, flags, src, scope, |u| {
                    let legacy = u.ns("legacy");
                    let at_stay = before(src, "int stay();");
                    let ev_tu = u.at_ev(at_stay).unwrap_or_else(|e| {
                        panic!("{label} {flags:?} {compat} {scope:?} TU-wide: {e:?}")
                    });
                    assert_eq!(ev_tu.placement.opening, legacy);
                    assert!(
                        ev_tu.assumptions.contains(PlacementAssumptions::R1_PAIRED_CHAINS),
                        "{label} {compat} TU-wide missing R1_PAIRED_CHAINS: {:?}",
                        ev_tu.assumptions.tags()
                    );
                    assert!(ev_tu.assumptions.tags().contains(&"R1-paired-chains"));

                    let ev_sc = u.at_in_ev(at_stay, legacy).unwrap_or_else(|e| {
                        panic!("{label} {flags:?} {compat} {scope:?} scoped: {e:?}")
                    });
                    assert_eq!(ev_sc.placement.opening, legacy);
                    if !matches!(label, "included_chain" | "skipped_chain") {
                        assert!(
                            ev_sc.assumptions.contains(PlacementAssumptions::R1_PAIRED_CHAINS),
                            "{label} {compat} scoped missing R1_PAIRED_CHAINS: {:?}",
                            ev_sc.assumptions.tags()
                        );
                    }

                    // Cut BETWEEN the paired opener and closer (`void f();`) MUST REFUSE!
                    if check_between_f {
                        let at_f = before(src, "void f();");
                        assert!(
                            u.at(at_f).is_err(),
                            "{label} {compat} cut at `void f();` between pair must refuse, got {:?}",
                            u.at(at_f)
                        );
                    }
                });
            }
        }
    }

    // Cut strictly between paired non-linkage chains (`#ifdef ALT / namespace hidden {`)
    // MUST REFUSE at `void f();` even when `ALT` is OFF (where step 4 does not
    // reject `InsideLinkageOrExport`)!
    let between_ns_chain = "\
#ifdef ALT
namespace hidden {
#endif
void f();
#ifdef ALT
}
#endif
namespace legacy { int move(); int stay(); }
";
    for flag in ["-UALT", "-DALT"] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), between_ns_chain, &["-std=c++17", flag]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", flag],
                between_ns_chain,
                PpRecordScope::Structure,
                |u| {
                    let at_f = before(between_ns_chain, "void f();");
                    assert!(
                        matches!(u.at(at_f), Err(R::ConditionalArmChangesScope { .. })),
                        "between_ns_chain {flag} {compat} at `void f();` must refuse ConditionalArmChangesScope, got {:?}",
                        u.at(at_f)
                    );
                    let at_stay = before(between_ns_chain, "int stay();");
                    let ev = u.at_ev(at_stay).unwrap();
                    assert!(ev.assumptions.contains(PlacementAssumptions::R1_PAIRED_CHAINS));
                },
            );
        }
    }

    // Required negative controls for Rule (3) & Addition (d):
    std::fs::write(dir.join("undef_flag.h"), "#undef FLAG\n").unwrap();
    let neg_cases: &[(&str, &str, &[&str])] = &[
        // Intervening `#undef` of tested name between C1 and C2.
        (
            "pair_intervening_undef",
            "#ifdef FLAG\nnamespace hidden {\n#endif\n#undef FLAG\nvoid f();\n#ifdef FLAG\n}\n#endif\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UFLAG"],
        ),
        // Intervening `#define` of tested name between C1 and C2.
        (
            "pair_intervening_define",
            "#ifndef FLAG\nnamespace hidden {\n#endif\n#define FLAG 1\nvoid f();\n#ifndef FLAG\n}\n#endif\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-DFLAG=1"],
        ),
        // Intervening `#include` that `#undef`s the tested name between C1 and C2.
        (
            "pair_intervening_include_undef",
            "#ifdef FLAG\nnamespace hidden {\n#endif\n#include \"undef_flag.h\"\nvoid f();\n#ifdef FLAG\n}\n#endif\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UFLAG"],
        ),
        // Different conditions (`#ifdef A` vs `#ifdef B`).
        (
            "pair_different_conditions",
            "#ifdef A\nnamespace hidden {\n#endif\nvoid f();\n#ifdef B\n}\n#endif\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UA", "-UB"],
        ),
        // Context-sensitive `__LINE__` in condition.
        (
            "pair_line_builtin",
            "#if __LINE__ > 1000\nnamespace hidden {\n#endif\nvoid f();\n#if __LINE__ > 1000\n}\n#endif\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17"],
        ),
        // Context-sensitive `__COUNTER__` in condition (via macro indirection).
        (
            "pair_counter_via_macro",
            "#define CNT_COND (__COUNTER__ > 100)\n#if CNT_COND\nnamespace hidden {\n#endif\nvoid f();\n#if CNT_COND\n}\n#endif\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17"],
        ),
        // Paired macro: unmatched `C_BEGIN` (no `C_END` before `at`).
        (
            "paired_macro_unmatched_open",
            "#ifdef ALT\n#define C_BEGIN namespace hidden {\n#define C_END }\n#else\n#define C_BEGIN\n#define C_END\n#endif\nC_BEGIN\nvoid f();\nnamespace legacy { int move(); int stay(); }\nC_END\n",
            &["-std=c++17", "-UALT"],
        ),
        // Paired macro: arm mismatch (`C_BEGIN` opens `{` in arm 2 while `C_END` is empty).
        (
            "paired_macro_arm_mismatch",
            "#ifdef A\n#define C_BEGIN namespace hidden {\n#define C_END }\n#elif defined(B)\n#define C_BEGIN namespace hidden {\n#define C_END\n#else\n#define C_BEGIN\n#define C_END\n#endif\nC_BEGIN\nvoid f();\nC_END\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UA", "-UB"],
        ),
        // Paired macro: intervening `#undef C_END`.
        (
            "paired_macro_intervening_undef",
            "#ifdef ALT\n#define C_BEGIN namespace hidden {\n#define C_END }\n#else\n#define C_BEGIN\n#define C_END\n#endif\nC_BEGIN\nvoid f();\n#undef C_END\n#define C_END\nC_END\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        // Interleaved chain and paired macro (non-LIFO).
        (
            "interleaved_chain_and_macro",
            "#ifdef ALT\n#define C_BEGIN namespace h2 {\n#define C_END }\n#else\n#define C_BEGIN\n#define C_END\n#endif\n#ifdef ALT\nnamespace h1 {\n#endif\nC_BEGIN\nvoid f();\n#ifdef ALT\n}\n#endif\nC_END\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
    ];
    for &(label, src, flags) in neg_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, flags);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, flags, src, PpRecordScope::Structure, |u| {
                let at_stay = before(src, "int stay();");
                assert!(
                    u.at(at_stay).is_err(),
                    "{label} {compat} TU-wide must refuse, got {:?}",
                    u.at(at_stay)
                );
            });
        }
    }
}

/// WP-5274 Addition (e) & Fixture (f): caller opt-in `A5-external-defs-neutral`
/// (OFF by default). Externally definable macros (`UINT64_MAX`, `PATH_MAX`)
/// stay refused by default, certify when A5 is enabled
/// (carrying `A5_EXTERNAL_DEFS_NEUTRAL`), and still refuse when an in-TU
/// `#define` contains `{` or `namespace`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5274_a5_external_defs_neutral_opt_in() {
    let dir = scratch::scratch("wp5274-a5-opt-in");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let a5_off = PlacementOptions::default();
    let a5_on = PlacementOptions::with_a5_discover_all();

    // Fixture (e): `UINT64_MAX` definedness test before `namespace legacy`.
    let uint64_max_src = "\
#if !defined(UINT64_MAX)
#define UINT64_MAX 0xffffffffffffffffULL
#endif
unsigned long long x = UINT64_MAX;
namespace legacy { int move(); int stay(); }
";
    // Inside `namespace legacy` variant so scoped query also exercises A5.
    let uint64_max_in_ns = "\
#if !defined(UINT64_MAX)
#define UINT64_MAX 0xffffffffffffffffULL
#endif
namespace legacy { unsigned long long x = UINT64_MAX; int stay(); }
";
    // Fixture (f): `PATH_MAX` definedness test before `namespace legacy`.
    let path_max_src = "\
#ifndef PATH_MAX
#define PATH_MAX 4096
#endif
int max_len = PATH_MAX;
namespace legacy { int move(); int stay(); }
";

    for &(label, src, in_ns) in &[
        ("fixture_e_uint64_max", uint64_max_src, false),
        ("fixture_e_uint64_max_in_ns", uint64_max_in_ns, true),
        ("fixture_f_path_max", path_max_src, false),
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-std=c++17"]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, scope, |u| {
                    let legacy = u.ns("legacy");
                    let at_stay = before(src, "int stay();");

                    // A5 OFF (default): MUST REFUSE TU-wide (and scoped if inside `legacy`).
                    assert!(
                        matches!(u.at(at_stay), Err(R::ConditionalArmChangesScope { .. })),
                        "{label} {compat} {scope:?} A5-OFF TU-wide must refuse, got {:?}",
                        u.at(at_stay)
                    );
                    assert!(u.at_opts(at_stay, &a5_off).is_err());
                    if in_ns {
                        assert!(
                            u.at_in(at_stay, legacy).is_err(),
                            "{label} {compat} A5-OFF scoped must refuse"
                        );
                    } else {
                        let ev_sc_off = u.at_in_ev(at_stay, legacy).unwrap();
                        assert!(
                            !ev_sc_off
                                .assumptions
                                .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
                        );
                    }

                    // A5 ON: MUST CERTIFY `Ok` and carry `A5_EXTERNAL_DEFS_NEUTRAL`.
                    let ev_tu_on = u.at_opts(at_stay, &a5_on).unwrap_or_else(|e| {
                        panic!("{label} {compat} {scope:?} A5-ON TU-wide: {e:?}")
                    });
                    assert_eq!(ev_tu_on.placement.opening, legacy);
                    assert!(
                        ev_tu_on
                            .assumptions
                            .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL),
                        "{label} {compat} A5-ON TU-wide missing A5 tag: {:?}",
                        ev_tu_on.assumptions.tags()
                    );
                    assert!(ev_tu_on.assumptions.tags().contains(&"A5-external-defs-neutral"));

                    let ev_sc_on = u.at_in_opts(at_stay, legacy, &a5_on).unwrap_or_else(|e| {
                        panic!("{label} {compat} {scope:?} A5-ON scoped: {e:?}")
                    });
                    assert_eq!(ev_sc_on.placement.opening, legacy);
                    if in_ns {
                        assert!(
                            ev_sc_on
                                .assumptions
                                .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL),
                            "{label} {compat} A5-ON scoped missing A5 tag: {:?}",
                            ev_sc_on.assumptions.tags()
                        );
                    }
                });
            }
        }
    }

    // Negative controls with A5 ON: any read definition (including in-TU
    // `#define`s and this run's active `-D` definitions) containing `{` or a
    // scope/linkage keyword MUST STILL REFUSE even when A5 is enabled!
    let a5_neg_cases: &[(&str, &str, &[&str])] = &[
        (
            "a5_on_in_tu_namespace_open",
            "#if !defined(BAD_EXT)\n#define BAD_EXT namespace hidden {\n#endif\nBAD_EXT\nvoid f();\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-DBAD_EXT="],
        ),
        (
            "a5_on_in_tu_scope_kw",
            "#if !defined(BAD_KW)\n#define BAD_KW extern \"C\"\n#endif\nBAD_KW void f();\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-DBAD_KW="],
        ),
        (
            "a5_on_cmdline_inline_scope_kw",
            "#ifndef ATTR\n#define ATTR\n#endif\nATTR\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-DATTR=inline"],
        ),
        (
            "a5_on_cmdline_namespace_open",
            "#ifndef ATTR\n#define ATTR\n#endif\nATTR\nnamespace legacy { int move(); int stay(); }\n#ifdef ATTR_CLOSE\n}\n#endif\n",
            &["-std=c++17", "-DATTR=namespace q {", "-DATTR_CLOSE"],
        ),
    ];
    for &(label, src, flags) in a5_neg_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, flags);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, flags, src, PpRecordScope::Structure, |u| {
                let at_stay = before(src, "int stay();");
                assert!(
                    u.at_opts(at_stay, &a5_on).is_err(),
                    "{label} {compat} A5-ON TU-wide must still refuse, got {:?}",
                    u.at_opts(at_stay, &a5_on)
                );
            });
        }
    }
}

/// WP-5274 Fixture (h): Hazard control — conditional includer entering a
/// guarded header inside a different namespace (`namespace other { #ifdef
/// ALT_HDR \n #include "guarded_h.h" \n #endif }`) followed by TU-scope
/// `#include "guarded_h.h"` MUST KEEP REFUSING TU-wide (`ConditionalEntry` /
/// `OpeningSpansFiles`), while scoped (`outer = legacy`) certifies under
/// `-UALT_HDR`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5274_conditional_includer_hazard_control() {
    let dir = scratch::scratch("wp5274-cond-includer-hazard");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let guarded_hdr = "\
#ifndef GUARD_5274_H
#define GUARD_5274_H
namespace legacy {
int move();
int stay();
}
#endif
";
    let once_hdr = "\
#pragma once
namespace legacy {
int move();
int stay();
}
";
    std::fs::write(dir.join("guarded_5274.h"), guarded_hdr).unwrap();
    std::fs::write(dir.join("once_5274.h"), once_hdr).unwrap();

    let main_guarded = "\
namespace other {
#ifdef ALT_HDR
#include \"guarded_5274.h\"
#endif
}
#include \"guarded_5274.h\"
";
    let main_once = "\
namespace other {
#ifdef ALT_HDR
#include \"once_5274.h\"
#endif
}
#include \"once_5274.h\"
";

    for &(label, main_src, hdr_name, hdr_src) in &[
        ("ifndef_guard", main_guarded, "guarded_5274.h", guarded_hdr),
        ("pragma_once", main_once, "once_5274.h", once_hdr),
    ] {
        for flag in ["-UALT_HDR", "-DALT_HDR"] {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), main_src, &["-std=c++17", flag]);
            }
            for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                    with_front_end(
                        dir.as_ref(),
                        compat,
                        &["-std=c++17", flag],
                        main_src,
                        scope,
                        |u| {
                            let hf = u.file(hdr_name);
                            let legacy = u.ns("legacy");
                            let at_stay = before(hdr_src, "int stay();");
                            let got_tu = u.check(hf, at_stay);
                            if flag == "-UALT_HDR" {
                                assert_eq!(
                                    got_tu,
                                    Err(R::ConditionalEntry { file: hf }),
                                    "{label} {flag} {compat} {scope:?} TU-wide must refuse ConditionalEntry"
                                );
                                let p_sc = u.check_in(hf, at_stay, legacy).unwrap_or_else(|e| {
                                    panic!("{label} {flag} {compat} {scope:?} scoped: {e:?}")
                                });
                                assert_eq!(p_sc.opening, legacy);
                            } else {
                                assert_eq!(
                                    got_tu,
                                    Err(R::OpeningSpansFiles),
                                    "{label} {flag} {compat} {scope:?} TU-wide must refuse OpeningSpansFiles"
                                );
                            }
                        },
                    );
                }
            }
        }
    }
}

/// Asserts that `offset` is admitted at the end of a namespace opening by
/// `placement_admissible`, `placement_admissible_in(..., u.ast.tu)`, and
/// `placement_admissible_in(..., outer)` for every `outer` in `outers`,
/// returning `opening`, `prev_name` (and optional `DeclKind`), and `next: None`.
fn assert_opening_end_admitted(
    u: &Unit<'_>,
    offset: usize,
    opening: DeclId,
    outers: &[DeclId],
    prev_name: Option<&str>,
    prev_kind: Option<DeclKind>,
    ctx: &str,
) {
    let p = u.at(offset).unwrap_or_else(|e| panic!("{ctx} @{offset}: expected Ok, got {e:?}"));
    assert_eq!(p.opening, opening, "{ctx} @{offset}: opening");
    assert_eq!(u.name(p.prev), prev_name, "{ctx} @{offset}: prev");
    if let Some(kind) = prev_kind {
        let prev = p.prev.unwrap_or_else(|| panic!("{ctx} @{offset}: expected prev decl"));
        assert_eq!(u.ast.decls.get(prev).kind(), kind, "{ctx} @{offset}: prev kind");
    }
    assert_eq!(p.next, None, "{ctx} @{offset}: next");
    assert_eq!(u.at_in(offset, u.ast.tu), Ok(p), "{ctx} @{offset}: outer=tu");
    for &outer in outers {
        assert_eq!(u.at_in(offset, outer), Ok(p), "{ctx} @{offset}: outer={outer:?}");
    }
}

/// Inserts a marker declaration at `offset` (under the newline-on-each-side
/// paste contract), verifies it compiles cleanly with Clang and kiln, and
/// checks that the pasted declaration's lexical parent is `expected_opening`
/// (`None` expects the translation unit).
fn assert_paste_lands_in_opening(
    dir: &std::path::Path,
    clangs: &[&str],
    compat: &str,
    src: &str,
    offset: usize,
    expected_opening: Option<&str>,
    ctx: &str,
) {
    let mut edited = src.to_owned();
    edited.insert_str(offset, "\nint wp5270_paste_marker;\n");
    for &cc in clangs {
        compile_with_clang(cc, dir, &edited, &[]);
    }
    with_front_end(dir, compat, &[], &edited, PpRecordScope::Structure, |u| {
        let marker = u.decl("wp5270_paste_marker");
        let parent = u.ast.decls.lexical_ctx(marker);
        if let Some(expected_name) = expected_opening {
            assert_eq!(
                u.name(parent),
                Some(expected_name),
                "{ctx} @{offset}: pasted marker landed in wrong opening\n{edited}"
            );
        } else {
            assert_eq!(
                parent,
                Some(u.ast.tu),
                "{ctx} @{offset}: pasted marker expected TU parent\n{edited}"
            );
        }
    });
}

/// WP-5270: `placement_admissible` and `placement_admissible_in` admit every
/// valid offset after a namespace opening's last member up to and including
/// the byte of its closing `}` (plain function declaration and definition,
/// class/struct, function/class templates, and empty openings), at compat 19
/// and 22 in both `Structure` and `Full` record scopes.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5270_end_of_opening_members_and_empty() {
    let dir = scratch::scratch("wp5270-end-members");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let fn_decl = "namespace ns {\n  void f();  \n  }\n";
    let fn_decl_tight = "namespace ns { void f();}\n";
    let fn_def = "namespace ns {\n  void f() {}\n  }\n";
    let fn_def_tight = "namespace ns { void f() {}}\n";
    let struct_mem = "namespace ns {\n  struct S { int x; };\n  }\n";
    let class_tight = "namespace ns { class C { int y; };}\n";
    let fn_tmpl_decl = "namespace ns {\n  template<class T> void tf(T);\n  }\n";
    let fn_tmpl_def = "namespace ns {\n  template<class T> void tf(T) {}\n  }\n";
    let cls_tmpl = "namespace ns {\n  template<class T> struct TS { T x; };\n  }\n";
    let empty_sp = "namespace ns { }\n";
    let empty_nl = "namespace ns {\n}\n";
    let empty_tight = "namespace ns {}\n";

    let all_srcs = [
        fn_decl,
        fn_decl_tight,
        fn_def,
        fn_def_tight,
        struct_mem,
        class_tight,
        fn_tmpl_decl,
        fn_tmpl_def,
        cls_tmpl,
        empty_sp,
        empty_nl,
        empty_tight,
    ];
    for src in all_srcs {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &[]);
        }
    }

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            // 1a. Plain function declaration (multi-line & tight).
            with_front_end(dir.as_ref(), compat, &[], fn_decl, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = fn_decl.rfind('}').unwrap();
                let ctx = format!("fn_decl {compat} {scope:?}");
                assert_eq!(u.at(before(fn_decl, "f();")), Err(R::NotMemberBoundary), "{ctx}");
                assert_eq!(
                    u.at_in(before(fn_decl, "f();"), ns),
                    Err(R::NotMemberBoundary),
                    "{ctx}"
                );
                for off in [
                    after(fn_decl, "void f();"),
                    after(fn_decl, "void f(); "),
                    after(fn_decl, "void f();  \n"),
                    rbrace,
                ] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("f"),
                        Some(DeclKind::Function),
                        &ctx,
                    );
                }
                let past = u.at(rbrace + 1).unwrap();
                assert_eq!(past.opening, u.ast.tu, "{ctx} past rbrace");
                assert_eq!(past.prev, Some(ns), "{ctx} past rbrace");
                assert_eq!(u.at_in(rbrace + 1, ns), Err(R::OuterNotEnclosing), "{ctx} past rbrace");
            });
            with_front_end(dir.as_ref(), compat, &[], fn_decl_tight, scope, |u| {
                let ns = u.ns("ns");
                let off = after(fn_decl_tight, "void f();");
                assert_eq!(off, fn_decl_tight.rfind('}').unwrap());
                assert_opening_end_admitted(
                    &u,
                    off,
                    ns,
                    &[ns],
                    Some("f"),
                    Some(DeclKind::Function),
                    &format!("fn_decl_tight {compat} {scope:?}"),
                );
            });

            // 1b. Plain function definition (multi-line & tight `}}`).
            with_front_end(dir.as_ref(), compat, &[], fn_def, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = fn_def.rfind('}').unwrap();
                let ctx = format!("fn_def {compat} {scope:?}");
                assert_eq!(u.at(before(fn_def, "}\n  }")), Err(R::NotMemberBoundary), "{ctx}");
                for off in [after(fn_def, "void f() {}"), after(fn_def, "void f() {}\n "), rbrace] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("f"),
                        Some(DeclKind::Function),
                        &ctx,
                    );
                }
                assert_eq!(u.at_in(rbrace + 1, ns), Err(R::OuterNotEnclosing), "{ctx}");
            });
            with_front_end(dir.as_ref(), compat, &[], fn_def_tight, scope, |u| {
                let ns = u.ns("ns");
                let off = after(fn_def_tight, "void f() {}");
                assert_eq!(off, fn_def_tight.rfind('}').unwrap());
                assert_opening_end_admitted(
                    &u,
                    off,
                    ns,
                    &[ns],
                    Some("f"),
                    Some(DeclKind::Function),
                    &format!("fn_def_tight {compat} {scope:?}"),
                );
            });

            // 2. Class / struct last member.
            with_front_end(dir.as_ref(), compat, &[], struct_mem, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = struct_mem.rfind('}').unwrap();
                let ctx = format!("struct_mem {compat} {scope:?}");
                assert_eq!(
                    u.at(before(struct_mem, ";\n")),
                    Err(R::NotMemberBoundary),
                    "{ctx} before semi"
                );
                for off in [
                    after(struct_mem, "struct S { int x; };"),
                    after(struct_mem, "struct S { int x; };\n "),
                    rbrace,
                ] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("S"),
                        Some(DeclKind::CXXRecord),
                        &ctx,
                    );
                }
            });
            with_front_end(dir.as_ref(), compat, &[], class_tight, scope, |u| {
                let ns = u.ns("ns");
                let off = after(class_tight, "class C { int y; };");
                assert_eq!(off, class_tight.rfind('}').unwrap());
                assert_opening_end_admitted(
                    &u,
                    off,
                    ns,
                    &[ns],
                    Some("C"),
                    Some(DeclKind::CXXRecord),
                    &format!("class_tight {compat} {scope:?}"),
                );
            });

            // 3. Template last members (function decl, function def, class template).
            with_front_end(dir.as_ref(), compat, &[], fn_tmpl_decl, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = fn_tmpl_decl.rfind('}').unwrap();
                let ctx = format!("fn_tmpl_decl {compat} {scope:?}");
                for off in [
                    after(fn_tmpl_decl, "void tf(T);"),
                    after(fn_tmpl_decl, "void tf(T);\n "),
                    rbrace,
                ] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("tf"),
                        Some(DeclKind::FunctionTemplate),
                        &ctx,
                    );
                }
            });
            with_front_end(dir.as_ref(), compat, &[], fn_tmpl_def, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = fn_tmpl_def.rfind('}').unwrap();
                let ctx = format!("fn_tmpl_def {compat} {scope:?}");
                assert_eq!(u.at(before(fn_tmpl_def, "}\n  }")), Err(R::NotMemberBoundary), "{ctx}");
                for off in [
                    after(fn_tmpl_def, "void tf(T) {}"),
                    after(fn_tmpl_def, "void tf(T) {}\n "),
                    rbrace,
                ] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("tf"),
                        Some(DeclKind::FunctionTemplate),
                        &ctx,
                    );
                }
            });
            with_front_end(dir.as_ref(), compat, &[], cls_tmpl, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = cls_tmpl.rfind('}').unwrap();
                let ctx = format!("cls_tmpl {compat} {scope:?}");
                assert_eq!(u.at(before(cls_tmpl, ";\n")), Err(R::NotMemberBoundary), "{ctx}");
                for off in [
                    after(cls_tmpl, "struct TS { T x; };"),
                    after(cls_tmpl, "struct TS { T x; };\n "),
                    rbrace,
                ] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("TS"),
                        Some(DeclKind::ClassTemplate),
                        &ctx,
                    );
                }
            });

            // 8. Empty namespace openings (space, newline, tight `{}`).
            for (label, src) in
                [("empty_sp", empty_sp), ("empty_nl", empty_nl), ("empty_tight", empty_tight)]
            {
                with_front_end(dir.as_ref(), compat, &[], src, scope, |u| {
                    let ns = u.ns("ns");
                    let lbrace = before(src, "{");
                    let rbrace = src.rfind('}').unwrap();
                    let ctx = format!("{label} {compat} {scope:?}");
                    assert_eq!(u.at(lbrace), Err(R::NotMemberBoundary), "{ctx} at lbrace");
                    assert_eq!(
                        u.at_in(lbrace, ns),
                        Err(R::NotMemberBoundary),
                        "{ctx} at lbrace outer=ns"
                    );
                    assert_opening_end_admitted(&u, lbrace + 1, ns, &[ns], None, None, &ctx);
                    assert_opening_end_admitted(&u, rbrace, ns, &[ns], None, None, &ctx);
                    let past = u.at(rbrace + 1).unwrap();
                    assert_eq!(past.opening, u.ast.tu, "{ctx} past rbrace");
                    assert_eq!(past.prev, Some(ns), "{ctx} past rbrace");
                    assert_eq!(u.at_in(rbrace + 1, ns), Err(R::OuterNotEnclosing), "{ctx}");
                });
            }
        }

        // Paste round-trip check at exact closing `}` for representative forms.
        for (label, src) in [
            ("fn_decl", fn_decl),
            ("fn_def_tight", fn_def_tight),
            ("struct_mem", struct_mem),
            ("cls_tmpl", cls_tmpl),
            ("empty_tight", empty_tight),
        ] {
            let rbrace = src.rfind('}').unwrap();
            assert_paste_lands_in_opening(
                dir.as_ref(),
                &clangs,
                compat,
                src,
                rbrace,
                Some("ns"),
                &format!("paste {label} {compat}"),
            );
        }
    }
}

/// WP-5270: `placement_admissible` and `placement_admissible_in` at the end of
/// a namespace opening ending in a block/line comment (LF & CRLF) or a macro
/// (declaration with macro-supplied `;`, declaration with file-spelled `;`,
/// empty object/function-like macro, and unstable trailing macro control).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5270_end_of_opening_comments_and_macros() {
    let dir = scratch::scratch("wp5270-end-comments-macros");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let block_comment = "namespace ns { void f(); /* comment */ }\n";
    let block_tight = "namespace ns { void f(); /* comment */}\n";
    let line_comment = "namespace ns {\n  void f(); // comment\n  }\n";
    let line_tight = "namespace ns {\n  void f(); // comment\n}\n";
    let line_crlf = "namespace ns {\r\n  void f(); // comment\r\n}\r\n";

    let macro_decl = "#define DECL int y();\nnamespace ns {\n  DECL\n  }\n";
    let macro_decl_tight = "#define DECL int y();\nnamespace ns { DECL}\n";
    let macro_func_decl = "#define FDECL(n) int n();\nnamespace ns { FDECL(y) }\n";
    let macro_no_semi = "#define DECL_NO_SEMI int y()\nnamespace ns { DECL_NO_SEMI; }\n";
    let macro_empty = "#define EMPTY\nnamespace ns { int x; EMPTY }\n";
    let macro_empty_tight = "#define EMPTY\nnamespace ns { int x; EMPTY}\n";
    let macro_empty_fn = "#define EMPTY_FN(a)\nnamespace ns { int x; EMPTY_FN(1) }\n";
    let macro_unstable_decl = "\
#ifdef ALT
#define DECL int y(); int another();
#else
#define DECL int z();
#endif
namespace ns { DECL }
";
    let macro_unstable_empty = "\
#ifdef ALT
#define EMPTY
#endif
namespace ns { int x; EMPTY }
";

    for src in [
        block_comment,
        block_tight,
        line_comment,
        line_tight,
        line_crlf,
        macro_decl,
        macro_decl_tight,
        macro_func_decl,
        macro_no_semi,
        macro_empty,
        macro_empty_tight,
        macro_empty_fn,
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &[]);
        }
    }
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), macro_unstable_decl, &["-UALT"]);
        compile_with_clang(cc, dir.as_ref(), macro_unstable_decl, &["-DALT"]);
        compile_with_clang(cc, dir.as_ref(), macro_unstable_empty, &["-DALT"]);
    }

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            // 4a. Block comment before `}`.
            with_front_end(dir.as_ref(), compat, &[], block_comment, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = block_comment.rfind('}').unwrap();
                let ctx = format!("block_comment {compat} {scope:?}");
                for off in [
                    after(block_comment, "void f();"),
                    before(block_comment, "/* comment */"),
                    after(block_comment, "/* comment */"),
                    rbrace,
                ] {
                    assert_opening_end_admitted(&u, off, ns, &[ns], Some("f"), None, &ctx);
                }
                let inside = before(block_comment, "comment");
                assert_eq!(u.at(inside), Err(R::InsideComment), "{ctx}");
                assert_eq!(u.at_in(inside, ns), Err(R::InsideComment), "{ctx}");
            });
            with_front_end(dir.as_ref(), compat, &[], block_tight, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = block_tight.rfind('}').unwrap();
                assert_eq!(rbrace, after(block_tight, "/* comment */"));
                assert_opening_end_admitted(
                    &u,
                    rbrace,
                    ns,
                    &[ns],
                    Some("f"),
                    None,
                    &format!("block_tight {compat} {scope:?}"),
                );
            });

            // 4b. Line comment before `}` (indented LF, tight LF, and CRLF).
            with_front_end(dir.as_ref(), compat, &[], line_comment, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = line_comment.rfind('}').unwrap();
                let ctx = format!("line_comment {compat} {scope:?}");
                for off in [
                    after(line_comment, "void f();"),
                    before(line_comment, "// comment"),
                    after(line_comment, "// comment\n"),
                    rbrace,
                ] {
                    assert_opening_end_admitted(&u, off, ns, &[ns], Some("f"), None, &ctx);
                }
                for bad in [before(line_comment, "comment"), after(line_comment, "// comment")] {
                    assert_eq!(u.at(bad), Err(R::InsideComment), "{ctx} @{bad}");
                    assert_eq!(u.at_in(bad, ns), Err(R::InsideComment), "{ctx} @{bad}");
                }
            });
            with_front_end(dir.as_ref(), compat, &[], line_tight, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = line_tight.rfind('}').unwrap();
                let ctx = format!("line_tight {compat} {scope:?}");
                assert_eq!(u.at(after(line_tight, "// comment")), Err(R::InsideComment), "{ctx}");
                assert_eq!(rbrace, after(line_tight, "// comment\n"));
                assert_opening_end_admitted(&u, rbrace, ns, &[ns], Some("f"), None, &ctx);
            });
            with_front_end(dir.as_ref(), compat, &[], line_crlf, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = line_crlf.rfind('}').unwrap();
                let ctx = format!("line_crlf {compat} {scope:?}");
                assert_eq!(u.at(after(line_crlf, "// comment")), Err(R::InsideComment), "{ctx}");
                assert_eq!(u.at(after(line_crlf, "// comment\r")), Err(R::InsideComment), "{ctx}");
                assert_eq!(rbrace, after(line_crlf, "// comment\r\n"));
                assert_opening_end_admitted(&u, rbrace, ns, &[ns], Some("f"), None, &ctx);
            });

            // 5a. Macro-expanded last declaration supplying `;`.
            with_front_end(dir.as_ref(), compat, &[], macro_decl, scope, |u| {
                let ns = u.ns("ns");
                let inv = macro_decl.rfind("DECL").unwrap();
                let rbrace = macro_decl.rfind('}').unwrap();
                let ctx = format!("macro_decl {compat} {scope:?}");
                assert_eq!(u.at(inv + 1), Err(R::InsideMacroInvocation), "{ctx}");
                assert_eq!(u.at_in(inv + 1, ns), Err(R::InsideMacroInvocation), "{ctx}");
                for off in [inv + "DECL".len(), inv + "DECL\n ".len(), rbrace] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("y"),
                        Some(DeclKind::Function),
                        &ctx,
                    );
                }
            });
            with_front_end(dir.as_ref(), compat, &[], macro_decl_tight, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = macro_decl_tight.rfind('}').unwrap();
                assert_eq!(rbrace, macro_decl_tight.rfind("DECL").unwrap() + "DECL".len());
                assert_opening_end_admitted(
                    &u,
                    rbrace,
                    ns,
                    &[ns],
                    Some("y"),
                    Some(DeclKind::Function),
                    &format!("macro_decl_tight {compat} {scope:?}"),
                );
            });
            with_front_end(dir.as_ref(), compat, &[], macro_func_decl, scope, |u| {
                let ns = u.ns("ns");
                let inv = before(macro_func_decl, "FDECL(y)");
                let rbrace = macro_func_decl.rfind('}').unwrap();
                let ctx = format!("macro_func_decl {compat} {scope:?}");
                assert_eq!(u.at(inv + 1), Err(R::InsideMacroInvocation), "{ctx}");
                assert_eq!(u.at(before(macro_func_decl, "(y)") + 1), Err(R::InsideMacroInvocation));
                for off in [inv + "FDECL(y)".len(), rbrace] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("y"),
                        Some(DeclKind::Function),
                        &ctx,
                    );
                }
            });

            // 5b. Macro-expanded last declaration whose `;` is written after the macro.
            with_front_end(dir.as_ref(), compat, &[], macro_no_semi, scope, |u| {
                let ns = u.ns("ns");
                let inv = macro_no_semi.rfind("DECL_NO_SEMI").unwrap();
                let semi = before(macro_no_semi, "; }");
                let rbrace = macro_no_semi.rfind('}').unwrap();
                let ctx = format!("macro_no_semi {compat} {scope:?}");
                assert_eq!(u.at(inv + 1), Err(R::InsideMacroInvocation), "{ctx}");
                assert_eq!(u.at(semi), Err(R::NotMemberBoundary), "{ctx} before semi");
                assert_eq!(u.at_in(semi, ns), Err(R::NotMemberBoundary), "{ctx} before semi");
                for off in [semi + 1, rbrace] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("y"),
                        Some(DeclKind::Function),
                        &ctx,
                    );
                }
            });

            // 5c. Trailing empty macro (object-like, tight, and function-like).
            with_front_end(dir.as_ref(), compat, &[], macro_empty, scope, |u| {
                let ns = u.ns("ns");
                let inv = macro_empty.rfind("EMPTY").unwrap();
                let rbrace = macro_empty.rfind('}').unwrap();
                let ctx = format!("macro_empty {compat} {scope:?}");
                assert_eq!(u.at(inv + 2), Err(R::InsideMacroInvocation), "{ctx}");
                for off in [after(macro_empty, "int x;"), inv, inv + "EMPTY".len(), rbrace] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("x"),
                        Some(DeclKind::Var),
                        &ctx,
                    );
                }
            });
            with_front_end(dir.as_ref(), compat, &[], macro_empty_tight, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = macro_empty_tight.rfind('}').unwrap();
                assert_eq!(rbrace, macro_empty_tight.rfind("EMPTY").unwrap() + "EMPTY".len());
                assert_opening_end_admitted(
                    &u,
                    rbrace,
                    ns,
                    &[ns],
                    Some("x"),
                    Some(DeclKind::Var),
                    &format!("macro_empty_tight {compat} {scope:?}"),
                );
            });
            with_front_end(dir.as_ref(), compat, &[], macro_empty_fn, scope, |u| {
                let ns = u.ns("ns");
                let inv = before(macro_empty_fn, "EMPTY_FN(1)");
                let rbrace = macro_empty_fn.rfind('}').unwrap();
                let ctx = format!("macro_empty_fn {compat} {scope:?}");
                assert_eq!(u.at(inv + 2), Err(R::InsideMacroInvocation), "{ctx}");
                for off in [after(macro_empty_fn, "int x;"), inv, inv + "EMPTY_FN(1)".len(), rbrace]
                {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("x"),
                        Some(DeclKind::Var),
                        &ctx,
                    );
                }
            });

            // 5d. One arm supplies two declarations, so WP-5277's
            // single-declaration proof cannot exempt this unstable macro.
            for flag in ["-UALT", "-DALT"] {
                with_front_end(dir.as_ref(), compat, &[flag], macro_unstable_decl, scope, |u| {
                    let ns = u.ns("ns");
                    let after_inv = macro_unstable_decl.rfind("DECL").unwrap() + "DECL".len();
                    let rbrace = macro_unstable_decl.rfind('}').unwrap();
                    let ctx = format!("macro_unstable_decl {flag} {compat} {scope:?}");
                    for off in [after_inv, rbrace] {
                        assert!(
                            matches!(u.at(off), Err(R::ConditionalArmChangesScope { .. })),
                            "{ctx} @{off}: got {:?}",
                            u.at(off)
                        );
                        assert!(
                            matches!(u.at_in(off, ns), Err(R::ConditionalArmChangesScope { .. })),
                            "{ctx} @{off} outer=ns: got {:?}",
                            u.at_in(off, ns)
                        );
                    }
                });
            }
            with_front_end(dir.as_ref(), compat, &["-DALT"], macro_unstable_empty, scope, |u| {
                let ns = u.ns("ns");
                let inv = macro_unstable_empty.rfind("EMPTY").unwrap();
                let rbrace = macro_unstable_empty.rfind('}').unwrap();
                let ctx = format!("macro_unstable_empty {compat} {scope:?}");
                // Before the unstable empty macro is admissible; after it is refused by R4(H3).
                assert_opening_end_admitted(
                    &u,
                    after(macro_unstable_empty, "int x;"),
                    ns,
                    &[ns],
                    Some("x"),
                    Some(DeclKind::Var),
                    &ctx,
                );
                assert_opening_end_admitted(
                    &u,
                    inv,
                    ns,
                    &[ns],
                    Some("x"),
                    Some(DeclKind::Var),
                    &ctx,
                );
                for off in [inv + "EMPTY".len(), rbrace] {
                    assert!(
                        matches!(u.at(off), Err(R::ConditionalArmChangesScope { .. })),
                        "{ctx} @{off}: got {:?}",
                        u.at(off)
                    );
                    assert!(
                        matches!(u.at_in(off, ns), Err(R::ConditionalArmChangesScope { .. })),
                        "{ctx} @{off} outer=ns: got {:?}",
                        u.at_in(off, ns)
                    );
                }
            });
        }

        // Paste round-trip check at exact `}` after comments and macros.
        for (label, src) in [
            ("block_comment", block_comment),
            ("line_tight", line_tight),
            ("macro_decl", macro_decl),
            ("macro_no_semi", macro_no_semi),
            ("macro_empty", macro_empty),
        ] {
            let rbrace = src.rfind('}').unwrap();
            assert_paste_lands_in_opening(
                dir.as_ref(),
                &clangs,
                compat,
                src,
                rbrace,
                Some("ns"),
                &format!("paste {label} {compat}"),
            );
        }
    }
}

/// WP-5270: `placement_admissible` and `placement_admissible_in` at the end of
/// nested inline namespace openings (`namespace a { inline namespace b { ... } }`
/// and C++20 `namespace a::inline b { ... }`), macro-spelled closing braces
/// (`#define END }`, `#define CLOSE_NS }`, `#define SEMI_END ; }`, and a
/// conditional closer macro), and `placement_admissible_in` flooring at the
/// closing brace.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5270_end_of_opening_nested_inline_and_macro_rbrace() {
    let dir = scratch::scratch("wp5270-end-nested-macro-rbrace");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let nested_inline = "namespace a {\n  inline namespace b {\n    void f();\n  }\n}\n";
    let nested_tight = "namespace a { inline namespace b { void f(); }}\n";
    let cpp20_nested = "namespace a::inline b {\n  void f();\n  }\n";
    let cpp20_tight = "namespace a::inline b { void f();}\n";
    let macro_end = "#define END }\nnamespace ns { void f(); END\n";
    let macro_close_ns = "#define CLOSE_NS }\nnamespace ns {\n  void f();\nCLOSE_NS\n";
    let macro_semi_end = "#define SEMI_END ; }\nnamespace ns { void f() SEMI_END\n";
    let macro_cond_close = "\
#ifdef ALT
#define CLOSE_ALT }
#else
#define CLOSE_ALT }
#endif
namespace ns {
  void f();
CLOSE_ALT
";
    let floored_end = "\
#if __has_include(\"missing.h\")
#include_next \"missing.h\"
#endif
int before_ns();
namespace ns {
  void f();
}
";

    for src in [
        nested_inline,
        nested_tight,
        cpp20_nested,
        cpp20_tight,
        macro_end,
        macro_close_ns,
        macro_semi_end,
        floored_end,
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &[]);
        }
    }
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), macro_cond_close, &["-UALT"]);
        compile_with_clang(cc, dir.as_ref(), macro_cond_close, &["-DALT"]);
    }

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            // 6a. Nested inline namespace openings (multi-line & tight `}}`).
            with_front_end(dir.as_ref(), compat, &[], nested_inline, scope, |u| {
                let a = u.ns("a");
                let b = u.ns("b");
                let inner_rbrace = before(nested_inline, "}\n}\n");
                let outer_rbrace = nested_inline.rfind('}').unwrap();
                let ctx = format!("nested_inline {compat} {scope:?}");
                for off in [
                    after(nested_inline, "void f();"),
                    after(nested_inline, "void f();\n "),
                    inner_rbrace,
                ] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        b,
                        &[b, a],
                        Some("f"),
                        Some(DeclKind::Function),
                        &ctx,
                    );
                }
                for off in [inner_rbrace + 1, outer_rbrace] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        a,
                        &[a],
                        Some("b"),
                        Some(DeclKind::Namespace),
                        &ctx,
                    );
                    assert_eq!(u.at_in(off, b), Err(R::OuterNotEnclosing), "{ctx} @{off}");
                }
                let past = u.at(outer_rbrace + 1).unwrap();
                assert_eq!(past.opening, u.ast.tu, "{ctx} past outer");
                assert_eq!(past.prev, Some(a), "{ctx} past outer");
                assert_eq!(u.at_in(outer_rbrace + 1, a), Err(R::OuterNotEnclosing), "{ctx}");
                assert_eq!(u.at_in(outer_rbrace + 1, b), Err(R::OuterNotEnclosing), "{ctx}");
            });
            with_front_end(dir.as_ref(), compat, &[], nested_tight, scope, |u| {
                let a = u.ns("a");
                let b = u.ns("b");
                let inner_rbrace = before(nested_tight, "}}\n");
                let outer_rbrace = inner_rbrace + 1;
                let ctx = format!("nested_tight {compat} {scope:?}");
                assert_opening_end_admitted(
                    &u,
                    inner_rbrace,
                    b,
                    &[b, a],
                    Some("f"),
                    Some(DeclKind::Function),
                    &ctx,
                );
                assert_opening_end_admitted(
                    &u,
                    outer_rbrace,
                    a,
                    &[a],
                    Some("b"),
                    Some(DeclKind::Namespace),
                    &ctx,
                );
                assert_eq!(u.at_in(outer_rbrace, b), Err(R::OuterNotEnclosing), "{ctx}");
            });

            // 6b. C++20 `namespace a::inline b { void f(); }`.
            for (label, src) in [("cpp20_nested", cpp20_nested), ("cpp20_tight", cpp20_tight)] {
                with_front_end(dir.as_ref(), compat, &[], src, scope, |u| {
                    let a = u.ns("a");
                    let b = u.ns("b");
                    let rbrace = src.rfind('}').unwrap();
                    let ctx = format!("{label} {compat} {scope:?}");
                    for off in [after(src, "void f();"), rbrace] {
                        assert_opening_end_admitted(
                            &u,
                            off,
                            b,
                            &[b, a],
                            Some("f"),
                            Some(DeclKind::Function),
                            &ctx,
                        );
                    }
                    let past = u.at(rbrace + 1).unwrap();
                    assert_eq!(past.opening, u.ast.tu, "{ctx} past rbrace");
                    assert_eq!(past.prev, Some(a), "{ctx} past rbrace");
                    assert_eq!(u.at_in(rbrace + 1, a), Err(R::OuterNotEnclosing), "{ctx}");
                    assert_eq!(u.at_in(rbrace + 1, b), Err(R::OuterNotEnclosing), "{ctx}");
                });
            }

            // 7a. Fixed macro-spelled closing brace (`#define END }` and `#define CLOSE_NS }`).
            for (label, src, macro_name) in
                [("macro_end", macro_end, "END"), ("macro_close_ns", macro_close_ns, "CLOSE_NS")]
            {
                with_front_end(dir.as_ref(), compat, &[], src, scope, |u| {
                    let ns = u.ns("ns");
                    let inv = src.rfind(macro_name).unwrap();
                    let after_inv = inv + macro_name.len();
                    let ctx = format!("{label} {compat} {scope:?}");
                    for off in [after(src, "void f();"), inv] {
                        assert_opening_end_admitted(
                            &u,
                            off,
                            ns,
                            &[ns],
                            Some("f"),
                            Some(DeclKind::Function),
                            &ctx,
                        );
                    }
                    assert_eq!(u.at(inv + 1), Err(R::InsideMacroInvocation), "{ctx}");
                    assert_eq!(u.at_in(inv + 1, ns), Err(R::InsideMacroInvocation), "{ctx}");
                    let past = u.at(after_inv).unwrap();
                    assert_eq!(past.opening, u.ast.tu, "{ctx} after closer");
                    assert_eq!(past.prev, Some(ns), "{ctx} after closer");
                    assert_eq!(u.at_in(after_inv, ns), Err(R::OuterNotEnclosing), "{ctx}");
                });
            }

            // 7b. Macro combining `;` and `}` (`#define SEMI_END ; }`):
            //     `f`'s extent ends after `SEMI_END`, so before `SEMI_END` is `NotMemberBoundary`.
            with_front_end(dir.as_ref(), compat, &[], macro_semi_end, scope, |u| {
                let ns = u.ns("ns");
                let inv = macro_semi_end.rfind("SEMI_END").unwrap();
                let ctx = format!("macro_semi_end {compat} {scope:?}");
                assert_eq!(u.at(inv), Err(R::NotMemberBoundary), "{ctx}");
                assert_eq!(u.at_in(inv, ns), Err(R::NotMemberBoundary), "{ctx}");
                assert_eq!(u.at(inv + 1), Err(R::InsideMacroInvocation), "{ctx}");
            });

            // 7c. Conditional macro-spelled closing brace: offsets before the
            //     closer macro are admitted (scope is already open); after it is
            //     refused by R2 as `ConditionalArmChangesScope`.
            for flag in ["-UALT", "-DALT"] {
                with_front_end(dir.as_ref(), compat, &[flag], macro_cond_close, scope, |u| {
                    let ns = u.ns("ns");
                    let inv = macro_cond_close.rfind("CLOSE_ALT").unwrap();
                    let after_inv = inv + "CLOSE_ALT".len();
                    let ctx = format!("macro_cond_close {flag} {compat} {scope:?}");
                    for off in [after(macro_cond_close, "void f();"), inv] {
                        assert_opening_end_admitted(
                            &u,
                            off,
                            ns,
                            &[ns],
                            Some("f"),
                            Some(DeclKind::Function),
                            &ctx,
                        );
                    }
                    assert!(
                        matches!(u.at(after_inv), Err(R::ConditionalArmChangesScope { .. })),
                        "{ctx} after closer: got {:?}",
                        u.at(after_inv)
                    );
                    assert_eq!(u.at_in(after_inv, ns), Err(R::OuterNotEnclosing), "{ctx}");
                });
            }

            // `placement_admissible_in` floors step 7 at `G(ns)` even at the closing `}`.
            with_front_end(dir.as_ref(), compat, &[], floored_end, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = floored_end.rfind('}').unwrap();
                let ctx = format!("floored_end {compat} {scope:?}");
                for off in [after(floored_end, "void f();"), rbrace] {
                    assert!(
                        matches!(u.at(off), Err(R::ConditionalArmChangesScope { .. })),
                        "{ctx} @{off}: got {:?}",
                        u.at(off)
                    );
                    let p = u.at_in(off, ns).unwrap_or_else(|e| panic!("{ctx} @{off}: {e:?}"));
                    assert_eq!(p.opening, ns, "{ctx} @{off}");
                    assert_eq!(u.name(p.prev), Some("f"), "{ctx} @{off}");
                    assert_eq!(p.next, None, "{ctx} @{off}");
                }
            });
        }

        // Paste round-trip at inner `}`, outer `}`, C++20 `}`, and before `CLOSE_NS`.
        assert_paste_lands_in_opening(
            dir.as_ref(),
            &clangs,
            compat,
            nested_inline,
            before(nested_inline, "}\n}\n"),
            Some("b"),
            &format!("paste nested inner {compat}"),
        );
        assert_paste_lands_in_opening(
            dir.as_ref(),
            &clangs,
            compat,
            nested_inline,
            nested_inline.rfind('}').unwrap(),
            Some("a"),
            &format!("paste nested outer {compat}"),
        );
        assert_paste_lands_in_opening(
            dir.as_ref(),
            &clangs,
            compat,
            cpp20_nested,
            cpp20_nested.rfind('}').unwrap(),
            Some("b"),
            &format!("paste cpp20_nested {compat}"),
        );
        assert_paste_lands_in_opening(
            dir.as_ref(),
            &clangs,
            compat,
            macro_close_ns,
            macro_close_ns.rfind("CLOSE_NS").unwrap(),
            Some("ns"),
            &format!("paste macro_close_ns {compat}"),
        );
    }
}

/// WP-5270: Leading Phase-2 line splices directly before a namespace closing
/// brace, member declaration, or macro invocation belong to the preceding gap
/// so both the byte before the splice and the first non-splice byte of the
/// following token are admitted, while offsets strictly inside a line splice
/// are refused (`UnknownText`) and splices inside a token, declaration, or
/// comment remain refused (`NotMemberBoundary` / `InsideComment`).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5270_leading_line_splice_boundaries() {
    let dir = scratch::scratch("wp5270-leading-splices");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let ns_sp_rbrace = "namespace ns { void f(); \\\n}\n";
    let ns_tight_rbrace = "namespace ns { void f();\\\n}\n";
    let ns_crlf_rbrace = "namespace ns { void f();\\\r\n}\n";
    let ns_empty_rbrace = "namespace ns {\\\n}\n";
    let ns_next_member = "namespace ns { void f(); \\\nvoid g(); }\n";
    let tu_next_member = "void f(); \\\nvoid g();\n";
    let ns_spaced_after = "namespace ns { void f(); \\\n  }\n";
    let ns_chained_splices = "namespace ns { void f(); \\\n\\\n}\n";
    let ns_hws_splice = "namespace ns { void f(); \\ \n}\n";
    let ns_macro_rbrace = "#define END }\nnamespace ns { void f(); \\\nEND\n";
    let ns_macro_empty = "#define EMPTY\nnamespace ns { int x; \\\nEMPTY }\n";

    // Negatives: splice strictly inside a token, inside a declaration, or inside a comment opener.
    let neg_inside_tok = "namespace ns { vo\\\nid f(); }\n";
    let neg_inside_decl = "namespace ns { int \\\nx; }\n";
    let neg_inside_comment = "namespace ns { void f(); /\\\n* comment */ }\n";

    for src in [
        ns_sp_rbrace,
        ns_tight_rbrace,
        ns_crlf_rbrace,
        ns_empty_rbrace,
        ns_next_member,
        tu_next_member,
        ns_spaced_after,
        ns_chained_splices,
        ns_hws_splice,
        ns_macro_rbrace,
        ns_macro_empty,
        neg_inside_tok,
        neg_inside_decl,
        neg_inside_comment,
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &[]);
        }
    }

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            // 1. `namespace ns { void f(); \<NL>}` (at 24, 25, 27 admitted; 26 refused).
            with_front_end(dir.as_ref(), compat, &[], ns_sp_rbrace, scope, |u| {
                let ns = u.ns("ns");
                let ctx = format!("ns_sp_rbrace {compat} {scope:?}");
                assert_eq!(ns_sp_rbrace.as_bytes()[25], b'\\');
                assert_eq!(ns_sp_rbrace.as_bytes()[27], b'}');
                for off in [24, 25, 27] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("f"),
                        Some(DeclKind::Function),
                        &ctx,
                    );
                }
                assert_eq!(u.at(26), Err(R::UnknownText), "{ctx} inside splice");
                assert_eq!(u.at_in(26, ns), Err(R::UnknownText), "{ctx} inside splice");
            });

            // 2. `namespace ns { void f();\<NL>}` (at 24, 26 admitted; 25 refused).
            with_front_end(dir.as_ref(), compat, &[], ns_tight_rbrace, scope, |u| {
                let ns = u.ns("ns");
                let ctx = format!("ns_tight_rbrace {compat} {scope:?}");
                assert_eq!(ns_tight_rbrace.as_bytes()[24], b'\\');
                assert_eq!(ns_tight_rbrace.as_bytes()[26], b'}');
                for off in [24, 26] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("f"),
                        Some(DeclKind::Function),
                        &ctx,
                    );
                }
                assert_eq!(u.at(25), Err(R::UnknownText), "{ctx} inside splice");
                assert_eq!(u.at_in(25, ns), Err(R::UnknownText), "{ctx} inside splice");
            });

            // 3. CRLF `namespace ns { void f();\<CR><NL>}` (at 24, 27 admitted; 25, 26 refused).
            with_front_end(dir.as_ref(), compat, &[], ns_crlf_rbrace, scope, |u| {
                let ns = u.ns("ns");
                let ctx = format!("ns_crlf_rbrace {compat} {scope:?}");
                assert_eq!(ns_crlf_rbrace.as_bytes()[24], b'\\');
                assert_eq!(ns_crlf_rbrace.as_bytes()[27], b'}');
                for off in [24, 27] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("f"),
                        Some(DeclKind::Function),
                        &ctx,
                    );
                }
                for bad in [25, 26] {
                    assert_eq!(u.at(bad), Err(R::UnknownText), "{ctx} @{bad}");
                    assert_eq!(u.at_in(bad, ns), Err(R::UnknownText), "{ctx} @{bad}");
                }
            });

            // 4. Empty `namespace ns {\<NL>}` (at 14, 16 admitted; 15 refused).
            with_front_end(dir.as_ref(), compat, &[], ns_empty_rbrace, scope, |u| {
                let ns = u.ns("ns");
                let ctx = format!("ns_empty_rbrace {compat} {scope:?}");
                assert_eq!(ns_empty_rbrace.as_bytes()[14], b'\\');
                assert_eq!(ns_empty_rbrace.as_bytes()[16], b'}');
                for off in [14, 16] {
                    assert_opening_end_admitted(&u, off, ns, &[ns], None, None, &ctx);
                }
                assert_eq!(u.at(15), Err(R::UnknownText), "{ctx} inside splice");
                assert_eq!(u.at_in(15, ns), Err(R::UnknownText), "{ctx} inside splice");
            });

            // 5. `namespace ns { void f(); \<NL>void g(); }` (at 24, 25, 27 admitted; 26 refused).
            with_front_end(dir.as_ref(), compat, &[], ns_next_member, scope, |u| {
                let ns = u.ns("ns");
                let ctx = format!("ns_next_member {compat} {scope:?}");
                assert_eq!(ns_next_member.as_bytes()[25], b'\\');
                assert_eq!(ns_next_member.as_bytes()[27], b'v');
                for off in [24, 25, 27] {
                    let p = u.at(off).unwrap_or_else(|e| panic!("{ctx} @{off}: {e:?}"));
                    assert_eq!(p.opening, ns, "{ctx} @{off}");
                    assert_eq!(u.name(p.prev), Some("f"), "{ctx} @{off}");
                    assert_eq!(u.name(p.next), Some("g"), "{ctx} @{off}");
                    assert_eq!(u.at_in(off, ns), Ok(p), "{ctx} @{off} outer=ns");
                }
                assert_eq!(u.at(26), Err(R::UnknownText), "{ctx} inside splice");
                assert_eq!(u.at_in(26, ns), Err(R::UnknownText), "{ctx} inside splice");
            });

            // 6. TU-scope `void f(); \<NL>void g();` (at 9, 10, 12 admitted; 11 refused).
            with_front_end(dir.as_ref(), compat, &[], tu_next_member, scope, |u| {
                let ctx = format!("tu_next_member {compat} {scope:?}");
                assert_eq!(tu_next_member.as_bytes()[10], b'\\');
                assert_eq!(tu_next_member.as_bytes()[12], b'v');
                for off in [9, 10, 12] {
                    let p = u.at(off).unwrap_or_else(|e| panic!("{ctx} @{off}: {e:?}"));
                    assert_eq!(p.opening, u.ast.tu, "{ctx} @{off}");
                    assert_eq!(u.name(p.prev), Some("f"), "{ctx} @{off}");
                    assert_eq!(u.name(p.next), Some("g"), "{ctx} @{off}");
                    assert_eq!(u.at_in(off, u.ast.tu), Ok(p), "{ctx} @{off}");
                }
                assert_eq!(u.at(11), Err(R::UnknownText), "{ctx} inside splice");
            });

            // 7. Spaces after splice: `namespace ns { void f(); \<NL>  }`.
            with_front_end(dir.as_ref(), compat, &[], ns_spaced_after, scope, |u| {
                let ns = u.ns("ns");
                let ctx = format!("ns_spaced_after {compat} {scope:?}");
                assert_eq!(ns_spaced_after.as_bytes()[27], b' ');
                assert_eq!(ns_spaced_after.as_bytes()[29], b'}');
                for off in [24, 25, 27, 29] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("f"),
                        Some(DeclKind::Function),
                        &ctx,
                    );
                }
                assert_eq!(u.at(26), Err(R::UnknownText), "{ctx} inside splice");
            });

            // 8. Multiple chained splices `namespace ns { void f(); \<NL>\<NL>}`.
            with_front_end(dir.as_ref(), compat, &[], ns_chained_splices, scope, |u| {
                let ns = u.ns("ns");
                let ctx = format!("ns_chained_splices {compat} {scope:?}");
                assert_eq!(ns_chained_splices.as_bytes()[25], b'\\');
                assert_eq!(ns_chained_splices.as_bytes()[27], b'\\');
                assert_eq!(ns_chained_splices.as_bytes()[29], b'}');
                for off in [24, 25, 27, 29] {
                    assert_opening_end_admitted(
                        &u,
                        off,
                        ns,
                        &[ns],
                        Some("f"),
                        Some(DeclKind::Function),
                        &ctx,
                    );
                }
                for bad in [26, 28] {
                    assert_eq!(u.at(bad), Err(R::UnknownText), "{ctx} @{bad}");
                    assert_eq!(u.at_in(bad, ns), Err(R::UnknownText), "{ctx} @{bad}");
                }
            });

            // 9. Horizontal whitespace between `\` and `\n` (`\ \n}`).
            with_front_end(dir.as_ref(), compat, &[], ns_hws_splice, scope, |u| {
                let ns = u.ns("ns");
                let rbrace = ns_hws_splice.rfind('}').unwrap();
                let ctx = format!("ns_hws_splice {compat} {scope:?}");
                assert_opening_end_admitted(&u, 25, ns, &[ns], Some("f"), None, &ctx);
                assert_opening_end_admitted(&u, rbrace, ns, &[ns], Some("f"), None, &ctx);
                for bad in [26, 27] {
                    assert_eq!(u.at(bad), Err(R::UnknownText), "{ctx} @{bad}");
                }
            });

            // 10. Leading splice before macro-spelled `}` and empty macro.
            with_front_end(dir.as_ref(), compat, &[], ns_macro_rbrace, scope, |u| {
                let ns = u.ns("ns");
                let inv = ns_macro_rbrace.rfind("END").unwrap();
                let bs = before(ns_macro_rbrace, "\\\nEND");
                let ctx = format!("ns_macro_rbrace {compat} {scope:?}");
                for off in [after(ns_macro_rbrace, "void f();"), bs, inv] {
                    assert_opening_end_admitted(&u, off, ns, &[ns], Some("f"), None, &ctx);
                }
                assert_eq!(u.at(bs + 1), Err(R::UnknownText), "{ctx} inside splice");
                assert_eq!(u.at(inv + 1), Err(R::InsideMacroInvocation), "{ctx}");
            });
            with_front_end(dir.as_ref(), compat, &[], ns_macro_empty, scope, |u| {
                let ns = u.ns("ns");
                let inv = ns_macro_empty.rfind("EMPTY").unwrap();
                let bs = before(ns_macro_empty, "\\\nEMPTY");
                let rbrace = ns_macro_empty.rfind('}').unwrap();
                let ctx = format!("ns_macro_empty {compat} {scope:?}");
                for off in [after(ns_macro_empty, "int x;"), bs, inv, inv + "EMPTY".len(), rbrace] {
                    assert_opening_end_admitted(&u, off, ns, &[ns], Some("x"), None, &ctx);
                }
                assert_eq!(u.at(bs + 1), Err(R::UnknownText), "{ctx} inside splice");
                assert_eq!(u.at(inv + 1), Err(R::InsideMacroInvocation), "{ctx}");
            });

            // 11. Negatives: splice inside token (`vo\<NL>id`), inside decl (`int \<NL>x;`),
            //     and inside comment opener (`/\<NL>* ... */`).
            with_front_end(dir.as_ref(), compat, &[], neg_inside_tok, scope, |u| {
                let ns = u.ns("ns");
                let bs = before(neg_inside_tok, "\\\nid");
                let at_i = before(neg_inside_tok, "id f();");
                let ctx = format!("neg_inside_tok {compat} {scope:?}");
                for bad in [bs, bs + 1, at_i] {
                    assert_eq!(u.at(bad), Err(R::NotMemberBoundary), "{ctx} @{bad}");
                    assert_eq!(u.at_in(bad, ns), Err(R::NotMemberBoundary), "{ctx} @{bad}");
                }
            });
            with_front_end(dir.as_ref(), compat, &[], neg_inside_decl, scope, |u| {
                let ns = u.ns("ns");
                let bs = before(neg_inside_decl, "\\\nx;");
                let at_x = before(neg_inside_decl, "x;");
                let ctx = format!("neg_inside_decl {compat} {scope:?}");
                for bad in [bs, bs + 1, at_x] {
                    assert_eq!(u.at(bad), Err(R::NotMemberBoundary), "{ctx} @{bad}");
                    assert_eq!(u.at_in(bad, ns), Err(R::NotMemberBoundary), "{ctx} @{bad}");
                }
            });
            with_front_end(dir.as_ref(), compat, &[], neg_inside_comment, scope, |u| {
                let ns = u.ns("ns");
                let bs = before(neg_inside_comment, "\\\n* comment");
                let at_star = before(neg_inside_comment, "* comment");
                let ctx = format!("neg_inside_comment {compat} {scope:?}");
                for bad in [bs, bs + 1, at_star] {
                    assert_eq!(u.at(bad), Err(R::InsideComment), "{ctx} @{bad}");
                    assert_eq!(u.at_in(bad, ns), Err(R::InsideComment), "{ctx} @{bad}");
                }
            });
        }

        // Paste round-trip verification with Clang 19 & 22 and kiln.
        for (label, src, offset, expected_ns) in [
            ("ns_sp_rbrace_24", ns_sp_rbrace, 24, Some("ns")),
            ("ns_sp_rbrace_27", ns_sp_rbrace, 27, Some("ns")),
            ("ns_tight_rbrace_26", ns_tight_rbrace, 26, Some("ns")),
            ("ns_crlf_rbrace_27", ns_crlf_rbrace, 27, Some("ns")),
            ("ns_empty_rbrace_16", ns_empty_rbrace, 16, Some("ns")),
            ("ns_next_member_27", ns_next_member, 27, Some("ns")),
            ("tu_next_member_12", tu_next_member, 12, None),
            ("ns_chained_splices_29", ns_chained_splices, 29, Some("ns")),
        ] {
            assert_paste_lands_in_opening(
                dir.as_ref(),
                &clangs,
                compat,
                src,
                offset,
                expected_ns,
                &format!("paste {label} {compat}"),
            );
        }
    }
}

/// WP-5270 / WP-5283: Continuing and closing conditional directives keep their
/// raw `PpRecord` start location across leading Phase-2 line splices
/// (`\<NL>#endif`, `\<NL>#else`, `\<NL>#elif`), so an offset at `#` after a
/// leading line splice stays refused as `InsideDirective` and cannot bypass
/// preceding-branch liveness in skipped conditional arms, whereas a live
/// non-closing directive (`\<NL>#define`) admits `#` like its unspliced form.
#[test]
fn wp5270_spliced_directive_hash_refused() {
    let dir = scratch::scratch("wp5270-spliced-directives");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let spliced_ifdef_endif = "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#endif\n}\n";
    let spliced_if0_endif = "namespace ns {\nint a;\n#if 0\nint dead;\n\\\n#endif\nint b;\n}\n";
    let spliced_else_endif = concat!(
        "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n",
        "#else\nvoid h();\n\\\n#endif\nvoid k();\n}\n",
    );
    let spliced_else =
        "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#else\nvoid h();\n#endif\n}\n";
    let spliced_elif =
        "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#elif 1\nvoid h();\n#endif\n}\n";
    let spliced_define = "namespace ns {\nvoid f();\n\\\n#define M 1\n}\n";

    let skipped_cases: &[(&str, &str, &[&str], usize, usize)] = &[
        ("spliced_ifdef_endif", spliced_ifdef_endif, &["-UALT"], 46, 48),
        ("spliced_if0_endif", spliced_if0_endif, &[], 38, 40),
        ("spliced_else_endif", spliced_else_endif, &["-DALT"], 62, 64),
        ("spliced_else", spliced_else, &["-UALT"], 46, 48),
        ("spliced_elif", spliced_elif, &["-UALT"], 46, 48),
    ];

    for &(label, src, flags, bs, hash) in skipped_cases {
        assert_eq!(src.as_bytes()[bs], b'\\', "{label} bs");
        assert_eq!(src.as_bytes()[hash], b'#', "{label} hash");
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, flags);
        }
    }
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), spliced_define, &[]);
    }

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            for &(label, src, flags, bs, hash) in skipped_cases {
                with_front_end(dir.as_ref(), compat, flags, src, scope, |u| {
                    let ns = u.ns("ns");
                    let ctx = format!("{label} {compat} {scope:?}");
                    assert_eq!(u.at(bs), Err(R::SkippedGroup), "{ctx} at backslash");
                    assert_eq!(u.at_in(bs, ns), Err(R::SkippedGroup), "{ctx} at backslash outer");
                    for bad in [bs + 1, hash] {
                        assert_eq!(u.at(bad), Err(R::InsideDirective), "{ctx} @{bad}");
                        assert_eq!(u.at_in(bad, ns), Err(R::InsideDirective), "{ctx} @{bad} outer");
                    }
                });
            }

            with_front_end(dir.as_ref(), compat, &[], spliced_define, scope, |u| {
                let ns = u.ns("ns");
                let bs = before(spliced_define, "\\\n#define");
                let hash = before(spliced_define, "#define");
                let ctx = format!("spliced_define {compat} {scope:?}");
                for ok_off in [bs, hash] {
                    assert_opening_end_admitted(
                        &u,
                        ok_off,
                        ns,
                        &[ns],
                        Some("f"),
                        Some(DeclKind::Function),
                        &ctx,
                    );
                }
                assert_eq!(u.at(bs + 1), Err(R::UnknownText), "{ctx} inside splice");
                assert_eq!(u.at_in(bs + 1, ns), Err(R::UnknownText), "{ctx} inside splice outer");
                assert_eq!(u.at(hash + 1), Err(R::InsideDirective), "{ctx} after hash");
                assert_eq!(
                    u.at_in(hash + 1, ns),
                    Err(R::InsideDirective),
                    "{ctx} after hash outer"
                );
            });
        }
    }
}

/// WP-5275 (i): Nested head-neutral helper macros inside Rule 3 paired
/// linkage macros (`C_BEGIN` / `C_END`) plus strictly allowlisted scope-free
/// diagnostic `_Pragma("...")` (`clang diagnostic ...` and `GCC diagnostic ...`),
/// including A5-gated open helpers and soundness negatives.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5275_paired_linkage_nested_helpers_and_diagnostic_pragma() {
    let dir = scratch::scratch("wp5275-paired-helpers");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let extern_c_clang_pragma = "\
#ifdef __clang__
#define STRICT_BEGIN _Pragma(\"clang diagnostic push\") _Pragma(\"clang diagnostic ignored \\\"-Wstrict-prototypes\\\"\")
#define STRICT_END _Pragma(\"clang diagnostic pop\")
#else
#define STRICT_BEGIN
#define STRICT_END
#endif
#ifdef __cplusplus
#define C_BEGIN extern \"C\" { STRICT_BEGIN
#define C_END STRICT_END }
#else
#define C_BEGIN STRICT_BEGIN
#define C_END STRICT_END
#endif
C_BEGIN
void f();
C_END
namespace legacy { int move(); int stay(); }
";

    let extern_c_gcc_pragma = "\
#ifdef __GNUC__
#define STRICT_BEGIN _Pragma(\"GCC diagnostic push\") _Pragma(\"GCC diagnostic warning \\\"-Wstrict-prototypes\\\"\") _Pragma(\"GCC diagnostic error \\\"-Wreturn-type\\\"\")
#define STRICT_END _Pragma(\"GCC diagnostic pop\")
#else
#define STRICT_BEGIN
#define STRICT_END
#endif
#ifdef __cplusplus
#define C_BEGIN extern \"C\" { STRICT_BEGIN
#define C_END STRICT_END }
#else
#define C_BEGIN STRICT_BEGIN
#define C_END STRICT_END
#endif
C_BEGIN
void f();
C_END
namespace legacy { int move(); int stay(); }
";

    let extern_c_empty_helpers = "\
#ifdef __clang__
#define STRICT_BEGIN
#define STRICT_END
#else
#define STRICT_BEGIN
#define STRICT_END
#endif
#ifdef __cplusplus
#define C_BEGIN extern \"C\" { STRICT_BEGIN
#define C_END STRICT_END }
#else
#define C_BEGIN STRICT_BEGIN
#define C_END STRICT_END
#endif
C_BEGIN
void f();
C_END
namespace legacy { int move(); int stay(); }
";

    let pos_cases: &[(&str, &str, &[&[&str]])] = &[
        (
            "clang_diag_pragma",
            extern_c_clang_pragma,
            &[&["-std=c++17"], &["-std=c++17", "-U__clang__"]],
        ),
        ("gcc_diag_pragma", extern_c_gcc_pragma, &[&["-std=c++17"], &["-std=c++17", "-U__GNUC__"]]),
        (
            "empty_helpers",
            extern_c_empty_helpers,
            &[&["-std=c++17"], &["-std=c++17", "-U__clang__"]],
        ),
    ];
    for &(label, src, flag_sets) in pos_cases {
        for &flags in flag_sets {
            for &cc in &clangs {
                // clang ignores -U__clang__ with a warning or uses its builtin; compile with -std=c++17.
                if !flags.contains(&"-U__clang__") && !flags.contains(&"-U__GNUC__") {
                    compile_with_clang(cc, dir.as_ref(), src, flags);
                }
            }
            for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                    with_front_end(dir.as_ref(), compat, flags, src, scope, |u| {
                        let legacy = u.ns("legacy");
                        let at_stay = before(src, "int stay();");
                        let at_inside = before(src, "void f();");

                        // Cut between `C_BEGIN` and `C_END` MUST refuse!
                        assert!(
                            u.at(at_inside).is_err(),
                            "{label} {flags:?} {compat} {scope:?} cut between C_BEGIN/C_END must refuse"
                        );

                        // Cut after `C_END` certifies even with A5 OFF.
                        let ev_tu = u.at_ev(at_stay).unwrap_or_else(|e| {
                            panic!("{label} {flags:?} {compat} {scope:?} TU-wide: {e:?}")
                        });
                        assert_eq!(ev_tu.placement.opening, legacy);
                        assert!(ev_tu.assumptions.contains(PlacementAssumptions::R1_PAIRED_CHAINS));
                        assert!(
                            ev_tu.assumptions.contains(PlacementAssumptions::R2_HEAD_NEUTRAL_MACRO)
                        );
                        assert!(
                            !ev_tu
                                .assumptions
                                .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
                        );

                        let ev_sc = u.at_in_ev(at_stay, legacy).unwrap_or_else(|e| {
                            panic!("{label} {flags:?} {compat} {scope:?} scoped: {e:?}")
                        });
                        assert_eq!(ev_sc.placement.opening, legacy);
                        assert!(ev_sc.assumptions.contains(PlacementAssumptions::R1_PAIRED_CHAINS));
                    });
                }
            }
        }
    }

    // Open helper inside `C_BEGIN`/`C_END`: refuses with A5 OFF, certifies
    // with A5 ON and emits `A5_EXTERNAL_DEFS_NEUTRAL`.
    let open_helper_src = "\
#ifndef EXT_STRICT_BEGIN
#define EXT_STRICT_BEGIN _Pragma(\"clang diagnostic push\")
#endif
#ifndef EXT_STRICT_END
#define EXT_STRICT_END _Pragma(\"clang diagnostic pop\")
#endif
#ifdef __cplusplus
#define C_BEGIN extern \"C\" { EXT_STRICT_BEGIN
#define C_END EXT_STRICT_END }
#else
#define C_BEGIN EXT_STRICT_BEGIN
#define C_END EXT_STRICT_END
#endif
C_BEGIN
void f();
C_END
namespace legacy { int move(); int stay(); }
";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), open_helper_src, &["-std=c++17"]);
    }
    let a5_on = PlacementOptions::with_a5_discover_all();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            open_helper_src,
            PpRecordScope::Structure,
            |u| {
                let legacy = u.ns("legacy");
                let at_stay = before(open_helper_src, "int stay();");
                let at_inside = before(open_helper_src, "void f();");
                assert!(u.at(at_stay).is_err(), "{compat} open helper A5-OFF must refuse");
                assert!(
                    u.at_opts(at_inside, &a5_on).is_err(),
                    "{compat} cut inside C_BEGIN/C_END must refuse even with A5 ON"
                );
                let ev = u
                    .at_opts(at_stay, &a5_on)
                    .unwrap_or_else(|e| panic!("{compat} open helper A5-ON TU-wide: {e:?}"));
                assert_eq!(ev.placement.opening, legacy);
                assert!(ev.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
                assert!(ev.assumptions.contains(PlacementAssumptions::R1_PAIRED_CHAINS));
                let ev_sc = u
                    .at_in_opts(at_stay, legacy, &a5_on)
                    .unwrap_or_else(|e| panic!("{compat} open helper A5-ON scoped: {e:?}"));
                assert_eq!(ev_sc.placement.opening, legacy);
                assert!(ev_sc.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
            },
        );
    }

    // Soundness negatives (MUST REFUSE even with A5 ON!):
    let neg_cases: &[(&str, &str)] = &[
        (
            "helper_expands_to_lbrace_in_alt_arm",
            "\
#ifdef ALT
#define BAD_H {
#else
#define BAD_H
#endif
#ifdef __cplusplus
#define C_BEGIN extern \"C\" { BAD_H
#define C_END }
#else
#define C_BEGIN BAD_H
#define C_END
#endif
C_BEGIN
void f();
C_END
namespace legacy { int move(); int stay(); }
",
        ),
        (
            "helper_expands_to_namespace_open_in_alt_arm",
            "\
#ifdef ALT
#define BAD_H namespace bad {
#else
#define BAD_H
#endif
#ifdef __cplusplus
#define C_BEGIN extern \"C\" { BAD_H
#define C_END }
#else
#define C_BEGIN BAD_H
#define C_END
#endif
C_BEGIN
void f();
C_END
namespace legacy { int move(); int stay(); }
",
        ),
        (
            "u_pragma_push_macro_rejected",
            "\
#ifdef ALT
#define BAD_P _Pragma(\"push_macro(\\\"X\\\")\")
#else
#define BAD_P
#endif
BAD_P
void f();
namespace legacy { int move(); int stay(); }
",
        ),
        (
            "u_pragma_once_rejected_in_macro",
            "\
#ifdef ALT
#define BAD_P _Pragma(\"once\")
#else
#define BAD_P
#endif
BAD_P
void f();
namespace legacy { int move(); int stay(); }
",
        ),
        (
            "u_pragma_unknown_rejected",
            "\
#ifdef ALT
#define BAD_P _Pragma(\"unknown_vendor_pragma\")
#else
#define BAD_P
#endif
BAD_P
void f();
namespace legacy { int move(); int stay(); }
",
        ),
    ];
    for &(label, src) in neg_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-std=c++17", "-UALT"]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", "-UALT"],
                src,
                PpRecordScope::Structure,
                |u| {
                    let at_stay = before(src, "int stay();");
                    assert!(
                        u.at_opts(at_stay, &a5_on).is_err(),
                        "{label} {compat} must refuse even with A5 ON, got {:?}",
                        u.at_opts(at_stay, &a5_on)
                    );
                },
            );
        }
    }
}

/// WP-5275 (iii): Equal-delta conditional chains (`Path.inc` shape) with
/// explicit `#else`, matching positive brace delta `d > 0`, non-negative
/// prefix depth, balanced `()`/`[]`, and strict no-head-keyword guards,
/// plus all soundness negative twins.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5275_equal_delta_chains() {
    let dir = scratch::scratch("wp5275-equal-delta");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let live_top = "\
void check(int x) {
#ifdef __GNU__
  switch (x) {
#else
  switch (x + 1) {
#endif
  default: break;
  }
}
namespace legacy { int move(); int stay(); }
";

    let live_inside_ns_and_outer_cond = "\
namespace legacy {
void check(int x) {
#if defined(OS_A) || defined(__GNU__)
#ifdef __GNU__
  switch (x) {
#else
  switch (x + 1) {
#endif
  default: break;
  }
#else
  (void)x;
#endif
}
int move();
int stay();
}
";

    std::fs::write(
        dir.join("skipped_eq_delta.h"),
        "\
void skipped_check(int x) {
#ifdef __GNU__
  switch (x) {
#else
  switch (x + 1) {
#endif
  default: break;
  }
}
",
    )
    .unwrap();
    let in_skipped_hdr = "\
#ifdef USE_SKIPPED_EQ
#include \"skipped_eq_delta.h\"
#endif
namespace legacy { int move(); int stay(); }
";

    let eq_pos_cases: &[(&str, &str, &[&[&str]], bool)] = &[
        (
            "live_top",
            live_top,
            &[&["-std=c++17", "-U__GNU__"], &["-std=c++17", "-D__GNU__"]],
            false,
        ),
        (
            "nested_in_ns_and_outer_cond",
            live_inside_ns_and_outer_cond,
            &[
                &["-std=c++17", "-DOS_A", "-U__GNU__"],
                &["-std=c++17", "-DOS_A", "-D__GNU__"],
                &["-std=c++17", "-UOS_A", "-U__GNU__"],
            ],
            true,
        ),
        ("in_skipped_header", in_skipped_hdr, &[&["-std=c++17", "-UUSE_SKIPPED_EQ"]], true),
    ];
    for &(label, src, flag_sets, expect_tag_scoped) in eq_pos_cases {
        for &flags in flag_sets {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), src, flags);
            }
            for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                    with_front_end(dir.as_ref(), compat, flags, src, scope, |u| {
                        let legacy = u.ns("legacy");
                        let at_stay = before(src, "int stay();");
                        let ev_tu = u.at_ev(at_stay).unwrap_or_else(|e| {
                            panic!("{label} {flags:?} {compat} {scope:?} TU-wide: {e:?}")
                        });
                        assert_eq!(ev_tu.placement.opening, legacy);
                        assert!(
                            ev_tu.assumptions.contains(PlacementAssumptions::R1_EQUAL_DELTA_CHAIN),
                            "{label} missing R1_EQUAL_DELTA_CHAIN: {:?}",
                            ev_tu.assumptions.tags()
                        );
                        assert!(ev_tu.assumptions.tags().contains(&"R1-equal-delta-chain"));

                        let ev_sc = u.at_in_ev(at_stay, legacy).unwrap_or_else(|e| {
                            panic!("{label} {flags:?} {compat} {scope:?} scoped: {e:?}")
                        });
                        assert_eq!(ev_sc.placement.opening, legacy);
                        if expect_tag_scoped {
                            assert!(
                                ev_sc
                                    .assumptions
                                    .contains(PlacementAssumptions::R1_EQUAL_DELTA_CHAIN)
                            );
                        }
                    });
                }
            }
        }
    }

    std::fs::write(
        dir.join("skipped_eq_macro_arg_ns.h"),
        "\
#define ID(x) x
#ifdef ALT
ID(namespace) q {
#else
void f() {
#endif
  int v;
}
",
    )
    .unwrap();

    // Soundness negatives (ALL MUST REFUSE under both A5 OFF and A5 ON!):
    let neg_cases: &[(&str, &str, &[&str])] = &[
        (
            "namespace_heads",
            "#ifdef ALT\nnamespace x {\n#else\nnamespace y {\n#endif\n  int v;\n}\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        (
            "linkage_heads",
            "#ifdef ALT\nextern \"C\" {\n#else\nextern \"C++\" {\n#endif\n  void g();\n}\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        (
            "struct_heads",
            "#ifdef ALT\nstruct X {\n#else\nstruct Y {\n#endif\n  int f;\n};\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        (
            "missing_else",
            "void check(int x) {\n#ifdef ALT\n  switch (x) {\n#endif\n  (void)x;\n}\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        (
            "unequal_deltas",
            "void check(int x) {\n#ifdef ALT\n  if (x) { {\n#else\n  if (x) {\n#endif\n  }\n}\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        (
            "negative_prefix_depth",
            "void check(int x) {\n  if (x) {\n#ifdef ALT\n  } if (x) {\n#else\n  } if (x + 1) {\n#endif\n  }\n}\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        (
            "unbalanced_parens",
            "void check(int x, int y) {\n#ifdef ALT\n  if (x) { if (y &&\n#else\n  if (y) { if (x &&\n#endif\n      true) {}\n  }\n}\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        (
            "macro_hidden_namespace_head",
            "#define NS_KW namespace\n#ifdef ALT\nNS_KW x {\n#else\nNS_KW y {\n#endif\n  int v;\n}\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        (
            "macro_arg_namespace_head",
            "#define ID(x) x\n#ifdef ALT\nID(namespace) q {\n#else\nvoid f() {\n#endif\n  int v;\n}\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        (
            "macro_arg_struct_head",
            "#define ID(x) x\n#ifdef ALT\nID(struct) S {\n#else\nvoid f() {\n#endif\n  int v;\n};\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        (
            "macro_arg_transitive_namespace_head",
            "#define ID(x) x\n#define KW namespace\n#ifdef ALT\nID(KW) q {\n#else\nvoid f() {\n#endif\n  int v;\n}\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        (
            "macro_arg_transitive_struct_head",
            "#define ID(x) x\n#define KW struct\n#ifdef ALT\nID(KW) S {\n#else\nvoid f() {\n#endif\n  int v;\n};\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        (
            "skipped_header_macro_arg_namespace_head",
            "#ifdef USE_SKIPPED_BAD_EQ\n#include \"skipped_eq_macro_arg_ns.h\"\n#endif\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UUSE_SKIPPED_BAD_EQ"],
        ),
        (
            "nested_cond_namespace_head_in_equal_delta",
            "#ifdef ALT\n#ifdef INNER\nnamespace q\n#endif\n{\n#else\nvoid f() {\n#endif\n  int v;\n}\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
        (
            "paste_hidden_struct_head",
            "#define PASTE(a, b) a ## b\n#ifdef ALT\nPASTE(str, uct) S {\n#else\nvoid f() {\n#endif\n  int v;\n};\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
        ),
    ];
    let a5_on = PlacementOptions::with_a5_discover_all();
    for &(label, src, flags) in neg_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, flags);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, flags, src, PpRecordScope::Structure, |u| {
                let at_stay = before(src, "int stay();");
                assert!(
                    u.at(at_stay).is_err(),
                    "{label} {compat} A5 OFF must refuse, got {:?}",
                    u.at(at_stay)
                );
                assert!(
                    u.at_opts(at_stay, &a5_on).is_err(),
                    "{label} {compat} A5 ON must refuse, got {:?}",
                    u.at_opts(at_stay, &a5_on)
                );
            });
        }
    }
}

/// WP-5275 (ii)+(iv): Header-order invariance for skipped headers using the
/// `#ifdef M / #undef M / #endif` guard-undef idiom (`Atomic.h` shape) paired
/// with `#ifndef` feature-test wrapper (`Compiler.h` shape) and inner
/// visibility macro (`abi-breaking.h` shape), plus soundness negative twins.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5275_header_order_skipped_undef_and_abi_breaking() {
    let dir = scratch::scratch("wp5275-header-order");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    // `compiler_like.h`: `#ifndef` wrapper over `__has_cpp_attribute`, testing
    // `nodiscard` and `gnu::visibility` (requires A5 because of `#ifndef`).
    std::fs::write(
        dir.join("compiler_like.h"),
        "\
#ifndef PROJ_COMPILER_LIKE_H
#define PROJ_COMPILER_LIKE_H
#ifndef PROJ_HAS_CPP_ATTR
#if defined(__cplusplus) && defined(__has_cpp_attribute)
#define PROJ_HAS_CPP_ATTR(x) __has_cpp_attribute(x)
#else
#define PROJ_HAS_CPP_ATTR(x) 0
#endif
#endif
#if PROJ_HAS_CPP_ATTR(gnu::visibility)
#define PROJ_VIS_HIDDEN [[gnu::visibility(\"hidden\")]]
#else
#define PROJ_VIS_HIDDEN
#endif
#if PROJ_HAS_CPP_ATTR(nodiscard) >= 201907L
#define PROJ_CTOR_NODISCARD [[nodiscard]]
#else
#define PROJ_CTOR_NODISCARD
#endif
#endif
",
    )
    .unwrap();

    // `abi_like.h`: conditionally defines `PROJ_HIDDEN` using `visibility`,
    // uses it in `namespace proj`, then `#undef`s it.
    std::fs::write(
        dir.join("abi_like.h"),
        "\
#ifndef PROJ_ABI_LIKE_H
#define PROJ_ABI_LIKE_H
#define PROJ_ABI_CHECKS 0
#if defined(__cplusplus)
#if !(defined(_AIX) && defined(__GNUC__) && !defined(__clang__))
#define PROJ_HIDDEN __attribute__((visibility(\"hidden\")))
#else
#define PROJ_HIDDEN
#endif
namespace proj {
#if PROJ_ABI_CHECKS
extern int EnableChecks;
PROJ_HIDDEN int *VerifyEnable = &EnableChecks;
#else
extern int DisableChecks;
PROJ_HIDDEN int *VerifyDisable = &DisableChecks;
#endif
}
#undef PROJ_HIDDEN
#endif
#endif
",
    )
    .unwrap();

    // `atomic_like.h`: skipped fallback header with `#ifdef MyFence / #undef MyFence / #endif`
    // followed by `void MyFence();`.
    std::fs::write(
        dir.join("atomic_like.h"),
        "\
#ifndef PROJ_ATOMIC_LIKE_H
#define PROJ_ATOMIC_LIKE_H
#ifdef MyFence
#undef MyFence
#endif
namespace proj {
namespace sys {
  void MyFence();
}
}
#endif
",
    )
    .unwrap();

    // `map_like.h`: includes `compiler_like.h` and uses `PROJ_CTOR_NODISCARD`.
    std::fs::write(
        dir.join("map_like.h"),
        "\
#ifndef PROJ_MAP_LIKE_H
#define PROJ_MAP_LIKE_H
#include \"compiler_like.h\"
namespace proj {
struct MapHolder {
  PROJ_CTOR_NODISCARD MapHolder() = default;
};
}
#endif
",
    )
    .unwrap();

    // `thread_like.h`: includes `abi_like.h`, `compiler_like.h`, and has a
    // skipped `#include "atomic_like.h"`.
    std::fs::write(
        dir.join("thread_like.h"),
        "\
#ifndef PROJ_THREAD_LIKE_H
#define PROJ_THREAD_LIKE_H
#include \"abi_like.h\"
#include \"compiler_like.h\"
#define PROJ_USE_STD_ONCE 1
#if PROJ_USE_STD_ONCE
#else
#include \"atomic_like.h\"
#endif
namespace proj { void run_once(); }
#endif
",
    )
    .unwrap();

    let order_cases: &[(&str, &str)] = &[
        ("map_only", "#include \"map_like.h\"\nnamespace legacy { int move(); int stay(); }\n"),
        (
            "thread_only",
            "#include \"thread_like.h\"\nnamespace legacy { int move(); int stay(); }\n",
        ),
        (
            "map_then_thread",
            "#include \"map_like.h\"\n#include \"thread_like.h\"\nnamespace legacy { int move(); int stay(); }\n",
        ),
        (
            "thread_then_map",
            "#include \"thread_like.h\"\n#include \"map_like.h\"\nnamespace legacy { int move(); int stay(); }\n",
        ),
    ];
    let a5_on = PlacementOptions::with_a5_discover_all();
    for &(label, src) in order_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-std=c++17"]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, scope, |u| {
                    let legacy = u.ns("legacy");
                    let at_stay = before(src, "int stay();");
                    // With A5 OFF, `#ifndef PROJ_HAS_CPP_ATTR` keeps `nodiscard`/`visibility` open.
                    assert!(
                        u.at(at_stay).is_err(),
                        "{label} {compat} {scope:?} A5-OFF must refuse"
                    );
                    // With A5 ON, EVERY order certifies `Ok` with `A5_EXTERNAL_DEFS_NEUTRAL`.
                    let ev_tu = u.at_opts(at_stay, &a5_on).unwrap_or_else(|e| {
                        panic!("{label} {compat} {scope:?} A5-ON TU-wide: {e:?}")
                    });
                    assert_eq!(ev_tu.placement.opening, legacy);
                    assert!(
                        ev_tu.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
                    );
                    let ev_sc = u.at_in_opts(at_stay, legacy, &a5_on).unwrap_or_else(|e| {
                        panic!("{label} {compat} {scope:?} A5-ON scoped: {e:?}")
                    });
                    assert_eq!(ev_sc.placement.opening, legacy);
                    assert!(
                        ev_sc.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
                    );
                });
            }
        }
    }

    // Standalone skipped `atomic_like.h` WITHOUT `#ifndef` wrapper certifies EVEN WITH A5 OFF!
    let atomic_only_src = "\
#define USE_FAST 1
#if USE_FAST
#else
#include \"atomic_like.h\"
#endif
namespace legacy { int move(); int stay(); }
";
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), atomic_only_src, &["-std=c++17"]);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            atomic_only_src,
            PpRecordScope::Structure,
            |u| {
                let legacy = u.ns("legacy");
                let at_stay = before(atomic_only_src, "int stay();");
                let ev = u
                    .at_ev(at_stay)
                    .unwrap_or_else(|e| panic!("atomic_only {compat} A5-OFF TU-wide: {e:?}"));
                assert_eq!(ev.placement.opening, legacy);
                assert!(ev.assumptions.contains(PlacementAssumptions::R1_TRANSITIVE_LEX));
                assert!(!ev.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
            },
        );
    }

    // Soundness negative twins (MUST REFUSE even with A5 ON!):
    std::fs::write(
        dir.join("atomic_bad_else.h"),
        "\
#ifdef MyFenceBad
#undef MyFenceBad
#else
#define MyFenceBad namespace bad {
#endif
void MyFenceBad();
",
    )
    .unwrap();
    std::fs::write(dir.join("redef_fence.h"), "#define MyFenceRedef namespace bad {\n").unwrap();
    std::fs::write(
        dir.join("atomic_bad_redef.h"),
        "\
#ifdef MyFenceRedef
#undef MyFenceRedef
#endif
#include \"redef_fence.h\"
void MyFenceRedef();
",
    )
    .unwrap();
    std::fs::write(dir.join("order_bad_a.h"), "#define ORDER_HOOK namespace bad {\n").unwrap();
    std::fs::write(
        dir.join("order_bad_b.h"),
        "#ifndef ORDER_HOOK\n#define ORDER_HOOK\n#endif\nORDER_HOOK\nvoid h();\n",
    )
    .unwrap();

    let neg_order_cases: &[(&str, &str)] = &[
        (
            "skipped_ifdef_undef_with_else_define_scope",
            "#define USE_FAST 1\n#if USE_FAST\n#else\n#include \"atomic_bad_else.h\"\n#endif\nnamespace legacy { int move(); int stay(); }\n",
        ),
        (
            "skipped_ifdef_undef_invalidated_by_include",
            "#define USE_FAST 1\n#if USE_FAST\n#else\n#include \"atomic_bad_redef.h\"\n#endif\nnamespace legacy { int move(); int stay(); }\n",
        ),
        (
            "order_sensitive_scope_macro",
            "#include \"order_bad_b.h\"\n#ifdef LATE_HOOK\n#include \"order_bad_a.h\"\n#endif\nnamespace legacy { int move(); int stay(); }\n",
        ),
    ];
    for &(label, src) in neg_order_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-std=c++17", "-ULATE_HOOK"]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", "-ULATE_HOOK"],
                src,
                PpRecordScope::Structure,
                |u| {
                    let at_stay = before(src, "int stay();");
                    assert!(
                        u.at_opts(at_stay, &a5_on).is_err(),
                        "{label} {compat} must refuse even with A5 ON, got {:?}",
                        u.at_opts(at_stay, &a5_on)
                    );
                },
            );
        }
    }
}

/// WP-5275 (v): Gap right after a namespace-scope function-like macro
/// invocation (`YAMLTraits.h` `LLVM_YAML_IS_SEQUENCE_VECTOR(...)` shape where
/// a locally-Fixed, Rule-B-clean, boundary-ending macro references a
/// transparent platform macro such as `static_assert` from `<cassert>`), plus
/// soundness negative twins.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5275_gap_after_namespace_scope_func_macro() {
    let dir = scratch::scratch("wp5275-func-macro-gap");
    let sys_dir = dir.join("sys_inc");
    std::fs::create_dir_all(&sys_dir).unwrap();
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    // System header mimicking glibc `<assert.h>` / libc++ `<__config>` defining
    // `static_assert` inside `#if !defined(__cplusplus)`.
    std::fs::write(
        sys_dir.join("plat_assert.h"),
        "#if !defined(__cplusplus)\n#define static_assert _Static_assert\n#endif\n",
    )
    .unwrap();

    let yaml_traits_h = "\
#ifndef PROJ_YAML_TRAITS_H
#define PROJ_YAML_TRAITS_H
#include <plat_assert.h>
namespace proj {
namespace yaml {
template <typename T> struct SequenceTraits;
}
}
#define PROJ_YAML_IS_SEQ_IMPL(TYPE, FLOW) \\
  namespace proj { \\
  namespace yaml { \\
  static_assert(sizeof(TYPE) > 0, \"non-empty type\"); \\
  template <> struct SequenceTraits<TYPE> { \\
    static const bool flow = FLOW; \\
  }; \\
  } \\
  }
#define PROJ_YAML_IS_SEQ(type) PROJ_YAML_IS_SEQ_IMPL(type, false)
#endif
";
    std::fs::write(dir.join("yaml_traits_like.h"), yaml_traits_h).unwrap();

    let positive_src = "\
#include \"yaml_traits_like.h\"
struct MyItem { int x; };
PROJ_YAML_IS_SEQ(MyItem)
namespace legacy { int move(); int stay(); }
";
    let isys = format!("-isystem{}", sys_dir.display());
    let flags = ["-std=c++17", isys.as_str()];

    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), positive_src, &flags);
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            with_front_end(dir.as_ref(), compat, &flags, positive_src, scope, |u| {
                let legacy = u.ns("legacy");
                let at_stay = before(positive_src, "int stay();");
                // Certifies BOTH TU-wide AND scoped EVEN WITH A5 OFF!
                let ev_tu = u
                    .at_ev(at_stay)
                    .unwrap_or_else(|e| panic!("yaml_like {compat} {scope:?} TU-wide: {e:?}"));
                assert_eq!(ev_tu.placement.opening, legacy);
                let ev_sc = u
                    .at_in_ev(at_stay, legacy)
                    .unwrap_or_else(|e| panic!("yaml_like {compat} {scope:?} scoped: {e:?}"));
                assert_eq!(ev_sc.placement.opening, legacy);
            });
        }
    }

    // Soundness negatives (MUST REFUSE!):
    let neg_cases: &[(&str, &str, &[&str])] = &[
        (
            "unstable_func_macro_before_opening",
            "\
#include \"yaml_traits_like.h\"
struct MyItem { int x; };
#ifdef ALT
#define MAYBE_SEQ(T) extern \"C\"
#else
#define MAYBE_SEQ(T) PROJ_YAML_IS_SEQ(T)
#endif
MAYBE_SEQ(MyItem)
namespace legacy { int move(); int stay(); }
",
            &["-std=c++17", "-UALT"],
        ),
        (
            "hot_open_arg_in_func_macro_before_opening",
            "\
#include \"yaml_traits_like.h\"
struct MyItem { int x; };
struct OtherItem { int y; };
#ifdef OPEN_ARG
#endif
PROJ_YAML_IS_SEQ(MyItem)
#define CALL_OPEN(X) PROJ_YAML_IS_SEQ(X)
CALL_OPEN(OPEN_ARG)
namespace legacy { int move(); int stay(); }
",
            &["-std=c++17", "-DOPEN_ARG=OtherItem"],
        ),
        (
            "fixed_macro_not_ending_at_boundary",
            "\
#include <plat_assert.h>
#define NO_BOUNDARY(T) namespace proj { struct T {}; } PROJ_TAIL
#ifdef ALT
#define PROJ_TAIL inline
#else
#define PROJ_TAIL
#endif
NO_BOUNDARY(Item2)
namespace legacy { int move(); int stay(); }
",
            &["-std=c++17", "-UALT"],
        ),
    ];
    for &(label, src, extra) in neg_cases {
        let mut all_flags: Vec<&str> = extra.to_vec();
        all_flags.push(isys.as_str());
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &all_flags);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &all_flags, src, PpRecordScope::Structure, |u| {
                let legacy = u.ns("legacy");
                let at_stay = before(src, "int stay();");
                assert!(
                    u.at(at_stay).is_err(),
                    "{label} {compat} TU-wide must refuse, got {:?}",
                    u.at(at_stay)
                );
                assert!(
                    u.at_in(at_stay, legacy).is_err(),
                    "{label} {compat} scoped must refuse, got {:?}",
                    u.at_in(at_stay, legacy)
                );
            });
        }
    }
}

/// WP-5278: `<cstdlib>` repro — an ordinary `#include <cstdlib>` records
/// platform macros with scope tokens (`__BEGIN_DECLS`, `_GLIBCXX_BEGIN_EXTERN_C`,
/// `_GLIBCXX_BEGIN_NAMESPACE_CXX11`, ...), which `non_neutral_external_macros`
/// and `external_macro_neutrality` report as `NonNeutral` with exact `file:line`
/// provenance and reason at both compat 19 and 22.
#[test]
fn wp5278_cstdlib_non_neutral_external_macros() {
    let dir = scratch::scratch("wp5278-cstdlib-repro");
    let src = "\
#include <cstdlib>
namespace legacy {
  int move();
  int stay();
}
";
    let expected_non_neutral: &[&str] = &[
        "_GLIBCXX17_INLINE",
        "_GLIBCXX_BEGIN_EXTERN_C",
        "_GLIBCXX_BEGIN_INLINE_ABI_NAMESPACE",
        "_GLIBCXX_BEGIN_NAMESPACE_CXX11",
        "_GLIBCXX_BEGIN_NAMESPACE_LDBL_OR_CXX11",
        "_GLIBCXX_END_EXTERN_C",
        "_GLIBCXX_END_INLINE_ABI_NAMESPACE",
        "_GLIBCXX_END_NAMESPACE_CXX11",
        "_GLIBCXX_END_NAMESPACE_LDBL_OR_CXX11",
        "_PSTL_PRAGMA",
        "_PSTL_PRAGMA_DECLARE_REDUCTION",
        "_PSTL_PRAGMA_DECLARE_SIMD",
        "_PSTL_PRAGMA_MESSAGE_IMPL",
        "_PSTL_PRAGMA_SIMD",
        "_PSTL_PRAGMA_SIMD_REDUCTION",
        "__BEGIN_DECLS",
        "__END_DECLS",
        "__errordecl",
        "__extern_always_inline",
        "__extern_inline",
        "__fortify_function",
        "__glibc_macro_warning",
        "__glibc_macro_warning1",
        "__private_extern__",
    ];
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
            let non_neutral = non_neutral_external_macros(u.ast, u.sm, u.pp);
            let actual_names: Vec<&str> = non_neutral.keys().map(String::as_str).collect();
            assert_eq!(
                actual_names, expected_non_neutral,
                "{compat} exact sorted <cstdlib> non-neutral macro set mismatch"
            );
            for &expected in expected_non_neutral {
                let prov = non_neutral.get(expected).unwrap();
                assert!(!prov.file.is_empty(), "{compat} `{expected}` empty file");
                assert!(prov.line > 0, "{compat} `{expected}` line should be > 0: {prov:?}");
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, expected),
                    ExternalMacroNeutrality::NonNeutral(prov.clone()),
                    "{compat} per-name query must match non_neutral_external_macros for `{expected}`"
                );
            }
        });

        // `Structure`-only record cannot prove neutrality -> `IncompleteRecord`.
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Structure, |u| {
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "__BEGIN_DECLS"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::IncompleteRecord)
            );
            assert!(non_neutral_external_macros(u.ast, u.sm, u.pp).is_empty());
        });
    }
}

/// WP-5278: Exact allowlist round-trip and per-cut isolation across plain
/// placement (TU-wide & scoped), entered child headers, macro arguments, and
/// paired linkage helpers at compat 19 and 22.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5278_a5_allowlist_exact_roundtrip_and_isolation() {
    let dir = scratch::scratch("wp5278-a5-allowlist-roundtrip");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let discover = PlacementOptions::with_a5_discover_all();
    let allow_empty = PlacementOptions::with_a5_allowlist(std::iter::empty::<&str>());

    // Case 1: Two open macros before the cut, plus an unrelated open macro
    // mentioned ONLY after the cut (`UNUSED_OPEN`).
    let two_macros_src = "\
#ifndef PATH_MAX
#define PATH_MAX 4096
#endif
#if !defined(UINT64_MAX)
#define UINT64_MAX 0xffffffffffffffffULL
#endif
#ifndef UNUSED_OPEN
#define UNUSED_OPEN 99
#endif
int a = PATH_MAX;
unsigned long long b = UINT64_MAX;
namespace legacy {
  int move();
  int stay();
}
int later = UNUSED_OPEN;
";

    // Case 2: Open macros inside `namespace legacy` (tests scoped `at_in_opts` too).
    let scoped_two_src = "\
#ifndef PATH_MAX
#define PATH_MAX 4096
#endif
#if !defined(UINT64_MAX)
#define UINT64_MAX 0xffffffffffffffffULL
#endif
#ifndef UNUSED_OPEN
#define UNUSED_OPEN 99
#endif
namespace legacy {
  int a = PATH_MAX;
  unsigned long long b = UINT64_MAX;
  int stay();
  int after = UNUSED_OPEN;
}
";

    // Case 3: Function-like macro called with two open macro arguments.
    let macro_args_src = "\
#ifndef PATH_MAX
#define PATH_MAX 4096
#endif
#if !defined(UINT64_MAX)
#define UINT64_MAX 0xffffffffffffffffULL
#endif
#ifndef UNUSED_OPEN
#define UNUSED_OPEN 99
#endif
#define ADD_TWO(x, y) ((x) + (y))
unsigned long long sum = ADD_TWO(PATH_MAX, UINT64_MAX);
namespace legacy {
  int move();
  int stay();
}
int later = UNUSED_OPEN;
";

    // Case 4: Paired linkage macro with two open head-neutral helpers.
    let paired_helpers_src = "\
#ifndef EXT_STRICT_BEGIN
#define EXT_STRICT_BEGIN _Pragma(\"clang diagnostic push\")
#endif
#ifndef EXT_STRICT_END
#define EXT_STRICT_END _Pragma(\"clang diagnostic pop\")
#endif
#ifndef UNUSED_OPEN
#define UNUSED_OPEN 1
#endif
#ifdef __cplusplus
#define C_BEGIN extern \"C\" { EXT_STRICT_BEGIN
#define C_END EXT_STRICT_END }
#else
#define C_BEGIN EXT_STRICT_BEGIN
#define C_END EXT_STRICT_END
#endif
C_BEGIN
void f();
C_END
namespace legacy {
  int move();
  int stay();
}
int later = UNUSED_OPEN;
";

    // Case 5: Entered child header referencing two open external macros.
    std::fs::write(
        dir.join("child_two_a5.h"),
        "\
#ifndef CHILD_TWO_A5_H
#define CHILD_TWO_A5_H
#ifndef PATH_MAX
#define PATH_MAX 4096
#endif
#if !defined(UINT64_MAX)
#define UINT64_MAX 0xffffffffffffffffULL
#endif
int child_a = PATH_MAX;
unsigned long long child_b = UINT64_MAX;
#endif
",
    )
    .unwrap();
    let child_include_src = "\
#include \"child_two_a5.h\"
#ifndef UNUSED_OPEN
#define UNUSED_OPEN 5
#endif
namespace legacy {
  int move();
  int stay();
}
int later = UNUSED_OPEN;
";

    let cases: &[(&str, &str, &[&str], bool)] = &[
        ("two_macros_tu", two_macros_src, &["PATH_MAX", "UINT64_MAX"], false),
        ("two_macros_scoped", scoped_two_src, &["PATH_MAX", "UINT64_MAX"], true),
        ("macro_args_two", macro_args_src, &["PATH_MAX", "UINT64_MAX"], false),
        ("paired_two_helpers", paired_helpers_src, &["EXT_STRICT_BEGIN", "EXT_STRICT_END"], false),
        ("child_header_two", child_include_src, &["PATH_MAX", "UINT64_MAX"], false),
    ];

    for &(label, src, expected_slice, test_scoped) in cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-std=c++17"]);
        }
        let expected_set: BTreeSet<String> =
            expected_slice.iter().map(|s| (*s).to_owned()).collect();
        let expected_assumed = AssumedExternalMacros::Known(expected_set.clone());
        let allow_exact = PlacementOptions::with_a5_allowlist(expected_set.iter().cloned());

        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
                with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, scope, |u| {
                    let legacy = u.ns("legacy");
                    let at_stay = before(src, "int stay();");

                    // A5 OFF and empty allowlist MUST refuse.
                    assert!(u.at(at_stay).is_err(), "{label} {compat} A5-OFF must refuse");
                    assert!(
                        u.at_opts(at_stay, &allow_empty).is_err(),
                        "{label} {compat} empty allowlist must refuse"
                    );

                    // Discovery returns exact complete set (excluding UNUSED_OPEN).
                    let ev_disc = u
                        .at_opts(at_stay, &discover)
                        .unwrap_or_else(|e| panic!("{label} {compat} {scope:?} discover: {e:?}"));
                    assert_eq!(ev_disc.placement.opening, legacy);
                    assert!(
                        ev_disc
                            .assumptions
                            .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
                    );
                    assert_eq!(
                        ev_disc.assumed_external_macros, expected_assumed,
                        "{label} {compat} {scope:?} discovered set mismatch"
                    );

                    // Exact allowlist reproduces the exact Ok answer.
                    let ev_allow = u
                        .at_opts(at_stay, &allow_exact)
                        .unwrap_or_else(|e| panic!("{label} {compat} {scope:?} exact: {e:?}"));
                    assert_eq!(ev_allow, ev_disc);

                    // Dropping ANY single name from the allowlist MUST refuse.
                    for drop_name in &expected_set {
                        let partial = PlacementOptions::with_a5_allowlist(
                            expected_set.iter().filter(|n| *n != drop_name).cloned(),
                        );
                        assert!(
                            u.at_opts(at_stay, &partial).is_err(),
                            "{label} {compat} dropping `{drop_name}` must refuse"
                        );
                    }

                    if test_scoped {
                        assert!(u.at_in(at_stay, legacy).is_err());
                        let ev_sc_disc = u.at_in_opts(at_stay, legacy, &discover).unwrap();
                        assert_eq!(ev_sc_disc.assumed_external_macros, expected_assumed);
                        let ev_sc_allow = u.at_in_opts(at_stay, legacy, &allow_exact).unwrap();
                        assert_eq!(ev_sc_allow, ev_sc_disc);
                        for drop_name in &expected_set {
                            let partial = PlacementOptions::with_a5_allowlist(
                                expected_set.iter().filter(|n| *n != drop_name).cloned(),
                            );
                            assert!(
                                u.at_in_opts(at_stay, legacy, &partial).is_err(),
                                "{label} {compat} scoped dropping `{drop_name}` must refuse"
                            );
                        }
                    }
                });
            }
        }
    }
}

/// [cpp.concat], [cpp.rescan], [lex.ppnumber]: only a raw numeric
/// argument to a proved suffix helper can discharge the paste obligation.
#[test]
fn wp5290_external_macro_neutrality_proves_literal_suffix_at_the_call() {
    let dir = scratch::scratch("wp5290-literal-suffix-paste");
    let src = include_str!("fixtures/wp5290-literal-suffix-macros.cpp");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
            let verdict = |name| external_macro_neutrality(u.ast, u.sm, u.pp, name);
            for name in [
                "NUMBER",
                "NUMBER_ALIAS",
                "DIRECT_NUMBER",
                "R_TWICE",
                "DIGRAPH_NUMBER",
                "REDEFINED_NUMBER",
                "SAFE_ALTERNATE_CALL",
            ] {
                assert_eq!(verdict(name), ExternalMacroNeutrality::HeadNeutral, "{compat} {name}");
            }
            for name in [
                "SUFFIX",
                "PARAMETER",
                "IDENTIFIER",
                "UNEXPANDED",
                "EMPTY",
                "MULTI_TOKEN",
                "TWO_ARGS_CALL",
                "REPEATED_CALL",
                "KEYWORD_RESULT",
                "PUNCTUATOR_RESULT",
                "GNU_RESULT",
                "FROM_SKIPPED_HELPER",
                "FROM_MALFORMED_HELPER",
                "ALTERNATE_IDENTIFIER",
                "FROM_PUSHED",
                "MIXED_NUMBER",
            ] {
                assert_eq!(
                    verdict(name),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::TokenPaste),
                    "{compat} {name}"
                );
            }
            for name in ["B", "A", "C"] {
                assert_eq!(
                    verdict(name),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias),
                    "{compat} {name}"
                );
            }
            for name in ["SAFE_ALTERNATE", "SKIPPED_HELPER", "MALFORMED_HELPER"] {
                assert!(
                    u.pp.skipped_macros().iter().any(|d| d.name() == Some(name) && d.is_define())
                );
            }
            assert!(matches!(
                verdict("NON_NEUTRAL"),
                ExternalMacroNeutrality::NonNeutral(p) if p.reason == NonNeutralMacroReason::ScopeKeyword
            ));
            for options in [
                PlacementOptions::off(),
                PlacementOptions::off().with_a6_observed_configurations(true),
            ] {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "SKIPPED_ROOT",
                    &options,
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                );
                assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            }
        });
    }
}

/// [cpp.concat]: the call proof needs a full per-command definition record.
#[test]
fn wp5290_external_macro_neutrality_requires_a_full_record() {
    let dir = scratch::scratch("wp5290-literal-suffix-incomplete");
    let src = include_str!("fixtures/wp5290-literal-suffix-macros.cpp");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let expected = ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::IncompleteRecord);
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Structure, |u| {
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "SAFE_ALTERNATE_CALL"),
                expected,
            );
        });
        let mut opts = kiln_driver::front_end::FrontEndOptions::default();
        opts.working_directory = Some(dir.to_path_buf());
        let args = ["-std=c++17", compat, "-fsyntax-only", "unit.cpp"].map(str::to_owned);
        let report = kiln_driver::front_end::run_front_end("kiln++", &args, opts, |fe| {
            assert!(fe.pp.record().is_none());
            fe.external_macro_neutrality("SAFE_ALTERNATE_CALL")
        })
        .unwrap();
        assert_eq!(report.errors, 0);
        assert_eq!(report.driver_errors, 0);
        assert_eq!(report.value, Some(expected));
    }
}

fn wp5296_system_fixture(dir: &std::path::Path) -> std::path::PathBuf {
    let system = dir.join("system");
    std::fs::create_dir(&system).unwrap();
    std::fs::write(
        system.join("limits-fixture.h"),
        "#define LIMIT_SUFFIX(n) n ## UL\n#define LIMIT (LIMIT_SUFFIX(18446744073709551615))\n",
    )
    .unwrap();
    system
}

fn wp5296_directive_range(source: &str, text: &str) -> (u32, u32) {
    let start = before(source, text);
    (u32::try_from(start).unwrap(), u32::try_from(start + text.len()).unwrap())
}

fn wp5296_fallback_arm(u: &Unit<'_>, source: &str, chain_id: u32, guard: &str) -> WaivedArmTarget {
    WaivedArmTarget::ConditionalArm {
        file: u.sm.file_name(u.main).to_owned(),
        chain_id,
        arm_index: 0,
        byte_range: wp5296_directive_range(source, guard),
        condition_text: guard.to_owned(),
    }
}

fn wp5296_a5_a6_placement(u: &Unit<'_>, source: &str, name: &str) {
    let cut = before(source, "int stay();");
    for options in [
        PlacementOptions::off(),
        PlacementOptions::with_a6(),
        PlacementOptions::with_a5_allowlist([] as [&str; 0]).with_a6_observed_configurations(true),
    ] {
        let placement = u.at_opts(cut, &options);
        assert!(placement.is_err(), "open {name} under {options:?}: {placement:?}\n{source}");
    }
    let discover = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow = PlacementOptions::with_a5_allowlist([name]).with_a6_observed_configurations(true);
    let found = u.at_opts(cut, &discover).unwrap_or_else(|e| panic!("{name}: {e:?}\n{source}"));
    assert_eq!(found.placement.opening, u.ns("legacy"));
    assert_eq!(
        found.assumed_external_macros,
        AssumedExternalMacros::Known([name.to_owned()].into())
    );
    assert!(found.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
    assert_eq!(u.at_opts(cut, &allow), Ok(found));
}

/// [cpp.cond], [cpp.replace]: the single-definition fallback establishes
/// per-command neutrality under A6 and leaves the open name under A5.
#[test]
fn wp5296_integer_fallback_a6_receipts() {
    let dir = scratch::scratch("wp5296-integer-fallback");
    let system = wp5296_system_fixture(dir.as_ref());
    let args = ["-isystem", system.to_str().unwrap()];
    let fixture = include_str!("fixtures/wp5296-numeric-fallback.cpp");
    let parenthesized = "#if !defined(LIMIT)";
    for guard in [parenthesized, "#if !defined LIMIT", "#ifndef LIMIT"] {
        let source = fixture.replace(parenthesized, guard);
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &args, &source, PpRecordScope::Full, |u| {
                wp5296_a5_a6_placement(&u, &source, "LIMIT");
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, "LIMIT"),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                );
                let neutrality = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LIMIT",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(neutrality.verdict, ExternalMacroNeutrality::HeadNeutral);
                assert_eq!(
                    neutrality.assumptions,
                    PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS
                );
                assert_eq!(
                    neutrality.assumed_observed_arms,
                    AssumedObservedArms::Known([wp5296_fallback_arm(&u, &source, 0, guard)].into()),
                );
            });
        }
    }
}

/// [cpp.cond], [cpp.include]: the numeric guard staying dead leaves the
/// skipped include free to introduce a different definition.
#[test]
fn wp5296_skipped_include_is_part_of_fallback_neutrality() {
    let dir = scratch::scratch("wp5296-skipped-include");
    let system = wp5296_system_fixture(dir.as_ref());
    let evil = "0;}}namespace evil{unsigned long long w(){return 0";
    std::fs::write(system.join("alt.h"), format!("#define LIMIT {evil}\n")).unwrap();
    let fixture = include_str!("fixtures/wp5296-numeric-fallback.cpp");
    let include = "#include <alt.h>";
    let source = fixture.replace(
        "#include <limits-fixture.h>",
        "#ifdef OTHER\n#include <alt.h>\n#else\n#include <limits-fixture.h>\n#endif",
    );
    let args = ["-isystem", system.to_str().unwrap()];
    for (clang, compat) in
        [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
    {
        wp5296_native_namespaces(clang, dir.as_ref(), &source, &args, &["-DOTHER"]);
        with_front_end(dir.as_ref(), compat, &args, &source, PpRecordScope::Full, |u| {
            wp5296_a5_a6_placement(&u, &source, "LIMIT");
            let neutrality = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "LIMIT",
                &PlacementOptions::with_a6(),
            );
            match neutrality.verdict {
                ExternalMacroNeutrality::HeadNeutral => {
                    assert_eq!(
                        neutrality.assumptions,
                        PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS
                    );
                    let fallback = wp5296_fallback_arm(&u, &source, 1, "#if !defined(LIMIT)");
                    let skipped = WaivedArmTarget::SkippedInclude {
                        file: u.sm.file_name(u.main).to_owned(),
                        chain_id: 0,
                        arm_index: 0,
                        byte_range: wp5296_directive_range(&source, include),
                        include_text: include.to_owned(),
                    };
                    assert_eq!(
                        neutrality.assumed_observed_arms,
                        AssumedObservedArms::Known([fallback, skipped].into())
                    );
                }
                ExternalMacroNeutrality::Unknown(
                    UnknownNeutralityReason::NeverEnteredHeader
                    | UnknownNeutralityReason::SkippedDefine,
                ) => {
                    assert_eq!(neutrality.assumptions, PlacementAssumptions::NONE);
                    assert_eq!(neutrality.assumed_observed_arms, AssumedObservedArms::None);
                }
                other => panic!("{compat}: unexpected neutrality {other:?}"),
            }
        });
    }
}

fn wp5296_native_namespaces(
    clang: &str,
    dir: &std::path::Path,
    source: &str,
    args: &[&str],
    alternate: &[&str],
) {
    // Both commands compile. The declaration changes namespace in the alternate one.
    let observed = format!("{source}\nint check_namespace() {{ return legacy::stay(); }}\n");
    let changed = format!("{source}\nint check_namespace() {{ return evil::stay(); }}\n");
    compile_with_clang(clang, dir, &observed, args);
    compile_with_clang(clang, dir, &changed, &[args, alternate].concat());
}

fn wp5296_assert_fallback(u: &Unit<'_>, source: &str, chain: u32) {
    wp5296_a5_a6_placement(u, source, "LIMIT");
    assert_eq!(
        external_macro_neutrality(u.ast, u.sm, u.pp, "LIMIT"),
        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
    );
    let answer = external_macro_neutrality_with_options(
        u.ast,
        u.sm,
        u.pp,
        "LIMIT",
        &PlacementOptions::with_a6(),
    );
    assert_eq!(answer.verdict, ExternalMacroNeutrality::HeadNeutral);
    assert_eq!(answer.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
    assert_eq!(
        answer.assumed_observed_arms,
        AssumedObservedArms::Known(
            [wp5296_fallback_arm(u, source, chain, "#if !defined(LIMIT)")].into()
        ),
    );
}

/// The query checks one command. A command-line definition that bypasses
/// the live definition has to pass its own A5 check in the other command.
#[test]
fn wp5296_guarded_live_definition_keeps_fallback_and_external_receipts() {
    let dir = scratch::scratch("wp5296-guarded-live");
    let system = wp5296_system_fixture(dir.as_ref());
    let live = std::fs::read_to_string(system.join("limits-fixture.h")).unwrap();
    let malicious = "-DLIMIT=0;}}namespace evil{unsigned long long w(){return 0";
    let fixture = include_str!("fixtures/wp5296-numeric-fallback.cpp");
    let args = ["-isystem", system.to_str().unwrap(), "-D__linux__"];
    for (header, guard, alternate) in [
        ("limits-guarded.h", "#ifndef LIMIT", vec![malicious]),
        ("limits-platform.h", "#ifdef __linux__", vec!["-U__linux__", malicious]),
    ] {
        std::fs::write(system.join(header), format!("{guard}\n{live}#endif\n")).unwrap();
        let source = fixture.replace("limits-fixture.h", header);
        for (clang, compat) in
            [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
        {
            wp5296_native_namespaces(clang, dir.as_ref(), &source, &args, &alternate);
            with_front_end(dir.as_ref(), compat, &args, &source, PpRecordScope::Full, |u| {
                wp5296_assert_fallback(&u, &source, 0);
            });
            let other = [args.as_slice(), &alternate].concat();
            with_front_end(dir.as_ref(), compat, &other, &source, PpRecordScope::Full, |u| {
                for options in [PlacementOptions::off(), PlacementOptions::with_a6()] {
                    let ev = external_macro_neutrality_with_options(
                        u.ast, u.sm, u.pp, "LIMIT", &options,
                    );
                    let ExternalMacroNeutrality::NonNeutral(p) = ev.verdict else {
                        panic!("unexpected incoming LIMIT: {ev:?}");
                    };
                    assert_eq!(p.file, "<command line>");
                    assert_eq!(p.reason, NonNeutralMacroReason::ScopeKeyword);
                    assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
                    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
                }
            });
        }
    }
}

const WP5296_INCLUDE: &str = "#include <limits-fixture.h>";
const WP5296_LITERAL: &str = "0xffffffffffffffffULL";
const WP5296_SCOPE: &str = "0;}}namespace evil{unsigned long long w(){return 0";

fn wp5296_computed_include(directives: &str, fallback: bool) -> String {
    let source =
        include_str!("fixtures/wp5296-numeric-fallback.cpp").replace(WP5296_INCLUDE, directives);
    if fallback {
        source
    } else {
        // Keep LIMIT open in the ordinary neutrality query without a skipped #define.
        source.replace(
            &format!("#if !defined(LIMIT)\n#define LIMIT {WP5296_LITERAL}"),
            "#ifdef LIMIT",
        )
    }
}

fn wp5296_check_header_operand(u: &Unit<'_>, source: &str, alternative: bool, fallback: bool) {
    let strict = if fallback {
        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine)
    } else if alternative {
        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::NeverEnteredHeader)
    } else {
        ExternalMacroNeutrality::HeadNeutral
    };
    assert_eq!(external_macro_neutrality(u.ast, u.sm, u.pp, "LIMIT"), strict, "{source}");
    let query = |options: &PlacementOptions| {
        external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "LIMIT", options)
    };
    let off = query(&PlacementOptions::off());
    assert_eq!(off.verdict, strict, "{source}");
    assert_eq!(off.assumptions, PlacementAssumptions::NONE);
    assert_eq!(off.assumed_observed_arms, AssumedObservedArms::None);

    let answer = query(&PlacementOptions::with_a6());
    let mut arms = BTreeSet::new();
    if alternative {
        arms.insert(wp5296_fallback_arm(u, source, 0, "#ifdef X"));
    }
    if fallback {
        arms.insert(wp5296_fallback_arm(u, source, u32::from(alternative), "#if !defined(LIMIT)"));
    }
    assert_eq!(answer.verdict, ExternalMacroNeutrality::HeadNeutral, "{source}");
    if arms.is_empty() {
        assert_eq!(answer.assumptions, PlacementAssumptions::NONE);
        assert_eq!(answer.assumed_observed_arms, AssumedObservedArms::None);
    } else {
        assert_eq!(answer.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
        assert_eq!(answer.assumed_observed_arms, AssumedObservedArms::Known(arms), "{source}");
    }
}

fn wp5296_switched_header(dir: &std::path::Path, args: &[&str], selector: &str) {
    for operand in ["#include HDR", "#define INDIRECT HDR\n#include INDIRECT"] {
        for fallback in [false, true] {
            let source = wp5296_computed_include(&format!("{selector}\n{operand}"), fallback);
            for (clang, compat) in
                [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
            {
                wp5296_native_namespaces(clang, dir, &source, args, &["-DX"]);
                with_front_end(dir, compat, args, &source, PpRecordScope::Full, |u| {
                    wp5296_check_header_operand(&u, &source, true, fallback);
                });
            }
        }
    }
}

/// [cpp.include]: the include is entered in both commands. Its operand
/// selects another file under -DX while the numeric fallback stays dead.
#[test]
fn wp5296_computed_include_receipts_cover_alternative_definitions() {
    let dir = scratch::scratch("wp5296-computed-include");
    let system = wp5296_system_fixture(dir.as_ref());
    std::fs::write(system.join("evil.h"), format!("#define LIMIT {WP5296_SCOPE}\n")).unwrap();
    let args = ["-isystem", system.to_str().unwrap()];
    let selector = "#ifdef X\n#define HDR <evil.h>\n#else\n#define HDR <limits-fixture.h>\n#endif";
    wp5296_switched_header(dir.as_ref(), &args, selector);
}

/// [cpp.include]: even a fixed HDR is rescanned. A skipped definition or
/// undefinition of a token between the angle brackets can change the file.
#[test]
fn wp5296_computed_include_receipts_cover_rescanned_tokens() {
    let dir = scratch::scratch("wp5296-rescanned-include");
    let system = wp5296_system_fixture(dir.as_ref());
    std::fs::copy(system.join("limits-fixture.h"), system.join("safe.h")).unwrap();
    std::fs::write(system.join("evil.h"), format!("#define LIMIT {WP5296_SCOPE}\n")).unwrap();
    let args = ["-isystem", system.to_str().unwrap()];
    for selector in [
        "#define HDR <safe.h>\n#ifdef X\n#define safe evil\n#endif",
        "#define MAKE(x) <x.h>\n#define HDR MAKE(safe)\n#ifdef X\n#define safe evil\n#endif",
        "#define evil safe\n#ifdef X\n#undef evil\n#endif\n#define HDR <evil.h>",
    ] {
        wp5296_switched_header(dir.as_ref(), &args, selector);
    }
}

/// [cpp.include]: safe is defined in the live arm. Omitting that definition
/// selects the literal safe.h, even when LIMIT has no fallback of its own.
fn wp5296_live_operand(in_header: bool, fallback: bool) {
    let dir = scratch::scratch("wp5296-live-operand");
    let system = wp5296_system_fixture(dir.as_ref());
    std::fs::write(system.join("safe.h"), format!("#define LIMIT {WP5296_SCOPE}\n")).unwrap();
    let args = ["-isystem", system.to_str().unwrap()];
    let live = "#ifndef X\n#define safe limits-fixture\n#endif";
    let cfg = format!("#ifndef CFG_H\n#define CFG_H\n{live}\n#endif\n");
    let operand = if in_header {
        std::fs::write(system.join("cfg.h"), &cfg).unwrap();
        "#include <cfg.h>"
    } else {
        live
    };
    let mut source = format!("#define HDR <safe.h>\n{operand}\n#include HDR\n");
    if fallback {
        source.push_str("#if !defined(LIMIT)\n#define LIMIT 0xffffffffffffffffULL\n#endif\n");
    }
    source.push_str(
        "namespace legacy { unsigned long long value() { return LIMIT; } int stay(); }\n",
    );
    for (clang, compat) in
        [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
    {
        wp5296_native_namespaces(clang, dir.as_ref(), &source, &args, &["-DX"]);
        with_front_end(dir.as_ref(), compat, &args, &source, PpRecordScope::Full, |u| {
            let query = |options: &PlacementOptions| {
                external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "LIMIT", options)
            };
            let answer = query(&PlacementOptions::with_a6());
            let mut arms = BTreeSet::new();
            let implicit = |file: &str, chain_id, start: usize| {
                let end = start + "#endif".len();
                WaivedArmTarget::ConditionalArm {
                    file: file.to_owned(),
                    chain_id,
                    arm_index: 1,
                    byte_range: (u32::try_from(start).unwrap(), u32::try_from(end).unwrap()),
                    condition_text: "implicit #else".to_owned(),
                }
            };
            if in_header {
                // The outer header guard and the inner X guard close in
                // reverse order. Chain numbering is local to each file.
                let file = system.join("cfg.h");
                let file = file.to_str().unwrap();
                arms.insert(implicit(file, 1, before(&cfg, "#endif")));
                arms.insert(implicit(file, 0, cfg.rfind("#endif").unwrap()));
            } else {
                arms.insert(implicit(u.sm.file_name(u.main), 0, before(&source, "#endif")));
            }
            if fallback {
                arms.insert(wp5296_fallback_arm(
                    &u,
                    &source,
                    u32::from(!in_header),
                    "#if !defined(LIMIT)",
                ));
            }
            assert_eq!(answer.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat} {source}");
            assert_eq!(
                answer.assumed_observed_arms,
                AssumedObservedArms::Known(arms),
                "{compat} {source}"
            );
            assert_eq!(answer.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);

            let off = query(&PlacementOptions::off());
            let why = if fallback {
                UnknownNeutralityReason::SkippedDefine
            } else {
                UnknownNeutralityReason::NeverEnteredHeader
            };
            assert_eq!(off.verdict, ExternalMacroNeutrality::Unknown(why), "{compat} {source}");
            assert_eq!(off.assumptions, PlacementAssumptions::NONE);
            assert_eq!(off.assumed_observed_arms, AssumedObservedArms::None);
        });
    }
}

#[test]
fn wp5296_live_operand_main() {
    wp5296_live_operand(false, false);
}

#[test]
fn wp5296_live_operand_main_with_fallback() {
    wp5296_live_operand(false, true);
}

#[test]
fn wp5296_live_operand_header() {
    wp5296_live_operand(true, false);
}

#[test]
fn wp5296_live_operand_header_with_fallback() {
    wp5296_live_operand(true, true);
}

/// The unexpanded name can occur only in the written argument, outside
/// all replacement lists. A synthesized spelling is not a closed operand.
#[test]
fn wp5296_checks_written_header_arguments_and_refuses_paste() {
    let dir = scratch::scratch("wp5296-operand-argument");
    let system = wp5296_system_fixture(dir.as_ref());
    std::fs::copy(system.join("limits-fixture.h"), system.join("safe.h")).unwrap();
    std::fs::write(system.join("evil.h"), format!("#define LIMIT {WP5296_SCOPE}\n")).unwrap();
    let args = ["-isystem", system.to_str().unwrap()];
    let src = wp5296_computed_include(
        "#define MAKE(x) <x.h>\n#ifdef X\n#define safe evil\n#endif\n#include MAKE(safe)",
        false,
    );
    let paste = src.replace("<x.h>", "<x ## fe.h>").replace("MAKE(safe)", "MAKE(sa)");
    for (clang, compat) in
        [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
    {
        wp5296_native_namespaces(clang, dir.as_ref(), &src, &args, &["-DX"]);
        with_front_end(dir.as_ref(), compat, &args, &src, PpRecordScope::Full, |u| {
            wp5296_check_header_operand(&u, &src, true, false);
        });
        wp5296_native_namespaces(clang, dir.as_ref(), &paste, &args, &["-DX"]);
        with_front_end(dir.as_ref(), compat, &args, &paste, PpRecordScope::Full, |u| {
            let answer = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "LIMIT",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(
                answer.verdict,
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::NeverEnteredHeader)
            );
            assert_eq!(answer.assumed_observed_arms, AssumedObservedArms::None);
        });
    }
}

/// An unconditionally defined header name and its alias need no arm receipt.
#[test]
fn wp5296_unconditional_computed_include_adds_no_receipt() {
    let dir = scratch::scratch("wp5296-fixed-include");
    let system = wp5296_system_fixture(dir.as_ref());
    let args = ["-isystem", system.to_str().unwrap()];
    for operand in ["#include HDR", "#define INDIRECT HDR\n#include INDIRECT"] {
        let fixed = format!("#define HDR <limits-fixture.h>\n{operand}");
        for fallback in [false, true] {
            let source = wp5296_computed_include(&fixed, fallback);
            for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
                with_front_end(dir.as_ref(), compat, &args, &source, PpRecordScope::Full, |u| {
                    wp5296_check_header_operand(&u, &source, false, fallback);
                });
            }
        }
    }
}

fn wp5296_optional_provider() -> String {
    include_str!("fixtures/wp5296-numeric-fallback.cpp")
        .replace(WP5296_INCLUDE, &format!("#ifdef HAVE_LIMITS\n{WP5296_INCLUDE}\n#endif"))
}

/// [cpp.include]: toggling the provider changes which directive is
/// skipped. Only the literal-only command has no exclusion obligation.
#[test]
fn wp5296_conditional_provider_preserves_exact_receipts() {
    let dir = scratch::scratch("wp5296-optional");
    let system = wp5296_system_fixture(dir.as_ref());
    let src = wp5296_optional_provider();
    let literal = include_str!("fixtures/wp5296-numeric-fallback.cpp").replace(WP5296_INCLUDE, "");
    let enabled = ["-isystem", system.to_str().unwrap(), "-DHAVE_LIMITS"];
    let disabled = ["-isystem", system.to_str().unwrap(), "-UHAVE_LIMITS"];
    for (clang, compat) in
        [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
    {
        let check = format!("{src}\nint check_namespace() {{ return legacy::stay(); }}\n");
        compile_with_clang(clang, dir.as_ref(), &check, &enabled);
        compile_with_clang(clang, dir.as_ref(), &check, &disabled);
        with_front_end(dir.as_ref(), compat, &enabled, &src, PpRecordScope::Full, |u| {
            wp5296_assert_fallback(&u, &src, 1);
        });
        with_front_end(dir.as_ref(), compat, &disabled, &src, PpRecordScope::Full, |u| {
            // The fallback is live, but an unentered header remains.
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "LIMIT"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::NeverEnteredHeader)
            );
            let ev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "LIMIT",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
            assert_eq!(ev.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
            let include = WaivedArmTarget::SkippedInclude {
                file: u.sm.file_name(u.main).to_owned(),
                chain_id: 0,
                arm_index: 0,
                byte_range: wp5296_directive_range(&src, WP5296_INCLUDE),
                include_text: WP5296_INCLUDE.to_owned(),
            };
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::Known([include].into()));
        });
        with_front_end(dir.as_ref(), compat, &disabled, &literal, PpRecordScope::Full, |u| {
            // With the provider removed entirely there is no skipped site.
            for opts in [PlacementOptions::off(), PlacementOptions::with_a6()] {
                let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "LIMIT", &opts);
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
                assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            }
        });
    }
}

fn wp5296_refuse_scope(dir: &std::path::Path, source: &str, args: &[&str], alternate: &[&str]) {
    for (clang, compat) in
        [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
    {
        wp5296_native_namespaces(clang, dir, source, args, alternate);
        with_front_end(dir, compat, args, source, PpRecordScope::Full, |u| {
            let cut = before(source, "int stay();");
            for opts in [
                PlacementOptions::off(),
                PlacementOptions::with_a6(),
                PlacementOptions::with_a5_allowlist([] as [&str; 0])
                    .with_a6_observed_configurations(true),
            ] {
                assert!(u.at_opts(cut, &opts).is_err(), "{compat} {opts:?}\n{source}");
                let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "LIMIT", &opts);
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{compat} {opts:?}\n{source}"
                );
                assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            }
        });
    }
}

/// [lex.phases], [cpp.replace]: an initially literal-looking physical
/// line can continue into a replacement that changes namespace scope.
#[test]
fn wp5296_refuses_scope_fallback_and_line_splices() {
    let dir = scratch::scratch("wp5296-scope-fallback");
    let system = wp5296_system_fixture(dir.as_ref());
    let src = wp5296_optional_provider();
    for splice in ["", "\\\n", "??/\n"] {
        let mut args = vec!["-isystem", system.to_str().unwrap(), "-DHAVE_LIMITS"];
        if splice.starts_with('?') {
            args.push("-trigraphs");
        }
        let body = if splice.is_empty() {
            WP5296_SCOPE.to_owned()
        } else {
            format!("{WP5296_LITERAL}{splice}{}", &WP5296_SCOPE[1..])
        };
        wp5296_refuse_scope(
            dir.as_ref(),
            &src.replace(WP5296_LITERAL, &body),
            &args,
            &["-UHAVE_LIMITS"],
        );
    }
}

/// A second skipped definition or a side effect in the fallback arm
/// cannot be discharged by a receipt for that arm or a skipped include.
#[test]
fn wp5296_refuses_other_definitions_and_include_side_effects() {
    let dir = scratch::scratch("wp5296-other-definitions");
    let system = wp5296_system_fixture(dir.as_ref());
    let args = ["-isystem", system.to_str().unwrap(), "-DHAVE_LIMITS"];
    let src = wp5296_optional_provider();
    let scope = format!("#define LIMIT {WP5296_SCOPE}");
    let header = format!("#ifdef ALT\n{scope}\n#endif\n");
    std::fs::write(dir.join("other.h"), header).unwrap();
    let other = src.replace("#if !defined(LIMIT)", "#include \"other.h\"\n#if !defined(LIMIT)");
    wp5296_refuse_scope(dir.as_ref(), &other, &args, &["-UHAVE_LIMITS", "-DALT"]);
    let after_definition =
        |extra: &str| src.replace(WP5296_LITERAL, &format!("{WP5296_LITERAL}\n{extra}"));
    for undef in ["", "#undef LIMIT\n"] {
        std::fs::write(dir.join("alt.h"), format!("{undef}{scope}\n")).unwrap();
        wp5296_refuse_scope(
            dir.as_ref(),
            &after_definition("#include \"alt.h\""),
            &args,
            &["-UHAVE_LIMITS"],
        );
    }
    let alternative = after_definition(&format!("#elif defined(ALT)\n{scope}"));
    wp5296_refuse_scope(dir.as_ref(), &alternative, &args, &["-DALT"]);
}

/// [cpp.cond], [cpp.replace]: the shipped hosted dispatch and the user's
/// fallback are separate dependencies. The freestanding branch defines
/// `UINT64_MAX` itself via a paste that this proof does not certify.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn wp5296_glibc_uint64_max_keeps_a5_and_resource_arm() {
    let dir = scratch::scratch("wp5296-glibc-uint64-max");
    let source = include_str!("fixtures/wp5296-uint64-max.cpp");
    for (clang, compat) in
        [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
    {
        compile_with_clang(clang, dir.as_ref(), source, &[]);
        with_front_end(dir.as_ref(), compat, &[], source, PpRecordScope::Full, |u| {
            wp5296_a5_a6_placement(&u, source, "UINT64_MAX");
            let guard = wp5296_fallback_arm(&u, source, 0, "#if !defined(UINT64_MAX)");
            let neutrality = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT64_MAX",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(neutrality.verdict, ExternalMacroNeutrality::HeadNeutral);
            assert_eq!(neutrality.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
            let receipts = neutrality.assumed_observed_arms.known().expect("complete A6 receipts");
            let resource_text = include_str!("../../../resource/include/stdint.h");
            let resource =
                u.sm.file_ids()
                    .find(|&id| u.sm.text(id) == resource_text)
                    .expect("shipped stdint.h");
            let else_at =
                wp5296_directive_range(resource_text, "#else\n\n/* C99 7.18.1.1 Exact-width").0;
            assert!(
                receipts.contains(&WaivedArmTarget::ConditionalArm {
                    file: u.sm.file_name(resource).to_owned(),
                    chain_id: 3,
                    arm_index: 1,
                    byte_range: (else_at, else_at + 5),
                    condition_text: "#else".to_owned(),
                }),
                "{compat}: {receipts:?}"
            );
            assert!(receipts.contains(&guard), "{compat}: {receipts:?}");
            assert_eq!(
                receipts
                    .iter()
                    .filter(|arm| matches!(arm, WaivedArmTarget::ConditionalArm { .. }))
                    .count(),
                2
            );
        });
        let freestanding = ["-ffreestanding"];
        compile_with_clang(clang, dir.as_ref(), source, &freestanding);
        with_front_end(dir.as_ref(), compat, &freestanding, source, PpRecordScope::Full, |u| {
            let options = PlacementOptions::with_a6();
            assert!(u.at_opts(before(source, "int stay();"), &options).is_err(), "{compat}");
            let neutrality =
                external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "UINT64_MAX", &options);
            assert_eq!(
                neutrality.verdict,
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::TokenPaste),
                "{compat}"
            );
            assert_eq!(neutrality.assumptions, PlacementAssumptions::NONE);
            assert_eq!(neutrality.assumed_observed_arms, AssumedObservedArms::None);
        });
    }
}

/// [cpp.cond], [cpp.include], [cpp.replace]: only the audited guard and
/// a single numeric definition qualify for the fallback receipts.
#[test]
fn wp5296_integer_fallback_refuses_unproved_alternatives() {
    let dir = scratch::scratch("wp5296-unproved-fallback");
    let system = wp5296_system_fixture(dir.as_ref());
    let args = ["-isystem", system.to_str().unwrap()];
    let positive = include_str!("fixtures/wp5296-numeric-fallback.cpp");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (source, placement_refuses) in [
            (positive.replace("0xffffffffffffffffULL", "1ULL"), true),
            (positive.replace("0xffffffffffffffffULL", "1.0"), true),
            (positive.replace("0xffffffffffffffffULL", "namespace injected {"), true),
            (positive.replace("#endif", "namespace injected {\n#endif"), true),
            (positive.replace("#endif", "#define OTHER 1\n#endif"), true),
            (positive.replace("#endif", "#else\n#endif"), true),
            (positive.replace("#endif", "#elif defined(OTHER)\n#endif"), true),
            (positive.replace("#if !defined(LIMIT)", "#define OTHER 1\n#ifndef OTHER"), false),
            (positive.replace("#if !defined(LIMIT)", "#if 0\n#if !defined(LIMIT)").replace("#endif", "#endif\n#endif"), false),
            (positive.replace("#endif", "#endif\n#if defined(OTHER)\n#define LIMIT 0xffffffffffffffffULL\n#endif"), true),
            (positive.replace("int stay();", "int stay();\n#if defined(OTHER)\n#define LIMIT 0xffffffffffffffffULL\n#endif"), true),
            (positive.replace("#endif", "#include <limits-fixture.h>\n#endif"), true),
            (positive.replace("#endif", "#pragma once\n#endif"), true),
            (positive.replace("!defined(LIMIT)", "defined(OTHER)"), false),
            (positive.replace("int stay();", "#undef LIMIT\nint stay();"), false),
            (positive.replace(
                "#include <limits-fixture.h>",
                "#include <limits-fixture.h>\n#undef LIMIT_SUFFIX\n#define LIMIT_SUFFIX(n) n ## ULL",
            ), false),
        ] {
            with_front_end(dir.as_ref(), compat, &args, &source, PpRecordScope::Full, |u| {
                let cut = source.find("int stay").unwrap();
                if placement_refuses {
                    assert!(u.at_opts(cut, &PlacementOptions::with_a6()).is_err(), "{source}");
                }
                for options in [
                    PlacementOptions::with_a6(),
                    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
                ] {
                    if let Ok(placement) = u.at_opts(cut, &options)
                        && placement.assumed_observed_arms != AssumedObservedArms::None
                    {
                        // The existing combined A5+A6 path can waive a
                        // scope-changing arm only with the explicit A5 assumption.
                        assert_eq!(
                            placement.assumed_external_macros,
                            AssumedExternalMacros::Known(BTreeSet::from(["LIMIT".to_owned()])),
                            "{source}"
                        );
                    }
                    let ev =
                        external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "LIMIT", &options);
                    assert_eq!(
                        ev.verdict,
                        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                        "{compat}\n{source}",
                    );
                    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{source}");
                }
            });
        }
    }
}

#[test]
fn wp5301_entered_header_integer_fallback_receipts() {
    let dir = scratch::scratch("wp5301-integer-fallback-header");
    let header = dir.join("fallback.h");
    let arm = "#if !defined(LIMIT)";
    let positive = "#if !defined(LIMIT)\n#define LIMIT 0xffffffffffffffffULL\n#endif\n";
    let main = "#define SUFFIX(n) n ## UL\n#define LIMIT (SUFFIX(18446744073709551615))\n\
                #include \"fallback.h\"\nnamespace N { auto read() { return LIMIT; } }";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        std::fs::write(&header, positive).unwrap();
        with_front_end(dir.as_ref(), compat, &[], main, PpRecordScope::Full, |u| {
            let row = u.pp.skipped_macros().iter().find(|d| d.name() == Some("LIMIT")).unwrap();
            let (file, _) = u.sm.offset_of(row.hash).unwrap();
            let target = WaivedArmTarget::ConditionalArm {
                file: u.sm.file_name(file).to_owned(),
                chain_id: 0,
                arm_index: 0,
                byte_range: (0, u32::try_from(arm.len()).unwrap()),
                condition_text: arm.to_owned(),
            };
            assert!(row.parent().is_some());
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "LIMIT"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine)
            );
            for options in [
                PlacementOptions::with_a6(),
                PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
            ] {
                let ev =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "LIMIT", &options);
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
                assert_eq!(
                    ev.assumed_observed_arms,
                    AssumedObservedArms::Known(BTreeSet::from([target.clone()]))
                );
            }
        });
        for (body, source) in [
            (positive.replace("0xffffffffffffffffULL", "1.0"), main),
            (positive.replace("0xffffffffffffffffULL", "{"), main),
            (positive.replace("#endif", "namespace alternate {\n#endif"), main),
            (positive.replace("#endif", "#define OTHER 1\n#endif"), main),
            (
                format!("{positive}int prevent_include_guard();\n"),
                "#include \"fallback.h\"\n#include \"fallback.h\"\n",
            ),
        ] {
            std::fs::write(&header, &body).unwrap();
            with_front_end(dir.as_ref(), compat, &[], source, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LIMIT",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{compat}\n{body}\n{source}",
                );
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            });
        }
    }
}

#[test]
fn wp5301_resource_only_integer_fallback_receipt() {
    let dir = scratch::scratch("wp5301-resource-only-integer-fallback");
    let system = dir.join("system");
    std::fs::create_dir(&system).unwrap();
    std::fs::write(system.join("stdint.h"), "#define UINT64_MAX 18446744073709551615UL\n").unwrap();
    let resource = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resource/include");
    let args =
        ["-nostdinc", "-isystem", resource.to_str().unwrap(), "-isystem", system.to_str().unwrap()];
    let hostile = dir.join("hostile");
    std::fs::create_dir(&hostile).unwrap();
    let wrapper = std::fs::read_to_string(resource.join("stdint.h")).unwrap();
    let altered = wrapper.replace("UINT64_C(18446744073709551615)", "namespace injected {");
    assert_ne!(altered, wrapper);
    std::fs::write(hostile.join("stdint.h"), altered).unwrap();
    let mut hostile_args = args;
    hostile_args[2] = hostile.to_str().unwrap();
    let mut freestanding_args = args.to_vec();
    freestanding_args.push("-ffreestanding");
    let main = "#include <stdint.h>\nunsigned long long read() { return UINT64_MAX; }";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &args, main, PpRecordScope::Full, |u| {
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "UINT64_MAX"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine)
            );
            let ev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT64_MAX",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
            let AssumedObservedArms::Known(arms) = ev.assumed_observed_arms else {
                panic!("expected a known arm receipt");
            };
            let arm_targets: Vec<_> = arms
                .iter()
                .filter_map(|arm| match arm {
                    WaivedArmTarget::ConditionalArm { file, condition_text, .. } => {
                        Some((file.as_str(), condition_text.as_str()))
                    }
                    WaivedArmTarget::SkippedInclude { .. } => None,
                })
                .collect();
            let [(wrapper, "#else")] = arm_targets.as_slice() else {
                panic!("expected only the resource header arm: {arm_targets:?}");
            };
            assert!(wrapper.ends_with("/resource/include/stdint.h"), "{wrapper}");
        });
        for args in [hostile_args.as_slice(), freestanding_args.as_slice()] {
            with_front_end(dir.as_ref(), compat, args, main, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "UINT64_MAX",
                    &PlacementOptions::with_a6(),
                );
                assert!(matches!(ev.verdict, ExternalMacroNeutrality::Unknown(_)), "{args:?}");
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{args:?}");
            });
        }
    }
}

/// [cpp.replace], [cpp.rescan]. The meaning of the audited `UINT64_MAX`
/// directive also depends on the replacement for `UINT64_C`.
fn wp5301_resource_helper_twin(options: &PlacementOptions) {
    let dir = scratch::scratch("wp5301-resource-helper");
    let system = dir.join("sys");
    let hostile = dir.join("hostile");
    std::fs::create_dir(&system).unwrap();
    std::fs::create_dir(&hostile).unwrap();
    std::fs::write(system.join("stdint.h"), "#define UINT64_MAX 18446744073709551615UL\n").unwrap();
    let wrapper = include_str!("../../../resource/include/stdint.h");
    let mut altered = wrapper.to_owned();
    let replacement = "#  define UINT64_C(v) 0;}}namespace evil{unsigned long long w(){return 0";
    for line in wrapper.lines().filter(|s| s.starts_with("#  define UINT64_C(v) ")) {
        altered = altered.replace(line, replacement);
    }
    assert_eq!(altered.matches(replacement).count(), 2);
    let maximum = wrapper.lines().find(|s| s.starts_with("# define UINT64_MAX ")).unwrap();
    assert!(altered.lines().any(|line| line == maximum));
    let args =
        ["-nostdinc", "-isystem", hostile.to_str().unwrap(), "-isystem", system.to_str().unwrap()];
    let src = "#include <stdint.h>\nnamespace legacy {\nunsigned long long value() { return UINT64_MAX; }\nint stay();\n}\n";
    // Clang 19 and 22 put stay() in legacy in a hosted TU, and in evil
    // under -ffreestanding with only the helper definitions modified.
    for (text, original) in [(wrapper, true), (altered.as_str(), false)] {
        std::fs::write(hostile.join("stdint.h"), text).unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(&dir, compat, &args, src, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "UINT64_MAX",
                    options,
                );
                if original {
                    assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
                    assert!(
                        matches!(ev.assumed_observed_arms, AssumedObservedArms::Known(ref arms) if arms.len() == 2)
                    );
                } else {
                    assert_eq!(
                        ev.verdict,
                        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                        "{compat} {options:?}: {ev:?}"
                    );
                    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
                }
            });
        }
    }
}

#[test]
fn wp5301_resource_helper_rewrite_refused_under_a6() {
    wp5301_resource_helper_twin(&PlacementOptions::with_a6());
}

#[test]
fn wp5301_resource_helper_rewrite_refused_under_discovery_and_a6() {
    wp5301_resource_helper_twin(
        &PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
    );
}

/// A fallback appearing after the cut must still leave the open name under A5.
#[test]
fn wp5296_fallback_after_cut_keeps_a5() {
    let dir = scratch::scratch("wp5296-fallback-after-cut");
    let system = wp5296_system_fixture(dir.as_ref());
    let args = ["-isystem", system.to_str().unwrap()];
    let positive = include_str!("fixtures/wp5296-numeric-fallback.cpp");
    let guard_start = before(positive, "#if !defined(LIMIT)");
    let guard_end = before(positive, "namespace legacy");
    let guard = &positive[guard_start..guard_end];
    let source =
        positive.replace(guard, "").replace("int stay();\n", &format!("int stay();\n{guard}"));
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &args, &source, PpRecordScope::Full, |u| {
            wp5296_a5_a6_placement(&u, &source, "LIMIT");
        });
    }
}

/// WP-5278: Per-command `external_macro_neutrality` verdicts covering proven
/// absence (`HeadNeutral`), neutral `#define`/`-D`, non-neutral `#define`/`-D`
/// (with `file:line` provenance & reason), macro alias (`Unknown`), token paste
/// (`Unknown`), skipped `#define` (`Unknown`, or `NonNeutral` when also proven),
/// `push_macro`/`pop_macro` (`Unknown`), and never-entered header (`Unknown`,
/// while proven `NonNeutral` still wins) at compat 19 and 22.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5278_per_command_external_macro_neutrality_verdicts() {
    let dir = scratch::scratch("wp5278-neutrality-verdicts");

    // 1. Clean TU (no skipped `#include`s): tests proven absence, clean defs,
    //    non-neutral defs, transitive macro-reference closure (neutral,
    //    non-neutral, cycles, and aliases to unknown referents), pastes,
    //    skipped `#define`s, and push_macro.
    let clean_src = "\
#define NEUTRAL_NUM 4096
#define NEUTRAL_ATTR [[nodiscard]]
#define NEUTRAL_EMPTY
#define BAD_NS namespace hidden {
#define BAD_RBRACE }
#define TARGET_M 1
#define ALIAS_TO_DEF TARGET_M
#define ALIAS_TO_BAD BAD_NS
#define TRANSITIVE_BAD ALIAS_TO_BAD
#define ALIAS_TO_UNDEF SOME_OTHER_MACRO
#define ALIAS_FN(x) SOME_OTHER_FN(x)
#define CYC_A CYC_B
#define CYC_B CYC_A
#define CYC_WITH_BAD_A CYC_WITH_BAD_B
#define CYC_WITH_BAD_B CYC_WITH_BAD_A BAD_NS
#define PASTE_M(a, b) a##b
#define ALIAS_TO_PASTE(a, b) PASTE_M(a, b)
#ifdef ALT
#define SKIPPED_ONLY 1
#define SKIPPED_AND_BAD 1
#else
#define SKIPPED_AND_BAD extern \"C\" {
#endif
#define ALIAS_TO_SKIPPED SKIPPED_ONLY
#define ALIAS_TO_SKIPPED_AND_BAD SKIPPED_AND_BAD
#pragma push_macro(\"PUSHED_M\")
#pragma pop_macro(\"PUSHED_M\")
int ok = NEUTRAL_NUM;
";
    let flags = &[
        "-std=c++17",
        "-UALT",
        "-DCMD_OK=123",
        "-DCMD_BAD=extern \"C\" {",
        "-DCMD_BAD_THEN_UNDEF=namespace z {",
        "-UCMD_BAD_THEN_UNDEF",
    ];
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, flags, clean_src, PpRecordScope::Full, |u| {
            // Proven absence -> HeadNeutral.
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "TOTALLY_ABSENT_MACRO"),
                ExternalMacroNeutrality::HeadNeutral,
                "{compat} proven absence must be HeadNeutral"
            );
            // Clean head-neutral `#define`s, `-D`, and alias to neutral macro -> HeadNeutral.
            for name in [
                "NEUTRAL_NUM",
                "NEUTRAL_ATTR",
                "NEUTRAL_EMPTY",
                "CMD_OK",
                "TARGET_M",
                "ALIAS_TO_DEF",
            ] {
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, name),
                    ExternalMacroNeutrality::HeadNeutral,
                    "{compat} `{name}` must be HeadNeutral"
                );
            }
            // Non-neutral in-TU `#define`s with exact file:line & reason.
            let bad_ns_prov = match external_macro_neutrality(u.ast, u.sm, u.pp, "BAD_NS") {
                ExternalMacroNeutrality::NonNeutral(p) => {
                    assert!(
                        std::path::Path::new(&p.file)
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("cpp")),
                        "{compat} BAD_NS file: {}",
                        p.file
                    );
                    assert_eq!(p.line, 4, "{compat} BAD_NS line");
                    assert_eq!(p.reason, NonNeutralMacroReason::ScopeKeyword);
                    p
                }
                other => panic!("{compat} expected NonNeutral for BAD_NS, got {other:?}"),
            };
            // Transitive aliases (including through a cycle with a non-neutral branch)
            // close to `NonNeutral` with the underlying referent's exact provenance.
            for alias_bad in ["ALIAS_TO_BAD", "TRANSITIVE_BAD", "CYC_WITH_BAD_A", "CYC_WITH_BAD_B"]
            {
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, alias_bad),
                    ExternalMacroNeutrality::NonNeutral(bad_ns_prov.clone()),
                    "{compat} `{alias_bad}` must close transitively to BAD_NS provenance"
                );
            }
            match external_macro_neutrality(u.ast, u.sm, u.pp, "BAD_RBRACE") {
                ExternalMacroNeutrality::NonNeutral(p) => {
                    assert_eq!(p.line, 5, "{compat} BAD_RBRACE line");
                    assert_eq!(p.reason, NonNeutralMacroReason::UnbalancedBracesOrRuleB);
                }
                other => panic!("{compat} expected NonNeutral for BAD_RBRACE, got {other:?}"),
            }
            // Non-neutral `-D` (including one subsequently `-U`'d).
            for cmd_bad in ["CMD_BAD", "CMD_BAD_THEN_UNDEF"] {
                match external_macro_neutrality(u.ast, u.sm, u.pp, cmd_bad) {
                    ExternalMacroNeutrality::NonNeutral(p) => {
                        assert_eq!(p.file, "<command line>", "{compat} {cmd_bad} file");
                        assert_eq!(p.reason, NonNeutralMacroReason::ScopeKeyword);
                    }
                    other => panic!("{compat} expected NonNeutral for {cmd_bad}, got {other:?}"),
                }
            }
            // Unclosable aliases (undefined target, cycle, skipped referent)
            // stay `Unknown(MacroAlias)`.
            for alias in ["ALIAS_TO_UNDEF", "ALIAS_FN", "CYC_A", "CYC_B", "ALIAS_TO_SKIPPED"] {
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, alias),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias),
                    "{compat} `{alias}` must be Unknown(MacroAlias)"
                );
            }
            for name in ["PASTE_M", "ALIAS_TO_PASTE"] {
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, name),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::TokenPaste)
                );
            }
            // Skipped `#define` only -> Unknown(SkippedDefine).
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "SKIPPED_ONLY"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine)
            );
            // Skipped `#define` + live non-neutral `#define` -> NonNeutral wins,
            // and aliases to it close transitively to the same provenance.
            let skipped_bad_prov =
                match external_macro_neutrality(u.ast, u.sm, u.pp, "SKIPPED_AND_BAD") {
                    ExternalMacroNeutrality::NonNeutral(p) => {
                        assert_eq!(p.line, 22);
                        assert_eq!(p.reason, NonNeutralMacroReason::ScopeKeyword);
                        p
                    }
                    other => {
                        panic!("{compat} expected NonNeutral for SKIPPED_AND_BAD, got {other:?}")
                    }
                };
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "ALIAS_TO_SKIPPED_AND_BAD"),
                ExternalMacroNeutrality::NonNeutral(skipped_bad_prov)
            );
            // `push_macro`/`pop_macro` -> Unknown(PushPopMacro).
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "PUSHED_M"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::PushPopMacro)
            );
            // Bulk query `non_neutral_external_macros` agrees with per-name closure.
            let all_nn = non_neutral_external_macros(u.ast, u.sm, u.pp);
            for expected_nn in [
                "BAD_NS",
                "BAD_RBRACE",
                "CMD_BAD",
                "CMD_BAD_THEN_UNDEF",
                "SKIPPED_AND_BAD",
                "ALIAS_TO_BAD",
                "TRANSITIVE_BAD",
                "ALIAS_TO_SKIPPED_AND_BAD",
                "CYC_WITH_BAD_A",
                "CYC_WITH_BAD_B",
            ] {
                assert!(all_nn.contains_key(expected_nn), "{compat} missing `{expected_nn}`");
            }
            for not_nn in ["ALIAS_TO_DEF", "CYC_A", "CYC_B", "ALIAS_TO_PASTE", "ALIAS_TO_SKIPPED"] {
                assert!(!all_nn.contains_key(not_nn), "{compat} unexpected `{not_nn}`");
            }
        });
    }

    // 2. Skipped-arm `#include`s and false `#if __has_include(...)` misses
    //    (WP-5282):
    //    - A6 OFF (`external_macro_neutrality` / `PlacementOptions::off()`):
    //      returns `Unknown(NeverEnteredHeader)` for absent/neutral names,
    //      with empty assumptions and `AssumedObservedArms::None`.
    //    - A6 ON (`external_macro_neutrality_with_options(..., &with_a6())`):
    //      returns `HeadNeutral` with `A6_OBSERVED_CONFIGURATIONS` and EVERY
    //      waived skipped `#include` site listed as `WaivedArmTarget::SkippedInclude`.
    //    - Proven `NonNeutral` still reports `NonNeutral` with NO A6 tag, and
    //      `Structure` scope stays `Unknown(IncompleteRecord)` under both.
    std::fs::write(dir.join("never_entered.h"), "#define HIDDEN_BAD namespace h {\n").unwrap();
    let a6_off = PlacementOptions::off();
    let a6_on = PlacementOptions::with_a6();
    let skipped_cases: &[(&str, &str, &[&str])] = &[
        (
            "literal_skipped_include",
            "#define OK_M 1\n#define BAD_M namespace q {\n#ifdef ALT\n#include \"never_entered.h\"\n#endif\nint x = OK_M;\n",
            &["#include \"never_entered.h\""],
        ),
        (
            "macro_form_skipped_include",
            "#define OK_M 1\n#define BAD_M namespace q {\n#ifdef ALT\n#include NEVER_HDR_MACRO\n#endif\nint x = OK_M;\n",
            &["#include NEVER_HDR_MACRO"],
        ),
        (
            "has_include_miss",
            "#define OK_M 1\n#define BAD_M namespace q {\n#if __has_include(\"no_such_hdr.h\")\n#include \"no_such_hdr.h\"\n#endif\nint x = OK_M;\n",
            &["#include \"no_such_hdr.h\""],
        ),
        (
            "both_skipped_arm_and_has_include_miss",
            "#define OK_M 1\n#define BAD_M namespace q {\n#ifdef ALT\n#include \"never_entered.h\"\n#endif\n#if __has_include(\"no_such_hdr.h\")\n#include \"no_such_hdr.h\"\n#endif\nint x = OK_M;\n",
            &["#include \"never_entered.h\"", "#include \"no_such_hdr.h\""],
        ),
    ];
    for &(label, src, expected_incs) in skipped_cases {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", "-UALT"],
                src,
                PpRecordScope::Full,
                |u| {
                    for query in ["ABSENT_M", "OK_M", "HIDDEN_BAD"] {
                        // A6 OFF: Unknown(NeverEnteredHeader).
                        assert_eq!(
                            external_macro_neutrality(u.ast, u.sm, u.pp, query),
                            ExternalMacroNeutrality::Unknown(
                                UnknownNeutralityReason::NeverEnteredHeader
                            ),
                            "{label} {compat} A6 OFF `{query}` must be Unknown(NeverEnteredHeader)"
                        );
                        let off_ev = external_macro_neutrality_with_options(
                            u.ast, u.sm, u.pp, query, &a6_off,
                        );
                        assert_eq!(
                            off_ev.verdict,
                            ExternalMacroNeutrality::Unknown(
                                UnknownNeutralityReason::NeverEnteredHeader
                            ),
                            "{label} {compat} A6 OFF with_options `{query}`"
                        );
                        assert_eq!(off_ev.assumptions, PlacementAssumptions::NONE);
                        assert_eq!(off_ev.assumed_observed_arms, AssumedObservedArms::None);

                        // A6 ON: HeadNeutral + A6 tag + exact SkippedInclude site(s).
                        let on_ev = external_macro_neutrality_with_options(
                            u.ast, u.sm, u.pp, query, &a6_on,
                        );
                        assert_eq!(
                            on_ev.verdict,
                            ExternalMacroNeutrality::HeadNeutral,
                            "{label} {compat} A6 ON `{query}` must be HeadNeutral"
                        );
                        assert_eq!(
                            on_ev.assumptions,
                            PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                            "{label} {compat} A6 ON `{query}` must carry A6 tag"
                        );
                        let waived = on_ev
                            .assumed_observed_arms
                            .known()
                            .expect("A6 ON must list known SkippedInclude site(s)");
                        assert_eq!(
                            waived.len(),
                            expected_incs.len(),
                            "{label} {compat} `{query}` waived sites: {waived:?}"
                        );
                        for (idx, &inc_txt) in expected_incs.iter().enumerate() {
                            let expected_lo = u32::try_from(src.find(inc_txt).unwrap()).unwrap();
                            let expected_hi = expected_lo + u32::try_from(inc_txt.len()).unwrap();
                            let expected_cid = u32::try_from(idx).unwrap();
                            assert!(
                                waived.iter().any(|t| matches!(
                                    t,
                                    WaivedArmTarget::SkippedInclude {
                                        file,
                                        chain_id,
                                        arm_index: 0,
                                        byte_range,
                                        include_text,
                                    } if file.ends_with("unit.cpp")
                                        && *chain_id == expected_cid
                                        && *byte_range == (expected_lo, expected_hi)
                                        && include_text == inc_txt
                                )),
                                "{label} {compat} `{query}` missing SkippedInclude `{inc_txt}` in {waived:?}"
                            );
                        }
                    }

                    // Proven NonNeutral wins under both A6 OFF and A6 ON, with NO A6 tag.
                    for opts in [&a6_off, &a6_on] {
                        let ev = external_macro_neutrality_with_options(
                            u.ast, u.sm, u.pp, "BAD_M", opts,
                        );
                        match ev.verdict {
                            ExternalMacroNeutrality::NonNeutral(p) => {
                                assert_eq!(p.line, 2);
                                assert_eq!(p.reason, NonNeutralMacroReason::ScopeKeyword);
                            }
                            other => {
                                panic!(
                                    "{label} {compat} BAD_M must still be NonNeutral, got {other:?}"
                                )
                            }
                        }
                        assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
                        assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
                    }
                },
            );
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", "-UALT"],
                src,
                PpRecordScope::Structure,
                |u| {
                    for opts in [&a6_off, &a6_on] {
                        let ev = external_macro_neutrality_with_options(
                            u.ast, u.sm, u.pp, "ABSENT_M", opts,
                        );
                        assert_eq!(
                            ev.verdict,
                            ExternalMacroNeutrality::Unknown(
                                UnknownNeutralityReason::IncompleteRecord
                            ),
                            "{label} {compat} Structure scope must stay Unknown(IncompleteRecord)"
                        );
                        assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
                        assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
                    }
                },
            );
        }
    }

    // 3. Clean TU with A6 ON: no skipped includes -> NO A6 tag emitted (biconditional sync).
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            "#define OK_M 1\nint x = OK_M;\n",
            PpRecordScope::Full,
            |u| {
                let ev =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "ABSENT_M", &a6_on);
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
                assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            },
        );
    }

    // 4. Unidentifiable skipped include site (`<stdin>`) with A6 ON ->
    //    `HeadNeutral` + `A6_OBSERVED_CONFIGURATIONS` + `AssumedObservedArms::Unknown`.
    {
        let stdin_src =
            "#define OK_M 1\n#ifdef ALT\n#include \"never_entered.h\"\n#endif\nint x = OK_M;\n";
        let sm = SourceManager::new();
        let symbols = Arc::new(Interner::new());
        let file = sm.add_virtual("<stdin>", stdin_src.to_owned()).unwrap();
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions { std: Std::Cxx17, decl_extents: true, ..Default::default() };
        let mut po = PpOptions::new(Std::Cxx17);
        po.pp_record = true;
        po.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &engine, &symbols, po);
        pp.set_include_resolver(Box::new(MemoryResolver::new()));
        pp.enter_main_file(file);
        let (tu, pp) = kiln_parse::parse_preprocessed(
            pp,
            Arc::clone(&symbols),
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0, "{:?}", sink.take());
        let rec = pp.record().expect("record enabled");
        assert_eq!(
            external_macro_neutrality(&tu.ast, &sm, rec, "ABSENT_M"),
            ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::NeverEnteredHeader)
        );
        let on_ev = external_macro_neutrality_with_options(&tu.ast, &sm, rec, "ABSENT_M", &a6_on);
        assert_eq!(on_ev.verdict, ExternalMacroNeutrality::HeadNeutral);
        assert_eq!(on_ev.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
        assert_eq!(on_ev.assumed_observed_arms, AssumedObservedArms::Unknown);
    }
}

/// WP-5278: Completeness & adversarial attacks on Part (1) assumed-name tracking
/// and allowlist enforcement (alias macro, token paste, function-like scope
/// macro, skipped-arm redefinition, `#undef`/redefine chain, header-order
/// permutation, and active non-neutral `-D` even when allowlisted).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5278_a5_completeness_and_adversarial_attacks() {
    let dir = scratch::scratch("wp5278-adversarial-completeness");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    let discover = PlacementOptions::with_a5_discover_all();

    // 1. Alias macros & `#undef`/redefine chains on open macros:
    //    `DiscoverAll` MUST return `AssumedExternalMacros::Unknown` (NEVER a
    //    partial set), and ANY allowlist (even listing every macro name!) MUST
    //    REFUSE fail-closed.
    let unknown_cases: &[(&str, &str, &[&str])] = &[
        (
            "alias_to_open_macro",
            "#ifndef EXT_OPEN\n#define EXT_OPEN 1\n#endif\n#define ALIAS EXT_OPEN\nint x = ALIAS;\nnamespace legacy { int move(); int stay(); }\n",
            &["EXT_OPEN", "ALIAS"],
        ),
        (
            "open_macro_defined_as_alias",
            "#ifndef OPEN_ALIAS\n#define OPEN_ALIAS SOME_OTHER\n#endif\nint SOME_OTHER = 1;\nint x = OPEN_ALIAS;\nnamespace legacy { int move(); int stay(); }\n",
            &["OPEN_ALIAS", "SOME_OTHER"],
        ),
        (
            "open_macro_undef_redefine_chain",
            "#ifndef REDEF_M\n#define REDEF_M 1\n#endif\n#undef REDEF_M\n#define REDEF_M 2\nint x = REDEF_M;\nnamespace legacy { int move(); int stay(); }\n",
            &["REDEF_M"],
        ),
    ];
    for &(label, src, names) in unknown_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-std=c++17"]);
        }
        let allow_all = PlacementOptions::with_a5_allowlist(names.iter().copied());
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
                let at_stay = before(src, "int stay();");
                assert!(u.at(at_stay).is_err(), "{label} {compat} A5-OFF must refuse");
                let ev = u
                    .at_opts(at_stay, &discover)
                    .unwrap_or_else(|e| panic!("{label} {compat} discover: {e:?}"));
                assert!(ev.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
                assert_eq!(
                    ev.assumed_external_macros,
                    AssumedExternalMacros::Unknown,
                    "{label} {compat} must return Unknown, never a partial set"
                );
                assert!(
                    u.at_opts(at_stay, &allow_all).is_err(),
                    "{label} {compat} allowlist must fail closed on Unknown"
                );
            });
        }
    }

    // 2. Hard refusals (MUST REFUSE under Off, Allowlist, AND DiscoverAll!):
    //    token paste, function-like scope macro, open macro called with scope
    //    keyword arg, skipped non-neutral `#define` later redefined, and active
    //    non-neutral `-D` even when allowlisted.
    let refuse_cases: &[(&str, &str, &[&str], &[&str])] = &[
        (
            "open_token_paste",
            "#ifndef PASTE_OPEN\n#define PASTE_OPEN(a, b) a##b\n#endif\nint xy = 1;\nint z = PASTE_OPEN(x, y);\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17"],
            &["PASTE_OPEN"],
        ),
        (
            "open_func_macro_scope_tokens",
            "#ifndef OPEN_FN\n#define OPEN_FN(x) namespace x {\n#endif\nOPEN_FN(q)\nvoid g();\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-DOPEN_FN(x)="],
            &["OPEN_FN"],
        ),
        (
            "open_macro_scope_kw_arg",
            "#ifdef OPEN_CALL\n#endif\nOPEN_CALL(extern \"C\")\nvoid g();\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-DOPEN_CALL(x)="],
            &["OPEN_CALL"],
        ),
        (
            "skipped_non_neutral_then_redefined",
            "#ifdef ALT\n#define SNEAKY namespace h {\n#else\n#define SNEAKY 1\n#endif\nint x = SNEAKY;\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-UALT"],
            &["ALT", "SNEAKY"],
        ),
        (
            "active_non_neutral_cmdline_allowlisted",
            "#ifndef ATTR\n#define ATTR\n#endif\nATTR\nnamespace legacy { int move(); int stay(); }\n",
            &["-std=c++17", "-DATTR=inline"],
            &["ATTR"],
        ),
        (
            "active_non_neutral_namespace_cmdline_allowlisted",
            "#ifndef ATTR\n#define ATTR\n#endif\nATTR\nnamespace legacy { int move(); int stay(); }\n#ifdef ATTR_CLOSE\n}\n#endif\n",
            &["-std=c++17", "-DATTR=namespace q {", "-DATTR_CLOSE"],
            &["ATTR", "ATTR_CLOSE"],
        ),
    ];
    for &(label, src, flags, allow_names) in refuse_cases {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, flags);
        }
        let allow = PlacementOptions::with_a5_allowlist(allow_names.iter().copied());
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, flags, src, PpRecordScope::Full, |u| {
                let at_stay = before(src, "int stay();");
                assert!(u.at(at_stay).is_err(), "{label} {compat} A5-OFF must refuse");
                assert!(
                    u.at_opts(at_stay, &allow).is_err(),
                    "{label} {compat} allowlist must refuse"
                );
                assert!(
                    u.at_opts(at_stay, &discover).is_err(),
                    "{label} {compat} discover must refuse"
                );
            });
        }
    }

    // 3. Header-order permutation: both include orders discover the exact same
    //    complete set, exact allowlist passes both, dropping any name refuses both.
    std::fs::write(
        dir.join("ord_a.h"),
        "#ifndef ORD_A_H\n#define ORD_A_H\n#ifndef EXT_A\n#define EXT_A 10\n#endif\nint va = EXT_A;\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("ord_b.h"),
        "#ifndef ORD_B_H\n#define ORD_B_H\n#ifndef EXT_B\n#define EXT_B 20\n#endif\nint vb = EXT_B;\n#endif\n",
    )
    .unwrap();
    let expected_ab: BTreeSet<String> =
        ["EXT_A".to_owned(), "EXT_B".to_owned()].into_iter().collect();
    let allow_ab = PlacementOptions::with_a5_allowlist(["EXT_A", "EXT_B"]);
    let allow_first = PlacementOptions::with_a5_allowlist(["EXT_A"]);
    let allow_second = PlacementOptions::with_a5_allowlist(["EXT_B"]);
    for (label, src) in [
        (
            "a_then_b",
            "#include \"ord_a.h\"\n#include \"ord_b.h\"\nnamespace legacy { int move(); int stay(); }\n",
        ),
        (
            "b_then_a",
            "#include \"ord_b.h\"\n#include \"ord_a.h\"\nnamespace legacy { int move(); int stay(); }\n",
        ),
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &["-std=c++17"]);
        }
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
                let at_stay = before(src, "int stay();");
                let ev_disc = u.at_opts(at_stay, &discover).unwrap();
                assert_eq!(
                    ev_disc.assumed_external_macros,
                    AssumedExternalMacros::Known(expected_ab.clone()),
                    "{label} {compat} order-invariant assumed set"
                );
                assert_eq!(u.at_opts(at_stay, &allow_ab).unwrap(), ev_disc);
                assert!(u.at_opts(at_stay, &allow_first).is_err());
                assert!(u.at_opts(at_stay, &allow_second).is_err());
            });
        }
    }
}

/// The skipped declaration creates one hazard. Each policy alone can
/// discharge it, so equality in combined mode exercises proof selection.
#[test]
fn wp5301_replay_uses_the_same_proof_for_a_dual_route_hazard() {
    let dir = scratch::scratch("wp5301-dual-route");
    let src =
        "#ifdef EXT\n#endif\n#if defined(ALT)\nint v = EXT;\n#endif\nnamespace N { int stay(); }";
    let cut = before(src, "int stay");
    let a5 = PlacementOptions::with_a5_discover_all();
    let both = a5.clone().with_a6_observed_configurations(true);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
            assert!(matches!(
                u.at_opts(cut, &PlacementOptions::off()),
                Err(R::ConditionalArmChangesScope { .. })
            ));
            let named = u.at_opts(cut, &a5).unwrap();
            assert_eq!(
                named.assumed_external_macros,
                AssumedExternalMacros::Known(["EXT".to_owned()].into())
            );
            assert_eq!(named.assumed_observed_arms, AssumedObservedArms::None);
            let observed = u.at_opts(cut, &PlacementOptions::with_a6()).unwrap();
            assert_eq!(observed.assumed_external_macros, AssumedExternalMacros::None);
            assert_eq!(
                observed.assumed_observed_arms,
                AssumedObservedArms::Known(
                    [wp5296_fallback_arm(&u, src, 1, "#if defined(ALT)")].into()
                )
            );
            let found = u.at_opts(cut, &both).unwrap();
            let replay = PlacementOptions::with_a5_allowlist(
                named.assumed_external_macros.known().unwrap().iter().cloned(),
            )
            .with_a6_observed_configurations(true);
            assert_eq!(u.at_opts(cut, &replay), Ok(found.clone()), "{compat}");
            assert_eq!(found, named, "{compat}");
        });
    }
}

/// [cpp.cond], [dcl.inline], [dcl.attr.grammar], [class.access.spec], [class.dtor].
#[test]
fn wp5303_feature_test_attributes_preserve_function_scope() {
    let dir = scratch::scratch("wp5303-attribute-chain");
    let source = "\
#if __has_attribute(always_inline)
#define ATTR inline __attribute__((always_inline))
#elif defined(_MSC_VER)
#define ATTR __forceinline
#else
#define ATTR inline
#endif
struct C { ATTR void f() {} };
int cut;
";
    let cpp = source
        .replace("__has_attribute(always_inline)", "__has_cpp_attribute(nodiscard)")
        .replace("inline __attribute__((always_inline))", "[[nodiscard]] inline")
        .replace("void f() {}", "int f() { return 1; }");
    let feature = source.replace("__has_attribute(always_inline)", "__has_feature(cxx_rtti)");
    let extension = feature.replace("__has_feature", "__has_extension");
    let destructor = "\
#if __has_cpp_attribute(gnu::always_inline)
#define ATTR [[gnu::always_inline]] inline
#else
#define ATTR __declspec(noinline) inline
#endif
struct S { protected: ATTR ~S() {} };
int cut;
";
    let public = destructor.replace("protected:", "public:");
    let private = destructor.replace("protected:", "private:");
    let combined = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for src in [source, &cpp, &feature, &extension, destructor, &public, &private] {
            with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
                let cut = src.find("int cut").unwrap();
                for options in [&PlacementOptions::off(), &combined] {
                    let ev = u
                        .at_opts(cut, options)
                        .unwrap_or_else(|e| panic!("{compat} {src} {options:?} {e:?}"));
                    assert!(ev.assumptions.contains(PlacementAssumptions::R2_HEAD_NEUTRAL_MACRO));
                }
            });
        }
    }
}

/// A system fallback can erase a GNU attribute. It cannot introduce a
/// scope token in its place ([cpp.replace], [namespace.def]).
#[test]
fn wp5303_system_attribute_eraser_must_be_empty() {
    let dir = scratch::scratch("wp5303-system-attribute");
    let system = dir.join("system");
    std::fs::create_dir_all(&system).unwrap();
    let args = ["-isystem", system.to_str().unwrap()];
    let src = "\
#include <platform.h>
#if __has_attribute(always_inline)
#define ATTR inline __attribute__((always_inline))
#else
#define ATTR inline
#endif
ATTR void f() {}
int cut;
";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for replacement in ["", "namespace moved {"] {
            std::fs::write(
                system.join("platform.h"),
                format!("#if 0\n#define __attribute__(x) {replacement}\n#endif\n"),
            )
            .unwrap();
            with_front_end(dir.as_ref(), compat, &args, src, PpRecordScope::Full, |u| {
                let verdict = u.at(src.find("int cut").unwrap());
                assert_eq!(
                    verdict.is_ok(),
                    replacement.is_empty(),
                    "{compat} {replacement:?} {verdict:?}"
                );
            });
        }
    }
}

/// [cpp.cond], [cpp.replace], [cpp.pragma]: the proof needs a closed
/// definition history, even when the visible alternatives look harmless.
#[test]
fn wp5303_specifier_rejects_open_or_unstable_definitions() {
    let dir = scratch::scratch("wp5303-specifier-history");
    let system = dir.join("system");
    std::fs::create_dir_all(&system).unwrap();
    std::fs::write(system.join("platform.h"), "#if 0\n#define ATTR inline\n#endif\n").unwrap();
    let chain = "\
#if __has_attribute(always_inline)
#define ATTR inline __attribute__((always_inline))
#else
#define ATTR inline
#endif
";
    let use_site = "ATTR void f() {}\nint cut;\n";
    let guarded = format!("#ifndef ATTR\n{chain}#endif\n{use_site}");
    let ordinary = format!("{chain}{use_site}");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let refuse = |label: &str, src: &str, args: &[&str]| {
            with_front_end(dir.as_ref(), compat, args, src, PpRecordScope::Full, |u| {
                let verdict = u.at(before(src, "int cut"));
                assert!(
                    matches!(verdict, Err(R::ConditionalArmChangesScope { .. })),
                    "{label} {compat} {verdict:?}"
                );
            });
        };
        refuse("open", &guarded, &[]);
        refuse("command_line", &guarded, &["-DATTR=inline"]);
        // Here the only definition of the specifier is in a skipped arm.
        refuse(
            "no_live_definition",
            "#if __has_feature(never_available)\n#define static inline\n#endif\nstatic void f() {}\nint cut;\n",
            &[],
        );
        // With an external definition the same cut can fall inside a namespace.
        refuse("namespace", &format!("{guarded}}}\n"), &["-DATTR=namespace moved {"]);
        refuse(
            "platform",
            &format!("{ordinary}#include <platform.h>\n"),
            &["-isystem", system.to_str().unwrap()],
        );
        // Keep state changes after the cut to isolate their effect on ATTR.
        for (label, suffix) in [
            ("skipped_undef", "#if 0\n#undef ATTR\n#endif\n"),
            ("redefine", "#undef ATTR\n#define ATTR inline\n"),
            ("conflict", "#define ATTR inline\n"),
            ("stack", "#pragma push_macro(\"ATTR\")\n#pragma pop_macro(\"ATTR\")\n"),
            // A bare stack-operation token taints the whole macro table.
            ("untracked_stack", "int push_macro;\n"),
        ] {
            refuse(label, &format!("{ordinary}{suffix}"), &[]);
        }
    }
}

/// An inline namespace changes lookup even with balanced braces ([namespace.def]).
#[test]
fn wp5303_feature_test_attributes_refuse_unsafe_twins() {
    let dir = scratch::scratch("wp5303-unsafe-attributes");
    let source = "\
#if __has_attribute(always_inline)
#define ATTR inline __attribute__((always_inline))
#elif defined(_MSC_VER)
#define ATTR __forceinline
#else
#define ATTR inline
#endif
ATTR void f() {}
int cut;
";
    let namespace = source
        .replace("inline __attribute__((always_inline))", "inline")
        .replace("ATTR void f() {}", "ATTR namespace N { int member; }")
        .replace("__forceinline", "");
    let mut cases = vec![
        (
            "indirect",
            format!("#define OPEN namespace moved {{\n{}", source.replace("__forceinline", "OPEN")),
        ),
        ("skipped_defined", format!("#if 0\n#define CHK defined(always_inline)\n#endif\n{source}")),
        ("skipped", format!("#if 0\n#define always_inline namespace moved {{\n#endif\n{source}")),
        ("inline_namespace", namespace.clone()),
        (
            "namespace_alias",
            format!("#define NS namespace\n{}", namespace.replace("ATTR namespace", "ATTR NS")),
        ),
    ];
    for replacement in
        ["{", "}", "namespace moved {", "extern \"C\" {", "int other;", "in ## line", "# arg"]
    {
        cases.push((replacement, source.replace("__forceinline", replacement)));
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        // An unguarded definition has no conditional chain to cite.
        let wrapped = format!("#define CHK defined(always_inline)\n#if CHK\n#endif\n{source}");
        with_front_end(dir.as_ref(), compat, &[], &wrapped, PpRecordScope::Full, |u| {
            let cut = wrapped.find("int cut").unwrap();
            let combined =
                PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
            assert_eq!(u.at(cut), Err(R::UnknownText));
            assert_eq!(u.at_opts(cut, &combined), Err(R::UnknownText));
        });
        for (label, src) in &cases {
            with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
                let verdict = u.at(src.find("int cut").unwrap());
                assert!(
                    matches!(verdict, Err(R::ConditionalArmChangesScope { .. })),
                    "{label} {compat} {verdict:?}"
                );
            });
        }
    }
}

fn wp5306_query(
    dir: &std::path::Path,
    compat: &str,
    std: &str,
    prefix: &str,
) -> kiln_driver::ExternalMacroNeutralityEvidence {
    let chain = "\
#ifndef __has_builtin
#define __has_builtin(x) 0
#endif
#if __has_builtin(__builtin_unreachable) || defined(__GNUC__)
#define TERMINAL __builtin_unreachable()
#elif defined(_MSC_VER)
#define TERMINAL __assume(false)
#endif
";
    let path = dir.join(if std.contains("++") { "unit.cpp" } else { "unit.c" });
    std::fs::write(&path, format!("{prefix}\n{chain}")).unwrap();
    let mut opts = kiln_driver::front_end::FrontEndOptions::default();
    opts.decl_extents = true;
    opts.pp_record_resolve_skipped = true;
    let args = vec![
        format!("-std={std}"),
        compat.into(),
        "-fsyntax-only".into(),
        path.to_str().unwrap().to_owned(),
    ];
    let result = kiln_driver::front_end::run_front_end("kiln", &args, opts, |fe| {
        fe.external_macro_neutrality_with_options("TERMINAL", &PlacementOptions::with_a6())
    })
    .unwrap();
    assert_eq!(result.errors + result.driver_errors, 0, "{prefix} {std} {compat}");
    result.value.unwrap()
}

/// In C++ and C23 both stdbool definitions are inactive. Each still
/// contributes the exact arm which excluded it ([cpp.cond], [lex.bool]).
#[test]
fn wp5306_keyword_false_keeps_skipped_only_receipts() {
    let dir = scratch::scratch("wp5306-keyword");
    let header = include_str!("../../../resource/include/stdbool.h");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (std, include) in [("c++17", "#include <cstdbool>"), ("c23", "#include <stdbool.h>")] {
            let ev = wp5306_query(&dir, compat, std, include);
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{std} {compat}");
            let arms = ev.assumed_observed_arms.known().unwrap();
            for (arm, condition) in [
                (1, "#elif !defined(__cplusplus)"),
                (2, "#elif defined(__GNUC__) && !defined(__STRICT_ANSI__)"),
            ] {
                assert!(arms.iter().any(|a| matches!(a, WaivedArmTarget::ConditionalArm {
                    file, arm_index, condition_text, byte_range, ..
                } if file.ends_with("/stdbool.h") && *arm_index == arm && condition_text == condition
                    && *byte_range == wp5296_directive_range(header, condition))), "{std} {compat} {condition} {arms:?}");
            }
            assert!(arms.iter().any(|a| matches!(a, WaivedArmTarget::ConditionalArm {
                condition_text, .. } if condition_text == "#elif defined(_MSC_VER)")));
            for value in ["0", "1", "false"] {
                let src = format!("#if 0\n#define false {value}\n#endif");
                let ev = wp5306_query(&dir, compat, std, &src);
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{std} {compat} {value}"
                );
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), 2);
                assert!(arms.iter().any(|a| matches!(a, WaivedArmTarget::ConditionalArm {
                    condition_text, byte_range, .. } if condition_text == "#if 0" && *byte_range == (0, 5))));
            }
            for prefix in [
                "#define false replacement",
                "#define false false",
                "#if 0\n#define false namespace injected {\n#endif",
                "#if 0\n#define false ALIAS\n#endif",
            ] {
                let ev = wp5306_query(&dir, compat, std, prefix);
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias),
                    "{std} {compat} {prefix}"
                );
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            }
        }
    }
}

/// A C11 stdbool macro is rescanned in the skipped compiler alternative.
/// Keep its own skipped definition in the receipt ([cpp.rescan], [cpp.cond]).
#[test]
fn wp5306_c_boolean_in_an_assume_argument() {
    let dir = scratch::scratch("wp5306-c-bool");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let check = |prefix: &str| wp5306_query(&dir, compat, "c11", prefix);
        for prefix in [
            "",
            "#define false 0",
            "#define false 1",
            "#include <stdbool.h>",
            "#define false 0\n#if 0\n#define false false\n#endif",
        ] {
            let ev = check(prefix);
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat} {prefix}");
            let arms = ev.assumed_observed_arms.known().unwrap();
            assert!(arms.iter().any(|a| matches!(a, WaivedArmTarget::ConditionalArm {
                condition_text, .. } if condition_text == "#elif defined(_MSC_VER)")));
            if prefix.starts_with("#include") {
                assert!(arms.iter().any(|a| matches!(a, WaivedArmTarget::ConditionalArm {
                    file, condition_text, .. } if file.ends_with("/stdbool.h")
                        && condition_text == "#elif defined(__GNUC__) && !defined(__STRICT_ANSI__)")));
            } else if prefix.contains("#if 0") {
                assert!(arms.iter().any(|a| matches!(a, WaivedArmTarget::ConditionalArm {
                    condition_text, .. } if condition_text == "#if 0")));
            } else {
                assert_eq!(arms.len(), 1);
            }
        }
        for prefix in [
            "#define false namespace injected {",
            "#if 0\n#define false 1\n#endif",
            "#define false 0\n#if 0\n#define false namespace injected {\n#endif",
            "#define false 0\n#if 0\n#define false ALIAS\n#endif",
            "#define false TERMINAL",
            "#define false(x) 0",
            "#define false 0 + 1",
            "#define false 2",
            "#define false 0\n#undef false",
            "#define false 0\n#pragma push_macro(\"false\")",
            "#define false 0\n#define CHK defined(false)\n#if CHK\n#endif",
            "#define false 0\n#define __assume 1",
        ] {
            let ev = check(prefix);
            assert_eq!(
                ev.verdict,
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias),
                "{compat} {prefix}"
            );
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
        }
    }
}

const WP5301_COMPILER_CALL: &str = "\
#ifndef __has_builtin
#define __has_builtin(x) 0
#endif
#if __has_builtin(__builtin_unreachable)
#define TERMINAL __builtin_unreachable()
#elif defined(ALT_COMPILER)
#define TERMINAL __assume(false)
#endif
";

#[test]
fn wp5301_compiler_call_neutrality_reads_the_skipped_arm() {
    let dir = scratch::scratch("wp5301-compiler-call");
    let source = WP5301_COMPILER_CALL;
    let variants = [
        ("other_call", source.replace("__assume(false)", "unresolved(false)")),
        ("scope_tokens", source.replace("__assume(false)", "namespace moved {")),
        ("extra_tokens", source.replace("__assume(false)", "__assume(false) + 1")),
        ("open_head", format!("#if defined(__builtin_unreachable)\n#endif\n{source}")),
        (
            "expanded_defined",
            format!("#define CHK defined(__builtin_unreachable)\n#if CHK\n#endif\n{source}"),
        ),
        ("skipped_defined", format!("#if 0\n#define CHK defined(__assume)\n#endif\n{source}")),
        (
            "nested_defined_op",
            format!(
                "#define D defined\n#define CHK D(__builtin_unreachable)\n#if CHK\n#endif\n{source}"
            ),
        ),
        (
            "nested_fn",
            format!("#define P(x) defined(x)\n#define CHK P(__assume)\n#if CHK\n#endif\n{source}"),
        ),
        (
            "paste_cond",
            format!(
                "#define P(x) defined(x)\n#define CAT(a,b) a##b\n#if P(CAT(__builtin_,unreachable))\n#endif\n{source}"
            ),
        ),
        ("rewritten_feature_test", source.replace("__has_builtin(x) 0", "__has_builtin(x) x")),
        ("changed_arg", format!("#if 0\n#define false 2\n#endif\n{source}")),
        ("modified_head", format!("#if 0\n#undef __assume\n#endif\n{source}")),
    ];
    let options = [
        PlacementOptions::with_a6(),
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
    ];
    let unused = format!("#define D defined\n{source}");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for src in [source, unused.as_str()] {
            with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, "TERMINAL"),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias)
                );
                for policy in &options {
                    let ev = external_macro_neutrality_with_options(
                        u.ast, u.sm, u.pp, "TERMINAL", policy,
                    );
                    assert_eq!(
                        ev.verdict,
                        ExternalMacroNeutrality::HeadNeutral,
                        "{compat} {policy:?} {src}"
                    );
                    let arms = ev.assumed_observed_arms.known().unwrap();
                    assert_eq!(arms.len(), 1);
                    assert!(arms.iter().any(|arm| matches!(arm,
                        WaivedArmTarget::ConditionalArm { condition_text, .. }
                            if condition_text == "#elif defined(ALT_COMPILER)"
                    )));
                }
            });
        }
        for (label, src) in &variants {
            with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
                for policy in &options {
                    let ev = external_macro_neutrality_with_options(
                        u.ast, u.sm, u.pp, "TERMINAL", policy,
                    );
                    assert_eq!(
                        ev.verdict,
                        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias),
                        "{label} {compat} {policy:?}"
                    );
                    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
                }
            });
        }
    }
}

/// Dead groups and unevaluated elifs have no expansion reads. Check all
/// reachable replacements, including definitions in skipped text.
#[test]
fn wp5301_compiler_call_unevaluated_conditions() {
    let dir = scratch::scratch("wp5301-unevaluated");
    let refused = [
        (
            "skipped_group",
            "#define D defined\n#define CHK D(__builtin_unreachable)\n#ifdef OTHER\n#if CHK\n#endif\n#endif\n",
        ),
        (
            "skipped_all",
            "#ifdef OTHER\n#define D defined\n#define CHK D(__builtin_unreachable)\n#if CHK\n#endif\n#endif\n",
        ),
        (
            "skipped_paste",
            "#define P(x) defined(x)\n#define CAT(a,b) a##b\n#ifdef OTHER\n#if P(CAT(__builtin_,unreachable))\n#endif\n#endif\n",
        ),
        (
            "elif_uneval",
            "#define D defined\n#define CHK D(__builtin_unreachable)\n#if !defined(OTHER)\n#elif CHK\n#endif\n",
        ),
        // The live leaf is safe. Its skipped replacement is two edges
        // from CHK and must participate in the same traversal.
        (
            "transitive_skipped_body",
            "#define CHK MID\n#define MID D(__builtin_unreachable)\n#define D(x) 0\n#ifdef OTHER\n#undef D\n#define D defined\n#if CHK\n#endif\n#endif\n",
        ),
        // No replacement spells the operator. The paste manufactures it.
        (
            "paste_operator",
            "#define CAT(a,b) a##b\n#define CHK CAT(def,ined)(__builtin_unreachable)\n#ifdef OTHER\n#if CHK\n#endif\n#endif\n",
        ),
        (
            "digraph_operator",
            "#define CAT(a,b) a%:%:b\n#define CHK CAT(def,ined)(__builtin_unreachable)\n#ifdef OTHER\n#if CHK\n#endif\n#endif\n",
        ),
        ("spelled_group", "#ifdef OTHER\n#if defined(__builtin_unreachable)\n#endif\n#endif\n"),
        ("spelled_elif", "#if !defined(OTHER)\n#elif defined(__builtin_unreachable)\n#endif\n"),
    ];
    let safe = [
        (
            "unrelated",
            "#define D defined\n#define CAT(a,b) a##b\n#define CHK 1\n#ifdef OTHER\n#if CHK\n#endif\n#endif\n",
        ),
        ("cycle", "#define CHK MID\n#define MID CHK\n#ifdef OTHER\n#if CHK\n#endif\n#endif\n"),
    ];
    for (cases, neutral) in [(&refused[..], false), (&safe[..], true)] {
        for (label, prefix) in cases {
            wp5301_check_unevaluated(&dir, label, prefix, &[], neutral);
        }
    }
}

fn wp5301_check_unevaluated(
    dir: &std::path::Path,
    label: &str,
    prefix: &str,
    flags: &[&str],
    neutral: bool,
) {
    let options = [
        PlacementOptions::with_a6(),
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
    ];
    let src = format!(
        "{prefix}{WP5301_COMPILER_CALL}namespace N {{ void f() {{ TERMINAL; }} int stay(); }}\n"
    );
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir, compat, flags, &src, PpRecordScope::Full, |u| {
            for policy in &options {
                let ev =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "TERMINAL", policy);
                let why = format!("{label} {compat} {policy:?}");
                if neutral {
                    assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{why}");
                    let arms = ev.assumed_observed_arms.known().unwrap();
                    assert_eq!(arms.len(), 1, "{why}");
                    assert!(
                        arms.iter().any(|arm| matches!(arm,
                            WaivedArmTarget::ConditionalArm { condition_text, .. }
                                if condition_text == "#elif defined(ALT_COMPILER)"
                        )),
                        "{why}"
                    );
                } else {
                    assert_eq!(
                        ev.verdict,
                        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias),
                        "{why}"
                    );
                    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{why}");
                }
            }
        });
    }
}

#[test]
fn wp5301_compiler_call_paste_pieces_belong_to_one_condition() {
    let dir = scratch::scratch("wp5301-pieces");
    for (label, prefix, neutral) in [
        (
            "integer_suffix",
            "#define SIGNED_C(c) c##LL\n#ifdef OTHER\n#if SIGNED_C(1) > 0\n#endif\n#endif\n",
            true,
        ),
        (
            "written_operator_alone_is_not_a_paste",
            "#define CAT(a,b) a##b\n#ifdef OTHER\n#if defined(SAFE) && CAT(0,U)\n#endif\n#endif\n",
            true,
        ),
        // Both rows reach CAT. Combining their operands would spuriously
        // assemble the operator from def in one and ined in the other.
        (
            "disjoint_rows",
            "#define CAT(a,b) a##b\n#ifdef OTHER\n#if CAT(def,0)\n#elif CAT(ined,1)\n#endif\n#endif\n",
            true,
        ),
        (
            "three_pieces",
            "#define JOIN(a,b,c) a##b##c\n#define CHK JOIN(de,fin,ed)(__builtin_unreachable)\n#ifdef OTHER\n#if CHK\n#endif\n#endif\n",
            false,
        ),
        (
            "cycle_reaches_both_halves",
            "#define A B def\n#define B A ined\n#define CAT(a,b) a##b\n#ifdef OTHER\n#if A\n#elif CAT(B,x)\n#endif\n#endif\n",
            false,
        ),
        (
            "shared_suffix_disjoint_users",
            "#define CAT(a,b) a##b\n#define A CAT(def,x)\n#define B CAT(ined,y)\n#ifdef OTHER\n#if A\n#elif B\n#endif\n#endif\n",
            true,
        ),
        // The formal def cannot contribute a piece. A same-spelled
        // argument in the caller's body can.
        (
            "formal_only",
            "#define CAT(def,b) def##b\n#ifdef OTHER\n#if CAT(word,ined)\n#endif\n#endif\n",
            true,
        ),
        (
            "actual_argument",
            "#define CAT(def,b) def##b\n#define CHK CAT(def,ined)(__builtin_unreachable)\n#ifdef OTHER\n#if CHK\n#endif\n#endif\n",
            false,
        ),
        (
            "live_parameter_shadows_macro",
            "#define D defined\n#define ID(D) D\n#ifdef OTHER\n#if ID(1)\n#endif\n#endif\n",
            true,
        ),
        (
            "skipped_parameter_shadows_macro",
            "#ifdef OTHER\n#define D defined\n#define ID(D) D\n#if ID(1)\n#endif\n#endif\n",
            true,
        ),
    ] {
        wp5301_check_unevaluated(&dir, label, prefix, &[], neutral);
    }
}

#[test]
fn wp5301_compiler_call_checks_all_platform_alternatives() {
    let dir = scratch::scratch("wp5301-platform");
    let sys = dir.join("sys");
    std::fs::create_dir_all(&sys).unwrap();
    let header = "#ifdef ALTERNATE\n#define D defined\n#else\n#define D(x) 0\n#endif\n";
    std::fs::write(sys.join("feature.h"), header).unwrap();
    std::fs::write(dir.join("user.h"), header).unwrap();
    let isystem = format!("-isystem{}", sys.display());
    let include = "#include <feature.h>\n";
    let test = "#define CHK D(__builtin_unreachable)\n#ifdef OTHER\n#if CHK\n#endif\n#endif\n";
    for (label, prefix, neutral) in [
        ("platform_before", format!("{include}{test}"), false),
        ("open_selector", format!("{include}#ifdef ALTERNATE\n#endif\n{test}"), false),
        ("platform_after", format!("{test}{include}"), false),
        ("user_before", format!("#include \"user.h\"\n{test}"), false),
        ("undef", format!("{include}#undef D\n{test}"), false),
        (
            "stack_change",
            format!("{include}#pragma push_macro(\"D\")\n#pragma pop_macro(\"D\")\n{test}"),
            false,
        ),
    ] {
        wp5301_check_unevaluated(&dir, label, &prefix, &[&isystem], neutral);
    }
}

#[test]
fn wp5297_a5_closes_compiler_call_aliases() {
    let dir = scratch::scratch("wp5297-a5-call-alias");
    let src = "\
#if defined(TERMINAL)
#elif defined(USE_MS)
#define TERMINAL __assume(false)
#else
#define TERMINAL __builtin_unreachable()
#endif
#define RUN(msg) TERMINAL
inline void fail() { RUN(0); }
#if defined(nodiscard)
#endif
#define ATTR [[nodiscard]]
ATTR int result();
#define CHECKS 0
namespace llvm {
#if CHECKS
class X { void f() { RUN(0); } };
#else
class X {};
#endif
}
namespace legacy { int move(); int stay(); }
";
    let discover = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow = PlacementOptions::with_a5_allowlist(["TERMINAL", "nodiscard"])
        .with_a6_observed_configurations(true);
    let attribute_only =
        PlacementOptions::with_a5_allowlist(["nodiscard"]).with_a6_observed_configurations(true);
    let terminal_only =
        PlacementOptions::with_a5_allowlist(["TERMINAL"]).with_a6_observed_configurations(true);
    let refused = [
        ("unrecognized_call", src.replace("__assume(false)", "unknown_call(false)")),
        ("open_call", format!("#if defined(__builtin_unreachable)\n#endif\n{src}")),
        // A pasted test opens the same terminal before A5 processes alias
        // bodies, even though the macro name is absent from the directive.
        (
            "derived_open_call",
            format!("#define TEST(x) __builtin_##x\n#if TEST(unreachable)\n#endif\n{src}"),
        ),
        ("skipped_rewrite", format!("#if 0\n#define __assume(x) x\n#endif\n{src}")),
        ("open_forwarder", format!("#if defined(RUN)\n#endif\n{src}")),
    ];
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
            let at = before(src, "int stay();");
            assert!(u.at(at).is_err());
            assert!(u.at_opts(at, &PlacementOptions::with_a6()).is_err());
            assert!(u.at_opts(at, &attribute_only).is_err());
            assert!(u.at_opts(at, &terminal_only).is_err());
            let ev = u.at_opts(at, &discover).unwrap();
            // The disabled CHECKS arm already has a closed A5 route via RUN.
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            assert_eq!(
                ev.assumed_external_macros,
                AssumedExternalMacros::Known(["TERMINAL".into(), "nodiscard".into()].into())
            );
            assert_eq!(u.at_opts(at, &allow).unwrap(), ev);
        });
        assert_wp5297_other_arms(dir.as_ref(), compat, src);
        for (case, src) in &refused {
            with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
                let at = before(src, "int stay();");
                let ev = u.at_opts(at, &discover).unwrap();
                assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::Unknown, "{case}");
                assert!(u.at_opts(at, &allow).is_err(), "{case}");
            });
        }
    }
}

fn wp5297_other_arm(src: &str, body: &str) -> String {
    src.replace(
        "#define RUN(msg) TERMINAL",
        &format!("#if defined(USE_MS2)\n#define RUN(msg) {body}\n#else\n#define RUN(msg) TERMINAL\n#endif"),
    )
}

fn assert_wp5297_other_arms(dir: &std::path::Path, compat: &str, src: &str) {
    let discover = PlacementOptions::with_a5_discover_all();
    let combined = discover.clone().with_a6_observed_configurations(true);
    let allow = PlacementOptions::with_a5_allowlist(["TERMINAL", "nodiscard"]);
    let replay = allow.clone().with_a6_observed_configurations(true);
    for body in ["namespace x {", "}", "extern \"C\" {"] {
        for twin in [src.replace("__assume(false)", body), wp5297_other_arm(src, body)] {
            with_front_end(dir, compat, &[], &twin, PpRecordScope::Full, |u| {
                let at = before(&twin, "int stay();");
                for options in [
                    &PlacementOptions::off(),
                    &PlacementOptions::with_a6(),
                    &discover,
                    &combined,
                    &allow,
                    &replay,
                ] {
                    assert!(
                        matches!(u.at_opts(at, options), Err(R::ConditionalArmChangesScope { .. })),
                        "{compat} {options:?} {twin}"
                    );
                }
            });
        }
    }

    // An ordinary alternative can retain the forwarding proof, but it
    // contributes its own external names even when that arm is skipped.
    let ordinary = wp5297_other_arm(src, "(void)OPENX");
    let twin = format!("#if defined(OPENX)\n#endif\n{ordinary}");
    with_front_end(dir, compat, &[], &twin, PpRecordScope::Full, |u| {
        let at = before(&twin, "int stay();");
        let names = ["OPENX", "TERMINAL", "nodiscard"];
        let full = PlacementOptions::with_a5_allowlist(names).with_a6_observed_configurations(true);
        let ev = u.at_opts(at, &combined).unwrap();
        assert_eq!(
            ev.assumed_external_macros,
            AssumedExternalMacros::Known(names.map(String::from).into())
        );
        assert_eq!(u.at_opts(at, &full), Ok(ev));
        assert!(u.at_opts(at, &replay).is_err());
    });
}

const WP5295_ARM: &str = "#ifdef A6_SCOPE\n\
#define WRAP namespace hidden {\nWRAP\n#undef WRAP\n#define WRAP }\nWRAP\n#endif\n";

fn wp5295_receipt(file: &str) -> AssumedObservedArms {
    AssumedObservedArms::Known(
        [WaivedArmTarget::ConditionalArm {
            file: file.to_owned(),
            chain_id: 0,
            arm_index: 0,
            byte_range: (0, 15),
            condition_text: "#ifdef A6_SCOPE".to_owned(),
        }]
        .into(),
    )
}

/// WP-5295, spec/ast.md §4.3.1. Both commands must return the same
/// physical receipt. A command that executes the redefinition refuses.
#[test]
fn wp5295_two_commands_keep_the_a6_only_receipt() {
    let dir = scratch::scratch("wp5295-observers");
    let header = format!(
        "{WP5295_ARM}namespace legacy {{\n\
        inline int move() {{ return 1; }}\nnamespace {{\n\
        int stay() {{ return 2; }}\nint other() {{ return 3; }}\n}}\n}}\n"
    );
    std::fs::write(dir.join("placement.h"), &header).unwrap();
    let discovery = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let replay =
        PlacementOptions::with_a5_allowlist([] as [&str; 0]).with_a6_observed_configurations(true);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (name, flag) in
            [("first", "-UA6_SCOPE"), ("second", "-UA6_SCOPE"), ("second", "-DA6_SCOPE")]
        {
            let src = format!(
                "#include \"placement.h\"\nint {name}() {{ return legacy::move() + legacy::stay() + legacy::other(); }}\n"
            );
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", flag],
                &src,
                PpRecordScope::Full,
                |u| {
                    let file = u.file("placement.h");
                    let expected = wp5295_receipt(u.sm.file_name(file));
                    for at in [110, 111, 142, 143, 154, 155, 179, 180, 205, 206, 207, 208] {
                        let query = |options: &PlacementOptions| u.check_opts(file, at, options);
                        assert!(query(&PlacementOptions::off()).is_err());
                        assert!(query(&PlacementOptions::with_a5_discover_all()).is_err());
                        let a6 = query(&PlacementOptions::with_a6());
                        assert_eq!(query(&discovery), a6);
                        assert_eq!(query(&replay), a6);
                        if flag == "-DA6_SCOPE" {
                            assert!(a6.is_err());
                        } else {
                            let ev = a6.unwrap();
                            assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None);
                            assert_eq!(ev.assumed_observed_arms, expected);
                        }
                    }
                },
            );
        }
    }
}

/// WP-5295, spec/ast.md §4.3.1. A genuinely external name and an
/// independent skipped arm both contribute to the same answer.
#[test]
fn wp5295_known_name_and_independent_arm_replay_together() {
    let dir = scratch::scratch("wp5295-both");
    let src = format!(
        "{WP5295_ARM}#ifndef EXT_FLAG\n#define EXT_FLAG 42\n#endif\n\
        constexpr int k = EXT_FLAG;\nnamespace legacy {{ int stay(); }}\n"
    );
    let at = before(&src, "int stay();");
    let discover = PlacementOptions::with_a5_discover_all();
    let combined = discover.clone().with_a6_observed_configurations(true);
    let replay =
        PlacementOptions::with_a5_allowlist(["EXT_FLAG"]).with_a6_observed_configurations(true);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &["-UA6_SCOPE"], &src, PpRecordScope::Full, |u| {
            assert!(u.at_opts(at, &discover).is_err());
            assert!(u.at_opts(at, &PlacementOptions::with_a6()).is_err());
            let ev = u.at_opts(at, &combined).unwrap();
            assert_eq!(ev, u.at_opts(at, &replay).unwrap());
            assert_eq!(
                ev.assumed_external_macros,
                AssumedExternalMacros::Known(["EXT_FLAG".to_owned()].into())
            );
            assert_eq!(ev.assumed_observed_arms, wp5295_receipt(u.sm.file_name(u.main)));
        });
    }
}

/// WP-5295, spec/ast.md §4.3.1. A definedness-tested macro in live text
/// still needs an A5 proof when its defining chain supplies no A6 waiver.
#[test]
fn wp5295_definedness_tested_macro_has_no_arm_receipt() {
    let dir = scratch::scratch("wp5295-definedness-tested");
    let source = r#"#if defined(HIDDEN_VISIBILITY)
#endif
#if !defined(ALT)
#define HIDDEN_VISIBILITY __attribute__((visibility("hidden")))
#else
#define HIDDEN_VISIBILITY
#endif

HIDDEN_VISIBILITY int verify;
#undef HIDDEN_VISIBILITY

namespace legacy {
int stay();
}
"#;
    let at = before(source, "int stay();");
    assert_eq!(at, 235);
    assert_eq!(source.find("#else"), Some(120));
    let discover = PlacementOptions::with_a5_discover_all();
    let combined = discover.clone().with_a6_observed_configurations(true);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], source, PpRecordScope::Full, |u| {
            for options in [PlacementOptions::off(), PlacementOptions::with_a6()] {
                assert!(matches!(
                    u.at_opts(at, &options),
                    Err(R::ConditionalArmChangesScope { .. })
                ));
            }
            let evidence = u.at_opts(at, &combined).unwrap();
            assert_eq!(evidence, u.at_opts(at, &discover).unwrap());
            assert_eq!(evidence.assumed_external_macros, AssumedExternalMacros::Unknown);
            assert_eq!(evidence.assumed_observed_arms, AssumedObservedArms::None);
        });

        // A second, independent hazard must still contribute its arm.
        let mixed = format!("{WP5295_ARM}{source}");
        let cut = before(&mixed, "int stay();");
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-UA6_SCOPE"],
            &mixed,
            PpRecordScope::Full,
            |u| {
                assert!(u.at_opts(cut, &discover).is_err());
                assert!(u.at_opts(cut, &PlacementOptions::with_a6()).is_err());
                let ev = u.at_opts(cut, &combined).unwrap();
                assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::Unknown);
                assert_eq!(ev.assumed_observed_arms, wp5295_receipt(u.sm.file_name(u.main)));
            },
        );
    }
}

/// WP-5282: A6 (`A6-observed-configurations`) two-configuration fixture
/// (`-DALT` / `-UALT`), nested conditional chains, `#elif` chains, and skipped
/// headers never entered (listing `WaivedArmTarget::SkippedInclude`).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5282_a6_two_config_nested_elif_and_skipped_includes() {
    let dir = scratch::scratch("wp5282-a6-core");
    let a6_on = PlacementOptions::with_a6();
    let a6_off = PlacementOptions::off();

    // 1. Two-configuration fixture (`-DALT` / `-UALT`) with explicit `#else`:
    //    each command waives and lists the OTHER command's arm; both refuse with A6 OFF.
    let two_cfg_src = "\
#ifdef ALT
namespace alt {
#else
int non_alt_marker();
#endif
namespace legacy {
  int move();
  int stay();
}
#ifdef ALT
}
#endif
";
    let ifdef_lo = u32::try_from(two_cfg_src.find("#ifdef ALT").unwrap()).unwrap();
    let ifdef_hi = ifdef_lo + u32::try_from("#ifdef ALT".len()).unwrap();
    let else_lo = u32::try_from(two_cfg_src.find("#else").unwrap()).unwrap();
    let else_hi = else_lo + u32::try_from("#else".len()).unwrap();
    let at_stay = before(two_cfg_src, "int stay();");

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        // -UALT: arm 0 (`#ifdef ALT`) is non-live -> waived and listed.
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-UALT"],
            two_cfg_src,
            PpRecordScope::Full,
            |u| {
                assert!(matches!(
                    u.at_opts(at_stay, &a6_off),
                    Err(R::ConditionalArmChangesScope { .. })
                ));
                let ev =
                    u.at_opts(at_stay, &a6_on).unwrap_or_else(|e| panic!("{compat} -UALT: {e:?}"));
                assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
                assert!(ev.assumptions.tags().contains(&"A6-observed-configurations"));
                assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None);
                let arms = ev.assumed_observed_arms.known().expect("known waived arms for -UALT");
                assert_eq!(arms.len(), 1, "{compat} -UALT waived arms: {arms:?}");
                let target = arms.iter().next().unwrap();
                match target {
                    WaivedArmTarget::ConditionalArm {
                        file,
                        chain_id,
                        arm_index,
                        byte_range,
                        condition_text,
                    } => {
                        assert!(file.ends_with("unit.cpp"), "{file}");
                        assert_eq!(*chain_id, 0);
                        assert_eq!(*arm_index, 0);
                        assert_eq!(*byte_range, (ifdef_lo, ifdef_hi));
                        assert_eq!(condition_text, "#ifdef ALT");
                    }
                    other @ WaivedArmTarget::SkippedInclude { .. } => {
                        panic!("{compat} expected ConditionalArm, got {other:?}")
                    }
                }
            },
        );
        // -DALT: arm 1 (`#else`) is non-live -> waived and listed.
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-DALT"],
            two_cfg_src,
            PpRecordScope::Full,
            |u| {
                assert!(matches!(
                    u.at_opts(at_stay, &a6_off),
                    Err(R::ConditionalArmChangesScope { .. })
                ));
                let ev =
                    u.at_opts(at_stay, &a6_on).unwrap_or_else(|e| panic!("{compat} -DALT: {e:?}"));
                assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
                assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None);
                let arms = ev.assumed_observed_arms.known().expect("known waived arms for -DALT");
                assert_eq!(arms.len(), 1, "{compat} -DALT waived arms: {arms:?}");
                let target = arms.iter().next().unwrap();
                match target {
                    WaivedArmTarget::ConditionalArm {
                        file,
                        chain_id,
                        arm_index,
                        byte_range,
                        condition_text,
                    } => {
                        assert!(file.ends_with("unit.cpp"), "{file}");
                        assert_eq!(*chain_id, 0);
                        assert_eq!(*arm_index, 1);
                        assert_eq!(*byte_range, (else_lo, else_hi));
                        assert_eq!(condition_text, "#else");
                    }
                    other @ WaivedArmTarget::SkippedInclude { .. } => {
                        panic!("{compat} expected ConditionalArm, got {other:?}")
                    }
                }
            },
        );
    }

    // 2. Two-configuration fixture with IMPLICIT `#else` (no explicit `#else`).
    let implicit_else_src = "\
#ifdef ALT
namespace alt {
#endif
namespace legacy {
  int move();
  int stay();
}
#ifdef ALT
}
#endif
";
    let at_imp_stay = before(implicit_else_src, "int stay();");
    let first_endif_lo = u32::try_from(implicit_else_src.find("#endif").unwrap()).unwrap();
    let first_endif_hi = first_endif_lo + u32::try_from("#endif".len()).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-UALT"],
            implicit_else_src,
            PpRecordScope::Full,
            |u| {
                assert!(u.at_opts(at_imp_stay, &a6_off).is_err());
                let ev = u.at_opts(at_imp_stay, &a6_on).unwrap();
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), 1);
                assert!(matches!(
                    arms.iter().next().unwrap(),
                    WaivedArmTarget::ConditionalArm { chain_id: 0, arm_index: 0, condition_text, .. }
                        if condition_text == "#ifdef ALT"
                ));
            },
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-DALT"],
            implicit_else_src,
            PpRecordScope::Full,
            |u| {
                assert!(u.at_opts(at_imp_stay, &a6_off).is_err());
                let ev = u.at_opts(at_imp_stay, &a6_on).unwrap();
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), 1);
                assert!(matches!(
                    arms.iter().next().unwrap(),
                    WaivedArmTarget::ConditionalArm {
                        chain_id: 0,
                        arm_index: 1,
                        byte_range,
                        condition_text,
                        ..
                    } if *byte_range == (first_endif_lo, first_endif_hi)
                        && condition_text == "implicit #else"
                ));
            },
        );
    }

    // 3. Nested conditional chains:
    //    (a) -UOUTER: waives outer arm (chain 0, arm 0);
    //    (b) -DOUTER -UINNER: waives inner arm (chain 1, arm 0);
    //    (c) -DOUTER -DINNER: waives BOTH implicit `#else` arms (chain 0 arm 1 & chain 1 arm 1).
    let nested_src = "\
#ifdef OUTER
#ifdef INNER
namespace inner_ns {
#endif
#endif
namespace legacy {
  int move();
  int stay();
}
#ifdef OUTER
#ifdef INNER
}
#endif
#endif
";
    let at_nested = before(nested_src, "int stay();");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-UOUTER", "-UINNER"],
            nested_src,
            PpRecordScope::Full,
            |u| {
                assert!(u.at_opts(at_nested, &a6_off).is_err());
                let ev = u.at_opts(at_nested, &a6_on).unwrap();
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), 1, "{compat} -UOUTER arms: {arms:?}");
                assert!(matches!(
                    arms.iter().next().unwrap(),
                    WaivedArmTarget::ConditionalArm { chain_id: 0, arm_index: 0, condition_text, .. }
                        if condition_text == "#ifdef OUTER"
                ));
            },
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-DOUTER", "-UINNER"],
            nested_src,
            PpRecordScope::Full,
            |u| {
                assert!(u.at_opts(at_nested, &a6_off).is_err());
                let ev = u.at_opts(at_nested, &a6_on).unwrap();
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), 1, "{compat} -DOUTER -UINNER arms: {arms:?}");
                assert!(matches!(
                    arms.iter().next().unwrap(),
                    WaivedArmTarget::ConditionalArm { chain_id: 1, arm_index: 0, condition_text, .. }
                        if condition_text == "#ifdef INNER"
                ));
            },
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-DOUTER", "-DINNER"],
            nested_src,
            PpRecordScope::Full,
            |u| {
                assert!(u.at_opts(at_nested, &a6_off).is_err());
                let ev = u.at_opts(at_nested, &a6_on).unwrap();
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), 2, "{compat} -DOUTER -DINNER arms: {arms:?}");
                let pairs: BTreeSet<(u32, u32, String)> = arms
                    .iter()
                    .map(|t| match t {
                        WaivedArmTarget::ConditionalArm {
                            chain_id,
                            arm_index,
                            condition_text,
                            ..
                        } => (*chain_id, *arm_index, condition_text.clone()),
                        other @ WaivedArmTarget::SkippedInclude { .. } => {
                            panic!("unexpected {other:?}")
                        }
                    })
                    .collect();
                assert!(pairs.contains(&(0, 1, "implicit #else".to_owned())));
                assert!(pairs.contains(&(1, 1, "implicit #else".to_owned())));
            },
        );
    }

    // 4. `#elif` chain (3 arms, middle arm live -> waives BOTH non-live arms).
    let elif_src = "\
#if MODE == 1
namespace m1 {
#elif MODE == 2
int middle_live();
#else
namespace m3 {
#endif
namespace legacy {
  int move();
  int stay();
}
";
    let at_elif = before(elif_src, "int stay();");
    let m1_lo = u32::try_from(elif_src.find("#if MODE == 1").unwrap()).unwrap();
    let m1_hi = m1_lo + u32::try_from("#if MODE == 1".len()).unwrap();
    let m3_lo = u32::try_from(elif_src.find("#else").unwrap()).unwrap();
    let m3_hi = m3_lo + u32::try_from("#else".len()).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-DMODE=2"],
            elif_src,
            PpRecordScope::Full,
            |u| {
                assert!(u.at_opts(at_elif, &a6_off).is_err());
                let ev = u.at_opts(at_elif, &a6_on).unwrap();
                assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), 2, "{compat} elif arms: {arms:?}");
                let mut saw_arm0 = false;
                let mut saw_arm2 = false;
                for t in arms {
                    match t {
                        WaivedArmTarget::ConditionalArm {
                            chain_id: 0,
                            arm_index: 0,
                            byte_range,
                            condition_text,
                            ..
                        } => {
                            assert_eq!(*byte_range, (m1_lo, m1_hi));
                            assert_eq!(condition_text, "#if MODE == 1");
                            saw_arm0 = true;
                        }
                        WaivedArmTarget::ConditionalArm {
                            chain_id: 0,
                            arm_index: 2,
                            byte_range,
                            condition_text,
                            ..
                        } => {
                            assert_eq!(*byte_range, (m3_lo, m3_hi));
                            assert_eq!(condition_text, "#else");
                            saw_arm2 = true;
                        }
                        other => panic!("{compat} unexpected elif waived arm: {other:?}"),
                    }
                }
                assert!(saw_arm0 && saw_arm2);
            },
        );
    }

    // 5. Skipped header never entered (both literal unbalanced header and
    //    macro-form `#include`): A6 waives the non-live arm AND lists the exact
    //    `WaivedArmTarget::SkippedInclude` site.
    std::fs::write(dir.join("never_entered_unbal.h"), "namespace hidden_unbal {\n").unwrap();
    for (label, inc_line) in [
        ("literal_unbal", "#include \"never_entered_unbal.h\""),
        ("macro_form", "#include NEVER_HDR_MACRO"),
    ] {
        let skipped_src = format!(
            "#ifdef ALT\n{inc_line}\n#endif\nnamespace legacy {{\n  int move();\n  int stay();\n}}\n"
        );
        let at_sk = before(&skipped_src, "int stay();");
        let inc_lo = u32::try_from(skipped_src.find(inc_line).unwrap()).unwrap();
        let inc_hi = inc_lo + u32::try_from(inc_line.len()).unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", "-UALT"],
                &skipped_src,
                PpRecordScope::Full,
                |u| {
                    assert!(
                        u.at_opts(at_sk, &a6_off).is_err(),
                        "{label} {compat} A6 OFF must refuse"
                    );
                    let ev = u
                        .at_opts(at_sk, &a6_on)
                        .unwrap_or_else(|e| panic!("{label} {compat}: {e:?}"));
                    assert!(
                        ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                    );
                    let arms = ev.assumed_observed_arms.known().unwrap();
                    let saw_inc = arms.iter().any(|t| matches!(
                    t,
                    WaivedArmTarget::SkippedInclude { chain_id: 0, arm_index: 0, byte_range, include_text, .. }
                        if *byte_range == (inc_lo, inc_hi) && include_text == inc_line
                ));
                    let saw_arm = arms.iter().any(|t| matches!(
                    t,
                    WaivedArmTarget::ConditionalArm { chain_id: 0, arm_index: 0, condition_text, .. }
                        if condition_text == "#ifdef ALT"
                ));
                    assert!(
                        saw_inc && saw_arm,
                        "{label} {compat} expected SkippedInclude + ConditionalArm, got {arms:?}"
                    );
                },
            );
        }
    }
}

/// WP-5282: Soundness invariants for A6 — conditional macros, live-arm hazard
/// preservation, A6-off byte-identity, A5+A6 composition (A6 alone MUST NOT
/// waive A5 external `-D` macros), and `AssumedObservedArms::Unknown` on
/// unidentifiable arms.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5282_a6_soundness_live_hazards_a5_composition_and_unknown() {
    let dir = scratch::scratch("wp5282-a6-soundness");
    let a6_on = PlacementOptions::with_a6();
    let a6_off = PlacementOptions::off();

    // 1. Conditional macro defined in non-live arm:
    //    -UALT waives arm 0 (`#ifdef ALT`), -DALT waives arm 1 (`#else`).
    let cond_macro_src = "\
#ifdef ALT
#define WRAP namespace hidden {
#define UNWRAP }
#else
#define WRAP
#define UNWRAP
#endif
WRAP
namespace legacy {
  int move();
  int stay();
}
UNWRAP
";
    let at_cm = before(cond_macro_src, "int stay();");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-UALT"],
            cond_macro_src,
            PpRecordScope::Full,
            |u| {
                assert!(u.at_opts(at_cm, &a6_off).is_err());
                let ev = u
                    .at_opts(at_cm, &a6_on)
                    .unwrap_or_else(|e| panic!("{compat} -UALT macro: {e:?}"));
                assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), 1);
                assert!(matches!(
                    arms.iter().next().unwrap(),
                    WaivedArmTarget::ConditionalArm { chain_id: 0, arm_index: 0, condition_text, .. }
                        if condition_text == "#ifdef ALT"
                ));
            },
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-DALT"],
            cond_macro_src,
            PpRecordScope::Full,
            |u| {
                assert!(u.at_opts(at_cm, &a6_off).is_err());
                let ev = u
                    .at_opts(at_cm, &a6_on)
                    .unwrap_or_else(|e| panic!("{compat} -DALT macro: {e:?}"));
                assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), 1);
                assert!(matches!(
                    arms.iter().next().unwrap(),
                    WaivedArmTarget::ConditionalArm { chain_id: 0, arm_index: 1, condition_text, .. }
                        if condition_text == "#else"
                ));
            },
        );
    }

    // 2. Live-arm hazards MUST STILL REFUSE with A6 ON:
    //    (a) live `#undef`/redefine changing a scope macro;
    //    (b) active non-neutral `-D`;
    //    (c) step-1/5/6 live lexical refusals (`SkippedGroup`, `NotMemberBoundary`,
    //        `InsideComment`, `InsideDirective`, `OuterNotEnclosing`).
    let live_redef_src = "\
#define M namespace a {
M
#undef M
#define M }
M
namespace legacy {
  int move();
  int stay();
}
";
    let at_redef = before(live_redef_src, "int stay();");
    let live_cmdline_bad = "\
#ifndef BAD_EXT
#define BAD_EXT
#endif
BAD_EXT
namespace legacy {
  int move();
  int stay();
}
";
    let at_bad_ext = before(live_cmdline_bad, "int stay();");
    let live_lexical_src = "\
#ifdef SKIP_ME
int dead_decl();
#endif
namespace legacy {
  // comment here
  int move();
  int stay();
}
";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            live_redef_src,
            PpRecordScope::Full,
            |u| {
                assert!(
                    u.at_opts(at_redef, &a6_on).is_err(),
                    "{compat} live redef must refuse under A6"
                );
            },
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-DBAD_EXT=inline"],
            live_cmdline_bad,
            PpRecordScope::Full,
            |u| {
                assert!(
                    u.at_opts(at_bad_ext, &a6_on).is_err(),
                    "{compat} active non-neutral -D must refuse under A6"
                );
            },
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-USKIP_ME"],
            live_lexical_src,
            PpRecordScope::Full,
            |u| {
                assert_eq!(
                    u.at_opts(before(live_lexical_src, "int dead_decl();"), &a6_on),
                    Err(R::SkippedGroup)
                );
                assert_eq!(
                    u.at_opts(live_lexical_src.find("move()").unwrap(), &a6_on),
                    Err(R::NotMemberBoundary)
                );
                assert_eq!(
                    u.at_opts(live_lexical_src.find("comment here").unwrap(), &a6_on),
                    Err(R::InsideComment)
                );
                assert_eq!(
                    u.at_opts(live_lexical_src.find("ifdef SKIP_ME").unwrap(), &a6_on),
                    Err(R::InsideDirective)
                );
                // Clean TU with A6 OFF vs A6 ON: clean position produces zero A6 tag/arms.
                let at_clean = before(live_lexical_src, "int stay();");
                let ev_off = u.at_opts(at_clean, &a6_off).unwrap();
                let ev_def = u.at_ev(at_clean).unwrap();
                assert_eq!(ev_off, ev_def);
                assert_eq!(ev_off.assumed_observed_arms, AssumedObservedArms::None);
                assert!(
                    !ev_off.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                );
            },
        );
    }

    // 3. A5 + A6 composition:
    //    (a) Pure A5 external `-D` macro MUST NOT be waived by A6 alone!
    //    (b) TU with BOTH an A5 external macro AND an A6 non-live unbalanced arm
    //        (plus a skipped `#include` variant!) certifies ONLY when BOTH A5
    //        and A6 are enabled, reporting both `assumed_external_macros` and
    //        `assumed_observed_arms`.
    std::fs::write(dir.join("never_entered_combo.h"), "namespace unseen_combo {\n").unwrap();
    let combo_cases = [
        (
            "a5_plus_non_live_arm",
            "#ifndef EXT_FLAG\n#define EXT_FLAG 42\n#endif\nconstexpr int k = EXT_FLAG;\n#ifdef ALT\nnamespace alt {\n#else\nint ok();\n#endif\nnamespace legacy {\n  int move();\n  int stay();\n}\n",
            false,
        ),
        (
            "a5_plus_non_live_skipped_include",
            "#ifdef ALT\n#include \"never_entered_combo.h\"\n#endif\n#ifndef EXT_FLAG\n#define EXT_FLAG 42\n#endif\nconstexpr int k = EXT_FLAG;\nnamespace legacy {\n  int move();\n  int stay();\n}\n",
            true,
        ),
    ];
    let a5_allow = PlacementOptions::with_a5_allowlist(["EXT_FLAG"]);
    let a5_and_a6 =
        PlacementOptions::with_a5_allowlist(["EXT_FLAG"]).with_a6_observed_configurations(true);
    let a5_disc_and_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let expected_ext: BTreeSet<String> = ["EXT_FLAG".to_owned()].into_iter().collect();

    for (label, src, expect_inc) in combo_cases {
        let at_c = before(src, "int stay();");
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", "-UALT"],
                src,
                PpRecordScope::Full,
                |u| {
                    assert!(u.at_opts(at_c, &a6_off).is_err(), "{label} {compat} off must refuse");
                    assert!(
                        u.at_opts(at_c, &a6_on).is_err(),
                        "{label} {compat} A6 alone must NOT waive A5 external macro"
                    );
                    assert!(
                        u.at_opts(at_c, &a5_allow).is_err(),
                        "{label} {compat} A5 alone must NOT waive non-live arm"
                    );

                    let ev_allow = u
                        .at_opts(at_c, &a5_and_a6)
                        .unwrap_or_else(|e| panic!("{label} {compat} A5+A6 allowlist: {e:?}"));
                    let ev_disc = u
                        .at_opts(at_c, &a5_disc_and_a6)
                        .unwrap_or_else(|e| panic!("{label} {compat} A5+A6 discover: {e:?}"));
                    assert_eq!(ev_allow, ev_disc);
                    assert!(
                        ev_allow
                            .assumptions
                            .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
                    );
                    assert!(
                        ev_allow
                            .assumptions
                            .contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                    );
                    assert_eq!(
                        ev_allow.assumed_external_macros,
                        AssumedExternalMacros::Known(expected_ext.clone())
                    );
                    let arms = ev_allow.assumed_observed_arms.known().expect("known arms");
                    assert!(arms.iter().any(|t| matches!(
                    t,
                    WaivedArmTarget::ConditionalArm { condition_text, .. } if condition_text == "#ifdef ALT"
                )));
                    if expect_inc {
                        assert!(arms.iter().any(|t| matches!(
                            t,
                            WaivedArmTarget::SkippedInclude { include_text, .. }
                                if include_text == "#include \"never_entered_combo.h\""
                        )));
                    }
                },
            );
        }
    }

    // 4. Unstable / unidentifiable arm (`<stdin>` buffer without stable file
    //    identity): MUST return `AssumedObservedArms::Unknown` (never partial!).
    {
        let stdin_src = "#ifdef ALT\nnamespace alt {\n#else\nint ok();\n#endif\nnamespace legacy {\n  int move();\n  int stay();\n}\n";
        let sm = SourceManager::new();
        let symbols = Arc::new(Interner::new());
        let file = sm.add_virtual("<stdin>", stdin_src.to_owned()).unwrap();
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions { std: Std::Cxx17, decl_extents: true, ..Default::default() };
        let mut po = PpOptions::new(Std::Cxx17);
        po.pp_record = true;
        po.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &engine, &symbols, po);
        pp.set_include_resolver(Box::new(MemoryResolver::new()));
        pp.enter_main_file(file);
        let (tu, pp) = kiln_parse::parse_preprocessed(
            pp,
            Arc::clone(&symbols),
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0, "{:?}", sink.take());
        let rec = pp.record().expect("record enabled");
        let at_s = u32::try_from(before(stdin_src, "int stay();")).unwrap();
        assert!(placement_admissible_with_options(&tu.ast, &sm, rec, file, at_s, &a6_off).is_err());
        let ev = placement_admissible_with_options(&tu.ast, &sm, rec, file, at_s, &a6_on)
            .expect("<stdin> with A6 should certify with Unknown");
        assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
        assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::Unknown);
    }

    // 5. `AssumedObservedArms::merge` / `union` algebraic invariants.
    let mut known_set = BTreeSet::new();
    known_set.insert(WaivedArmTarget::ConditionalArm {
        file: "a.cpp".to_owned(),
        chain_id: 0,
        arm_index: 0,
        byte_range: (0, 10),
        condition_text: "#ifdef ALT".to_owned(),
    });
    let known = AssumedObservedArms::Known(known_set);
    assert_eq!(AssumedObservedArms::None.union(&known), known);
    assert_eq!(known.union(&AssumedObservedArms::None), known);
    assert_eq!(known.union(&AssumedObservedArms::Unknown), AssumedObservedArms::Unknown);
    assert_eq!(AssumedObservedArms::Unknown.union(&known), AssumedObservedArms::Unknown);
}

/// WP-5282: A header included multiple times in one compile command taking
/// different arms across inclusion instances MUST fail closed under A6 —
/// an arm (or `#include` site) live in ANY inclusion instance of the command
/// is NEVER listed as a waived non-live arm.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5282_a6_multiply_included_header_fails_closed() {
    let dir = scratch::scratch("wp5282-a6-multi-inc");
    let a6_off = PlacementOptions::off();
    let a6_on = PlacementOptions::with_a6();

    // 1. Two-arm header included twice: arm 0 (`#ifdef OPEN_IT`) live in 1st
    //    inclusion, arm 1 (`#else`) live in 2nd inclusion.
    std::fs::write(dir.join("h.h"), "#ifdef OPEN_IT\nnamespace hh {\n#else\n}\n#endif\n").unwrap();
    let src_two_arm = "int head0;\n#define OPEN_IT\n#include \"h.h\"\nint x;\n#undef OPEN_IT\n#include \"h.h\"\nint tail;\n";
    let at_x = before(src_two_arm, "int x;");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            src_two_arm,
            PpRecordScope::Full,
            |u| {
                assert_eq!(u.at_opts(at_x, &a6_off), Err(R::OpeningSpansFiles));
                assert_eq!(u.at_opts(at_x, &a6_on), Err(R::OpeningSpansFiles));
                for off in [78, 79, 88, 89] {
                    assert!(
                        matches!(
                            u.at_opts(off, &a6_off),
                            Err(R::ConditionalArmChangesScope { .. })
                        ),
                        "{compat} offset {off} A6 OFF must refuse ConditionalArmChangesScope, got {:?}",
                        u.at_opts(off, &a6_off)
                    );
                    assert!(
                        matches!(u.at_opts(off, &a6_on), Err(R::ConditionalArmChangesScope { .. })),
                        "{compat} offset {off} A6 ON must ALSO refuse (never waive an arm live in another inclusion), got {:?}",
                        u.at_opts(off, &a6_on)
                    );
                }
            },
        );
    }

    // 2. `#elif` header included twice:
    //    (a) Different arms live across inclusions (`MODE=1` then `MODE=2`) ->
    //        MUST REFUSE under A6 ON.
    //    (b) Same arm live in both inclusions (`MODE=3` both times; arms 0 & 1
    //        never live in either inclusion) -> A6 OFF refuses, A6 ON certifies
    //        and lists ONLY arms 0 and 1 (never arm 2).
    std::fs::write(
        dir.join("m.h"),
        "#if MODE == 1\nnamespace m1 {\n#elif MODE == 2\n}\n#else\nint m3_decl;\n#endif\n",
    )
    .unwrap();
    let src_elif_diff = "\
int head0;
#define MODE 1
#include \"m.h\"
int mid;
#undef MODE
#define MODE 2
#include \"m.h\"
int tail;
";
    let at_elif_mid = before(src_elif_diff, "int mid;");
    let at_elif_tail = before(src_elif_diff, "int tail;");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            src_elif_diff,
            PpRecordScope::Full,
            |u| {
                assert_eq!(u.at_opts(at_elif_mid, &a6_off), Err(R::OpeningSpansFiles));
                assert_eq!(u.at_opts(at_elif_mid, &a6_on), Err(R::OpeningSpansFiles));
                assert!(
                    matches!(
                        u.at_opts(at_elif_tail, &a6_off),
                        Err(R::ConditionalArmChangesScope { .. })
                    ),
                    "{compat} #elif multi-inc tail A6 OFF must refuse"
                );
                assert!(
                    matches!(
                        u.at_opts(at_elif_tail, &a6_on),
                        Err(R::ConditionalArmChangesScope { .. })
                    ),
                    "{compat} #elif multi-inc tail A6 ON must refuse, got {:?}",
                    u.at_opts(at_elif_tail, &a6_on)
                );
            },
        );
    }

    std::fs::write(
        dir.join("m_same.h"),
        "#if MODE == 1\nnamespace m1 {\n#elif MODE == 2\n}\n#else\nextern int m3_ok;\n#endif\n",
    )
    .unwrap();
    let src_elif_same = "\
#define MODE 3
#include \"m_same.h\"
#include \"m_same.h\"
namespace legacy {
  int move();
  int stay();
}
";
    let at_same_stay = before(src_elif_same, "int stay();");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            src_elif_same,
            PpRecordScope::Full,
            |u| {
                assert!(u.at_opts(at_same_stay, &a6_off).is_err());
                let ev = u
                    .at_opts(at_same_stay, &a6_on)
                    .unwrap_or_else(|e| panic!("{compat} same-arm multi-inc A6 ON: {e:?}"));
                assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
                let arms = ev.assumed_observed_arms.known().expect("known waived arms");
                assert_eq!(arms.len(), 2, "{compat} expected only arms 0 & 1: {arms:?}");
                assert!(arms.iter().any(|t| matches!(
                    t,
                    WaivedArmTarget::ConditionalArm { file, chain_id: 0, arm_index: 0, condition_text, .. }
                        if file.ends_with("m_same.h") && condition_text == "#if MODE == 1"
                )));
                assert!(arms.iter().any(|t| matches!(
                    t,
                    WaivedArmTarget::ConditionalArm { file, chain_id: 0, arm_index: 1, condition_text, .. }
                        if file.ends_with("m_same.h") && condition_text == "#elif MODE == 2"
                )));
            },
        );
    }

    // 3. Implicit `#else` header included twice (arm 0 live in 1st inclusion,
    //    implicit `#else` live in 2nd inclusion) -> MUST REFUSE under A6 ON.
    std::fs::write(dir.join("imp.h"), "#ifdef OPEN_IT\nnamespace hh {\n#endif\n").unwrap();
    let src_imp_multi = "\
#define OPEN_IT
#include \"imp.h\"
int x;
#undef OPEN_IT
#include \"imp.h\"
int y;
}
int tail;
";
    let at_imp_y = before(src_imp_multi, "int y;");
    let at_imp_tail = before(src_imp_multi, "int tail;");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            src_imp_multi,
            PpRecordScope::Full,
            |u| {
                assert_eq!(u.at_opts(at_imp_y, &a6_off), Err(R::OpeningSpansFiles));
                assert_eq!(u.at_opts(at_imp_y, &a6_on), Err(R::OpeningSpansFiles));
                assert!(u.at_opts(at_imp_tail, &a6_off).is_err());
                assert!(
                    matches!(
                        u.at_opts(at_imp_tail, &a6_on),
                        Err(R::ConditionalArmChangesScope { .. })
                    ),
                    "{compat} implicit-else multi-inc tail A6 ON must refuse, got {:?}",
                    u.at_opts(at_imp_tail, &a6_on)
                );
            },
        );
    }

    // 4. Macro-form `#include` site in a header included twice: live in 1st
    //    inclusion, skipped in 2nd inclusion -> `external_macro_neutrality_with_options`
    //    with A6 ON MUST fail closed to `Unknown(NeverEnteredHeader)`.
    std::fs::write(dir.join("leaf.h"), "#define LEAF_OK 1\n").unwrap();
    std::fs::write(dir.join("inc_twice.h"), "#ifdef DO_INC\n#include HDR_NAME\n#endif\n").unwrap();
    let src_inc_twice = "\
#define HDR_NAME \"leaf.h\"
#define DO_INC
#include \"inc_twice.h\"
#undef DO_INC
#include \"inc_twice.h\"
int done = LEAF_OK;
";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            src_inc_twice,
            PpRecordScope::Full,
            |u| {
                let ev =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "ABSENT_M", &a6_on);
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::NeverEnteredHeader),
                    "{compat} multiply-included macro #include site live elsewhere must fail closed"
                );
                assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
            },
        );
    }
}

/// Helper asserting WP-5294 verdict equality for plain `Result<Placement, R>`.
fn assert_hazards_placement_equal(
    label: &str,
    normal: Result<Placement, R>,
    report: &PlacementHazardReport,
) {
    let diag_plain = report.verdict.as_ref().map(|ev| ev.placement).map_err(|&r| r);
    assert_eq!(
        diag_plain, normal,
        "{label}: diagnostic placement must equal normal placement\nreport:\n{report}"
    );
    match normal {
        Ok(_) => {
            assert_eq!(
                report.blocking_hazards().count(),
                0,
                "{label}: Ok placement must have zero blocking hazards\nreport:\n{report}"
            );
        }
        Err(expected_reason) => {
            let first_blocking = report.blocking_hazards().next().unwrap_or_else(|| {
                panic!("{label}: Err({expected_reason:?}) must have a blocking hazard\n{report}")
            });
            assert_eq!(
                first_blocking.reason, expected_reason,
                "{label}: first blocking hazard reason must match normal Err\nreport:\n{report}"
            );
        }
    }
}

/// Helper asserting all WP-5294 diagnostic-mode verdict-equality invariants
/// against the normal early-exit API.
#[allow(clippy::needless_pass_by_value)]
fn assert_hazards_verdict_equal(
    label: &str,
    normal: Result<PlacementEvidence, R>,
    report: &PlacementHazardReport,
) {
    assert_eq!(
        report.verdict, normal,
        "{label}: diagnostic verdict must equal normal verdict\nreport:\n{report}"
    );
    match &normal {
        Ok(_) => {
            assert_eq!(
                report.blocking_hazards().count(),
                0,
                "{label}: Ok verdict must have zero blocking hazards\nreport:\n{report}"
            );
        }
        Err(expected_reason) => {
            let first_blocking = report.blocking_hazards().next().unwrap_or_else(|| {
                panic!("{label}: Err({expected_reason:?}) must have a blocking hazard\n{report}")
            });
            assert_eq!(
                first_blocking.reason, *expected_reason,
                "{label}: first blocking hazard reason must match normal Err\nreport:\n{report}"
            );
        }
    }
}

/// WP-5294: Multi-hazard single-pass diagnostic collection covering:
/// 1. Visibility / `UINT64_MAX`-style external macros + `#ifdef` non-live arm +
///    3-arm `#elif` chain + skipped `#include` + H2 gap chain + H3 gap macro
///    ALL on ONE cut, checking selective `waived_by` flips under Off / A5-only /
///    A6-only / A5+A6, exact `ArmLiveness`, and `Display` formatting;
/// 2. A5 `Unknown` typed causes (`MacroAlias` and `UndefRedefChain`);
/// 3. A6 live-elsewhere conflict (`A6LiveConflict`) on multiply-included header;
/// 4. A6 unidentifiable arm (`A6UnidentifiableArm`) on `<stdin>`;
/// 5. Included child header with multiple distinct hazards expanded in one pass.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5294_diagnostic_multi_hazard_single_pass() {
    let dir = scratch::scratch("wp5294-multi-hazard");
    let off = PlacementOptions::off();
    let a5_all = PlacementOptions::with_a5_discover_all();
    let a6_only = PlacementOptions::with_a6();
    let a5_and_a6 = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);

    // 1. Combined multi-hazard cut in one TU:
    //    - A5 external macros: `VIS_EXPORT` + `UINT64_MAX_STYLE`
    //    - Non-live `#ifdef ALT` arm (`namespace alt {`)
    //    - 3-arm `#elif` chain (`MODE == 2` taken, arms 0 and 2 not-taken)
    //    - Skipped `#include "never_entered_diag.h"` inside `#ifdef SKIP_HDR`
    //    - H2 gap conditional chain + H3 gap unstable macro mention
    std::fs::write(dir.join("never_entered_diag.h"), "namespace never_diag {\n").unwrap();
    let multi_src = "\
#ifndef VIS_EXPORT
#define VIS_EXPORT
#endif
#ifndef UINT64_MAX_STYLE
#define UINT64_MAX_STYLE 1
#endif
VIS_EXPORT int vis_var = UINT64_MAX_STYLE;
#ifdef ALT
namespace alt {
#else
int live_ok();
#endif
#if MODE == 1
namespace m1 {
#elif MODE == 2
int mode2_live();
#else
namespace m3 {
#endif
#ifdef SKIP_HDR
#include \"never_entered_diag.h\"
#endif
#ifdef GAP_ALT
#define GAP_M namespace gap_ns {
#else
#define GAP_M
#endif
namespace legacy {
  int before_gap();
  GAP_M
#ifdef GAP_COND
  int skipped_half =
#else
#endif
  int stay();
}
";
    let at_stay = before(multi_src, "int stay();");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-UALT", "-DMODE=2", "-USKIP_HDR", "-UGAP_ALT", "-UGAP_COND"],
            multi_src,
            PpRecordScope::Full,
            |u| {
                // Off: collects EVERY hazard (not just the first!).
                let rep_off = u.hazards(at_stay, &off);
                assert_hazards_verdict_equal("multi off", u.at_opts(at_stay, &off), &rep_off);
                assert!(
                    rep_off.blocking_hazards().count() >= 5,
                    "{compat} expected >= 5 blocking hazards in one pass, got {}:\n{rep_off}",
                    rep_off.blocking_hazards().count()
                );
                assert!(rep_off.hazards.iter().any(|h| h.rule == PlacementHazardRule::A5ExternalMacro
                    && matches!(&h.a5_macros, AssumedExternalMacros::Known(s) if s.contains("VIS_EXPORT") || s.contains("UINT64_MAX_STYLE"))));
                assert!(
                    rep_off.hazards.iter().any(|h| {
                        h.rule == PlacementHazardRule::R1InactiveBranch
                            && h.arms.len() == 3
                            && h.arms[0].liveness == ArmLiveness::NotTaken
                            && h.arms[1].liveness == ArmLiveness::Taken
                            && h.arms[2].liveness == ArmLiveness::NotTaken
                    }),
                    "{compat} expected 3-arm #elif liveness in:\n{rep_off}"
                );
                assert!(
                    rep_off.hazards.iter().any(|h| {
                        h.rule == PlacementHazardRule::R1SkippedInclude
                            && h.a6_receipt.known().is_some_and(|set| {
                                set.iter().any(|t| {
                                    matches!(
                                        t,
                                        WaivedArmTarget::SkippedInclude { include_text, .. }
                                            if include_text == "#include \"never_entered_diag.h\""
                                    )
                                })
                            })
                    }),
                    "{compat} expected R1SkippedInclude with SkippedInclude receipt in:\n{rep_off}"
                );
                assert!(
                    rep_off.hazards.iter().any(|h| h.rule == PlacementHazardRule::R4H3GapMacro),
                    "{compat} expected R4H3GapMacro in:\n{rep_off}"
                );
                assert!(
                    rep_off.hazards.iter().any(|h| h.rule == PlacementHazardRule::R4H2Chain),
                    "{compat} expected R4H2Chain in:\n{rep_off}"
                );
                // Display produces readable multi-line output.
                let rendered = format!("{rep_off}");
                assert!(rendered.contains("REFUSED") && rendered.contains("BLOCKING"));

                // A5-only: still blocked (skipped include + non-live arms block A5 too).
                let rep_a5 = u.hazards(at_stay, &a5_all);
                assert_hazards_verdict_equal("multi a5", u.at_opts(at_stay, &a5_all), &rep_a5);
                assert!(rep_a5.verdict.is_err());

                // A6-only: non-live arms / skipped include / H2 / H3 flip to WAIVED by A6,
                // while A5 external-macro hazards stay BLOCKING!
                let rep_a6 = u.hazards(at_stay, &a6_only);
                assert_hazards_verdict_equal("multi a6", u.at_opts(at_stay, &a6_only), &rep_a6);
                assert!(rep_a6.verdict.is_err(), "{compat} A6 alone must not waive A5 macros");
                assert!(
                    rep_a6.waived_hazards().any(|h| h
                        .waived_by
                        .contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)),
                    "{compat} expected A6-waived hazards in:\n{rep_a6}"
                );
                assert!(
                    rep_a6.blocking_hazards().any(|h| matches!(
                        &h.a5_macros,
                        AssumedExternalMacros::Known(s) if s.contains("VIS_EXPORT") || s.contains("UINT64_MAX_STYLE")
                    )),
                    "{compat} expected A5 macros still blocking under A6-only:\n{rep_a6}"
                );

                // A5 + A6: EVERY hazard flips to WAIVED and verdict == Ok with identical evidence!
                let rep_both = u.hazards(at_stay, &a5_and_a6);
                assert_hazards_verdict_equal(
                    "multi a5+a6",
                    u.at_opts(at_stay, &a5_and_a6),
                    &rep_both,
                );
                assert!(rep_both.verdict.is_ok(), "{compat} A5+A6 must certify:\n{rep_both}");
                assert_eq!(rep_both.blocking_hazards().count(), 0);
                assert!(rep_both.waived_hazards().count() >= 5);
                let rendered_ok = format!("{rep_both}");
                assert!(rendered_ok.contains("verdict: OK") && rendered_ok.contains("WAIVED"));
            },
        );
    }

    // 2. A5 `Unknown` typed causes (`MacroAlias` and `UndefRedefChain`).
    let alias_src = "\
#ifndef EXT_OPEN
#define EXT_OPEN 1
#endif
#define ALIAS_M EXT_OPEN
int a = ALIAS_M;
#ifndef REDEF_M
#define REDEF_M 1
#endif
#undef REDEF_M
#define REDEF_M 2
int b = REDEF_M;
namespace legacy { int stay(); }
";
    let at_alias = before(alias_src, "int stay();");
    let allow_both = PlacementOptions::with_a5_allowlist(["EXT_OPEN", "ALIAS_M", "REDEF_M"]);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            alias_src,
            PpRecordScope::Full,
            |u| {
                let rep = u.hazards(at_alias, &allow_both);
                assert_hazards_verdict_equal("a5 unknown", u.at_opts(at_alias, &allow_both), &rep);
                assert!(
                    rep.blocking_hazards().any(|h| h.a5_macros == AssumedExternalMacros::Unknown
                        && h.a5_unknown_reason == Some(ExternalMacroUnknown::MacroAlias)),
                    "{compat} expected ExternalMacroUnknown::MacroAlias in:\n{rep}"
                );
                assert!(
                    rep.blocking_hazards().any(|h| h.a5_macros == AssumedExternalMacros::Unknown
                        && h.a5_unknown_reason == Some(ExternalMacroUnknown::UndefRedefChain)),
                    "{compat} expected ExternalMacroUnknown::UndefRedefChain in:\n{rep}"
                );
            },
        );
    }

    // 3. A6 live-elsewhere conflict (`A6LiveConflict`) on multiply-included header.
    std::fs::write(dir.join("h_diag.h"), "#ifdef OPEN_IT\nnamespace hh {\n#else\n}\n#endif\n")
        .unwrap();
    let multi_inc_src = "int head0;\n#define OPEN_IT\n#include \"h_diag.h\"\nint x;\n#undef OPEN_IT\n#include \"h_diag.h\"\nint tail;\n";
    let at_tail = before(multi_inc_src, "int tail;");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            multi_inc_src,
            PpRecordScope::Full,
            |u| {
                let rep = u.hazards(at_tail, &a6_only);
                assert_hazards_verdict_equal("live conflict", u.at_opts(at_tail, &a6_only), &rep);
                assert!(
                    rep.blocking_hazards().any(|h| h.rule == PlacementHazardRule::A6LiveConflict),
                    "{compat} expected A6LiveConflict in:\n{rep}"
                );
            },
        );
    }

    // 4. A6 unidentifiable arm (`A6UnidentifiableArm`) on `<stdin>`.
    {
        let stdin_src = "#ifdef ALT\nnamespace alt {\n#else\nint ok();\n#endif\nnamespace legacy {\n  int stay();\n}\n";
        let sm = SourceManager::new();
        let symbols = Arc::new(Interner::new());
        let file = sm.add_virtual("<stdin>", stdin_src.to_owned()).unwrap();
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions { std: Std::Cxx17, decl_extents: true, ..Default::default() };
        let mut po = PpOptions::new(Std::Cxx17);
        po.pp_record = true;
        po.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &engine, &symbols, po);
        pp.set_include_resolver(Box::new(MemoryResolver::new()));
        pp.enter_main_file(file);
        let (tu, pp) = kiln_parse::parse_preprocessed(
            pp,
            Arc::clone(&symbols),
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0, "{:?}", sink.take());
        let rec = pp.record().expect("record enabled");
        let at_s = u32::try_from(before(stdin_src, "int stay();")).unwrap();
        let rep_off = placement_hazards(&tu.ast, &sm, rec, file, at_s, &off);
        let norm_off = placement_admissible_with_options(&tu.ast, &sm, rec, file, at_s, &off);
        assert_hazards_verdict_equal("stdin off", norm_off, &rep_off);
        assert!(rep_off.blocking_hazards().any(|h| {
            h.rule == PlacementHazardRule::A6UnidentifiableArm
                && h.a6_receipt == AssumedObservedArms::Unknown
        }));
        let rep_on = placement_hazards(&tu.ast, &sm, rec, file, at_s, &a6_only);
        let norm_on = placement_admissible_with_options(&tu.ast, &sm, rec, file, at_s, &a6_only);
        assert_hazards_verdict_equal("stdin a6", norm_on, &rep_on);
        assert!(rep_on.waived_hazards().any(|h| {
            h.rule == PlacementHazardRule::A6UnidentifiableArm
                && h.a6_receipt == AssumedObservedArms::Unknown
                && h.waived_by.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
        }));
    }

    // 5. Child header containing TWO distinct `#ifdef` chains AND an A5 open macro:
    //    diagnostic mode expands and lists all distinct child hazards in one pass.
    std::fs::write(
        dir.join("multi_child.h"),
        "\
#ifndef CHILD_EXT
#define CHILD_EXT 1
#endif
int child_v = CHILD_EXT;
#ifdef C1
namespace c1 {
#endif
#ifdef C2
namespace c2 {
#endif
",
    )
    .unwrap();
    let parent_src = "#include \"multi_child.h\"\nnamespace legacy { int stay(); }\n";
    let at_parent_stay = before(parent_src, "int stay();");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-UC1", "-UC2"],
            parent_src,
            PpRecordScope::Full,
            |u| {
                let rep_off = u.hazards(at_parent_stay, &off);
                assert_hazards_verdict_equal(
                    "child multi off",
                    u.at_opts(at_parent_stay, &off),
                    &rep_off,
                );
                assert!(
                    rep_off.blocking_hazards().count() >= 3,
                    "{compat} expected A5 + C1 + C2 hazards from child.h, got:\n{rep_off}"
                );
                assert!(
                    rep_off
                        .hazards
                        .iter()
                        .any(|h| h.arms.iter().any(|a| a.condition_text == "#ifdef C1"))
                );
                assert!(
                    rep_off
                        .hazards
                        .iter()
                        .any(|h| h.arms.iter().any(|a| a.condition_text == "#ifdef C2"))
                );
                let rep_both = u.hazards(at_parent_stay, &a5_and_a6);
                assert_hazards_verdict_equal(
                    "child multi a5+a6",
                    u.at_opts(at_parent_stay, &a5_and_a6),
                    &rep_both,
                );
                assert!(rep_both.verdict.is_ok());
            },
        );
    }
}

/// WP-5294: Comprehensive verdict-equality sweep comparing `placement_hazards` /
/// `placement_hazards_in` (and `FrontEnd::placement_hazards[_in]`) against
/// `placement_admissible[_in]_with_options` across clean cuts, steps 1–6
/// refusals, WP-5274/WP-5278/WP-5282 soundness fixtures, Rule E, and all 5
/// `PlacementOptions` combinations at compat 19 and 22.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5294_verdict_equality_across_corpus_and_options() {
    let dir = scratch::scratch("wp5294-verdict-eq");
    std::fs::write(dir.join("eq_skipped.h"), "namespace eq_skip {\n").unwrap();
    std::fs::write(dir.join("eq_multi.h"), "#ifdef OPEN_EQ\nnamespace eq_m {\n#else\n}\n#endif\n")
        .unwrap();
    std::fs::write(
        dir.join("eq_leaf.h"),
        "#pragma once\nnamespace legacy { int move(); int stay(); }\n",
    )
    .unwrap();

    let options_matrix = [
        ("off", PlacementOptions::off()),
        ("a5_disc", PlacementOptions::with_a5_discover_all()),
        ("a5_partial", PlacementOptions::with_a5_allowlist(["EXT_A"])),
        ("a6", PlacementOptions::with_a6()),
        (
            "a5_partial_a6",
            PlacementOptions::with_a5_allowlist(["EXT_A"]).with_a6_observed_configurations(true),
        ),
        ("a5_a6", PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true)),
    ];

    #[allow(clippy::type_complexity)]
    let fixtures: &[(&str, &[&str], &str, &[&str], bool)] = &[
        (
            "clean_nested",
            &["-std=c++17"],
            "namespace outer { namespace inner { int move(); int stay(); } }\n",
            &["int stay();", "int move();"],
            true,
        ),
        (
            "lexical_refusals",
            &["-std=c++17"],
            "// comment\n#if 0\nint skipped();\n#endif\nextern \"C\" { int cfn(); }\nnamespace legacy { int stay(); }\n",
            &["comment", "int skipped();", "int cfn();", "stay();", "int stay();"],
            true,
        ),
        (
            "wp5274_paired_and_head_neutral",
            &["-std=c++17", "-UALT"],
            "#ifdef ALT\nnamespace p {\n#endif\nint mid();\n#ifdef ALT\n}\n#endif\n#ifndef HN_M\n#define HN_M 1\n#endif\nint x = HN_M;\nnamespace legacy { int stay(); }\n",
            &["int mid();", "int stay();"],
            true,
        ),
        (
            "wp5278_multi_open_and_alias",
            &["-std=c++17"],
            "#ifndef EXT_A\n#define EXT_A 1\n#endif\n#ifndef EXT_B\n#define EXT_B 2\n#endif\nint s = EXT_A + EXT_B;\nnamespace legacy { int stay(); }\n",
            &["int stay();"],
            true,
        ),
        (
            "wp5282_two_config_u",
            &["-std=c++17", "-UALT"],
            "#ifdef ALT\nnamespace alt {\n#else\nint ok();\n#endif\nnamespace legacy { int stay(); }\n#ifdef ALT\n}\n#endif\n",
            &["int stay();"],
            true,
        ),
        (
            "wp5282_two_config_d",
            &["-std=c++17", "-DALT"],
            "#ifdef ALT\nnamespace alt {\n#else\nint ok();\n#endif\nnamespace legacy { int stay(); }\n#ifdef ALT\n}\n#endif\n",
            &["int stay();"],
            true,
        ),
        (
            "wp5282_skipped_include_and_a5",
            &["-std=c++17", "-UALT"],
            "#ifndef EXT_A\n#define EXT_A 1\n#endif\nint x = EXT_A;\n#ifdef ALT\n#include \"eq_skipped.h\"\n#endif\nnamespace legacy { int stay(); }\n",
            &["int stay();"],
            true,
        ),
        (
            "wp5282_live_conflict_multi_inc",
            &["-std=c++17"],
            "int h0;\n#define OPEN_EQ\n#include \"eq_multi.h\"\nint x;\n#undef OPEN_EQ\n#include \"eq_multi.h\"\nint tail;\n",
            &["int x;", "int tail;"],
            false,
        ),
        (
            "rule_e_conditional_entry",
            &["-std=c++17", "-UALT"],
            "#ifdef ALT\n#include \"eq_leaf.h\"\n#endif\n#include \"eq_leaf.h\"\n",
            &[],
            false,
        ),
    ];

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
            for &(name, flags, src, anchors, test_scoped) in fixtures {
                with_front_end(dir.as_ref(), compat, flags, src, scope, |u| {
                    let mut offsets: Vec<usize> = anchors.iter().map(|a| before(src, a)).collect();
                    if offsets.is_empty() {
                        // Rule E fixture: query inside `eq_leaf.h`!
                        let leaf_fid =
                            u.sm.file_ids()
                                .find(|&fid| u.sm.file_name(fid).ends_with("eq_leaf.h"))
                                .expect("eq_leaf.h loaded");
                        let leaf_text = u.sm.text(leaf_fid);
                        let leaf_off = u32::try_from(before(leaf_text, "int stay();")).unwrap();
                        for (opt_name, opts) in &options_matrix {
                            let normal = placement_admissible_with_options(
                                u.ast, u.sm, u.pp, leaf_fid, leaf_off, opts,
                            );
                            let report =
                                placement_hazards(u.ast, u.sm, u.pp, leaf_fid, leaf_off, opts);
                            assert_hazards_verdict_equal(
                                &format!("{name} {compat} {scope:?} {opt_name} leaf"),
                                normal,
                                &report,
                            );
                        }
                        return;
                    }
                    // Also test EOF offset on each fixture.
                    offsets.push(src.len());

                    let ns_decls: Vec<DeclId> = if test_scoped {
                        u.ast
                            .decls
                            .ids()
                            .filter(|&id| u.ast.decls.get(id).kind() == DeclKind::Namespace)
                            .collect()
                    } else {
                        Vec::new()
                    };

                    for off in offsets {
                        for (opt_name, opts) in &options_matrix {
                            let normal = u.at_opts(off, opts);
                            let report = u.hazards(off, opts);
                            assert_hazards_verdict_equal(
                                &format!("{name} {compat} {scope:?} {opt_name} off={off}"),
                                normal,
                                &report,
                            );
                            for &outer in &ns_decls {
                                let normal_in = u.at_in_opts(off, outer, opts);
                                let report_in = u.hazards_in(off, outer, opts);
                                assert_hazards_verdict_equal(
                                    &format!(
                                        "{name} {compat} {scope:?} {opt_name} off={off} outer={outer:?}"
                                    ),
                                    normal_in,
                                    &report_in,
                                );
                            }
                        }
                    }
                });
            }
        }
    }
}

/// WP-5294: Entered headers expand per-chain without cross-chain A5/A6 merge
/// pollution or duplicate summary repeats (`two.h`, `ext.h`, nested
/// `outer.h -> inner.h`, and mixed A5/A6/`Unknown` chains under partial
/// allowlists + A6 ON/OFF at compat 19 and 22).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5294_per_chain_header_expansion_no_cross_chain_pollution() {
    let dir = scratch::scratch("wp5294-per-chain-hdr");
    let off = PlacementOptions::off();
    let a6_on = PlacementOptions::with_a6();
    let a5_ext1 = PlacementOptions::with_a5_allowlist(["EXT1"]);
    let a5_ext1_a6 =
        PlacementOptions::with_a5_allowlist(["EXT1"]).with_a6_observed_configurations(true);
    let a5_all = PlacementOptions::with_a5_discover_all();
    let a5_all_a6 = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);

    // 1. `two.h`: `#ifdef C1` gets ONLY C1's arm, `#ifdef C2` gets ONLY C2's
    //    arm, zero duplicates, matching the inlined version 1:1.
    let two_h = "\
#ifdef C1
namespace c1 {
#endif
int a1;
#ifdef C2
namespace c2 {
#endif
";
    std::fs::write(dir.join("two.h"), two_h).unwrap();
    let unit_two = "#include \"two.h\"\nnamespace legacy { int stay(); }\n";
    let inlined_two = format!("{two_h}namespace legacy {{ int stay(); }}\n");
    let at_unit_two = before(unit_two, "int stay();");
    let at_inlined_two = before(&inlined_two, "int stay();");

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for opts in [&off, &a6_on, &a5_ext1, &a5_all] {
            let mut inc_receipts: Vec<(String, Vec<String>)> = Vec::new();
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", "-UC1", "-UC2"],
                unit_two,
                PpRecordScope::Full,
                |u| {
                    let rep = u.hazards(at_unit_two, opts);
                    assert_hazards_verdict_equal("two.h", u.at_opts(at_unit_two, opts), &rep);
                    assert_eq!(
                        rep.hazards.len(),
                        2,
                        "{compat} two.h must report exactly 2 hazards (no duplicates):\n{rep}"
                    );
                    for h in &rep.hazards {
                        let cond = h.arms[0].condition_text.clone();
                        let targets: Vec<String> = h
                            .a6_receipt
                            .known()
                            .expect("Known A6 receipt")
                            .iter()
                            .map(|t| match t {
                                WaivedArmTarget::ConditionalArm { condition_text, .. } => {
                                    condition_text.clone()
                                }
                                WaivedArmTarget::SkippedInclude { include_text, .. } => {
                                    include_text.clone()
                                }
                            })
                            .collect();
                        assert_eq!(
                            targets,
                            vec![cond.clone()],
                            "{compat} chain {cond} must carry ONLY its own arm:\n{rep}"
                        );
                        inc_receipts.push((cond, targets));
                    }
                    assert_eq!(inc_receipts[0].0, "#ifdef C1");
                    assert_eq!(inc_receipts[1].0, "#ifdef C2");
                },
            );
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", "-UC1", "-UC2"],
                &inlined_two,
                PpRecordScope::Full,
                |u| {
                    let rep = u.hazards(at_inlined_two, opts);
                    assert_eq!(rep.hazards.len(), 2);
                    let inlined_receipts: Vec<(String, Vec<String>)> = rep
                        .hazards
                        .iter()
                        .map(|h| {
                            let cond = h.arms[0].condition_text.clone();
                            let targets: Vec<String> = h
                                .a6_receipt
                                .known()
                                .unwrap()
                                .iter()
                                .map(|t| match t {
                                    WaivedArmTarget::ConditionalArm { condition_text, .. } => {
                                        condition_text.clone()
                                    }
                                    WaivedArmTarget::SkippedInclude { include_text, .. } => {
                                        include_text.clone()
                                    }
                                })
                                .collect();
                            (cond, targets)
                        })
                        .collect();
                    assert_eq!(
                        inc_receipts, inlined_receipts,
                        "{compat} included two.h must match inlined per-chain receipts"
                    );
                },
            );
        }
    }

    // 2. `ext.h`: under `with_a5_allowlist(["EXT1"])`, the entered header's
    //    summary batch refuses on `#ifndef EXT1` (merging `{EXT1, EXT2}`), so
    //    the report prepends that refusing summary hazard first (matching the
    //    exact verdict witness!) followed by the per-chain entries: EXT1
    //    carrying ONLY `{EXT1}` (waived) and EXT2 carrying ONLY `{EXT2}`
    //    (blocking). Under `DiscoverAll`, no summary hazard is prepended and
    //    only the 2 per-chain entries appear.
    let ext_h = "\
#ifndef EXT1
#define EXT1 1
#endif
#ifndef EXT2
#define EXT2 2
#endif
int e1 = EXT1;
int e2 = EXT2;
";
    std::fs::write(dir.join("ext.h"), ext_h).unwrap();
    let unit_ext = "#include \"ext.h\"\nnamespace legacy { int stay(); }\n";
    let at_unit_ext = before(unit_ext, "int stay();");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], unit_ext, PpRecordScope::Full, |u| {
            let norm = u.at_opts(at_unit_ext, &a5_ext1);
            let rep = u.hazards(at_unit_ext, &a5_ext1);
            assert_hazards_verdict_equal("ext.h allow EXT1", norm.clone(), &rep);
            let expected_err = norm.unwrap_err();
            assert_eq!(
                rep.hazards.len(),
                3,
                "{compat} ext.h allow EXT1 must report summary + 2 per-chain entries:\n{rep}"
            );
            assert_eq!(rep.hazards[0].reason, expected_err);
            assert!(
                rep.hazards[0].waived_by.is_empty(),
                "{compat} prepended summary hazard must be blocking:\n{rep}"
            );
            assert_eq!(
                rep.hazards[0].a5_macros,
                AssumedExternalMacros::Known(BTreeSet::from([
                    "EXT1".to_owned(),
                    "EXT2".to_owned(),
                ])),
                "{compat} summary hazard carries merged header deps:\n{rep}"
            );
            assert_eq!(
                rep.hazards[1].a5_macros,
                AssumedExternalMacros::Known(BTreeSet::from(["EXT1".to_owned()])),
                "{compat} per-chain EXT1 must not merge EXT2:\n{rep}"
            );
            assert!(
                rep.hazards[1].waived_by.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL),
                "{compat} per-chain EXT1 must be waived:\n{rep}"
            );
            assert_eq!(
                rep.hazards[2].a5_macros,
                AssumedExternalMacros::Known(BTreeSet::from(["EXT2".to_owned()])),
                "{compat} per-chain EXT2 must not merge EXT1:\n{rep}"
            );
            assert!(
                rep.hazards[2].waived_by.is_empty(),
                "{compat} per-chain EXT2 must remain blocking:\n{rep}"
            );

            // DiscoverAll waives both and reports `{EXT1, EXT2}` on verdict
            // with only the 2 clean per-chain entries.
            let rep_all = u.hazards(at_unit_ext, &a5_all);
            assert_hazards_verdict_equal("ext.h all", u.at_opts(at_unit_ext, &a5_all), &rep_all);
            assert_eq!(rep_all.hazards.len(), 2);
            assert!(rep_all.verdict.is_ok());
        });
    }

    // 3. Nested headers (`outer.h -> inner.h`) with mixed A5 (`either`), A6,
    //    `MacroAlias`, and `UndefRedefChain` under partial allowlist + A6.
    std::fs::write(
        dir.join("inner_nest.h"),
        "\
#ifndef EXT1
#define EXT1
#endif
#ifndef EXT2
#define EXT2
#endif
#ifdef E_C1
EXT1 int n1;
#endif
#ifdef E_C2
EXT2 int n2;
#endif
",
    )
    .unwrap();
    std::fs::write(
        dir.join("outer_nest.h"),
        "\
#include \"inner_nest.h\"
#ifdef OUTER_C
namespace outer_only {
#endif
",
    )
    .unwrap();
    let unit_nest = "#include \"outer_nest.h\"\nnamespace legacy { int stay(); }\n";
    let at_unit_nest = before(unit_nest, "int stay();");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-UE_C1", "-UE_C2", "-UOUTER_C"],
            unit_nest,
            PpRecordScope::Full,
            |u| {
                for (tag, opts) in [
                    ("off", &off),
                    ("a5_ext1", &a5_ext1),
                    ("a6_on", &a6_on),
                    ("a5_ext1_a6", &a5_ext1_a6),
                    ("a5_all_a6", &a5_all_a6),
                ] {
                    let rep = u.hazards(at_unit_nest, opts);
                    assert_hazards_verdict_equal(
                        &format!("nested {compat} {tag}"),
                        u.at_opts(at_unit_nest, opts),
                        &rep,
                    );
                    let per_chain = if tag == "a5_ext1" {
                        // Partial allowlist without A6 refuses on the summary
                        // `#ifdef E_C1` while per-chain expansion waives E_C1,
                        // so the refusing summary hazard is prepended first.
                        assert_eq!(
                            rep.hazards.len(),
                            4,
                            "{compat} {tag}: expected summary + 3 leaf chains:\n{rep}"
                        );
                        assert!(rep.hazards[0].waived_by.is_empty());
                        assert_eq!(rep.hazards[0].arms[0].condition_text, "#ifdef E_C1");
                        &rep.hazards[1..]
                    } else {
                        assert_eq!(
                            rep.hazards.len(),
                            3,
                            "{compat} {tag}: outer->inner must emit exactly 3 distinct leaf chains:\n{rep}"
                        );
                        &rep.hazards[..]
                    };
                    assert_eq!(per_chain[0].arms[0].condition_text, "#ifdef E_C1");
                    assert_eq!(
                        per_chain[0].a5_macros,
                        AssumedExternalMacros::Known(BTreeSet::from(["EXT1".to_owned()]))
                    );
                    assert_eq!(per_chain[1].arms[0].condition_text, "#ifdef E_C2");
                    assert_eq!(
                        per_chain[1].a5_macros,
                        AssumedExternalMacros::Known(BTreeSet::from(["EXT2".to_owned()]))
                    );
                    assert_eq!(per_chain[2].arms[0].condition_text, "#ifdef OUTER_C");
                    assert!(per_chain[2].a5_macros.is_none());
                }
                // Under partial allowlist + A6, the normal verdict uses the
                // header summary's A6 waiver (`a5=None, a6={E_C1, E_C2, OUTER_C}`),
                // while per-chain diagnostics show E_C1 A5-waived and E_C2 A6-waived.
                let rep_split = u.hazards(at_unit_nest, &a5_ext1_a6);
                let ev = rep_split.verdict.as_ref().expect("a5_ext1_a6 must certify");
                assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::None);
                assert!(ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
                let waived_conds: BTreeSet<String> = ev
                    .assumed_observed_arms
                    .known()
                    .expect("Known A6 receipt")
                    .iter()
                    .map(|t| match t {
                        WaivedArmTarget::ConditionalArm { condition_text, .. } => {
                            condition_text.clone()
                        }
                        WaivedArmTarget::SkippedInclude { include_text, .. } => {
                            include_text.clone()
                        }
                    })
                    .collect();
                assert_eq!(
                    waived_conds,
                    BTreeSet::from([
                        "#ifdef E_C1".to_owned(),
                        "#ifdef E_C2".to_owned(),
                        "#ifdef OUTER_C".to_owned(),
                    ])
                );
                assert!(
                    rep_split.hazards[0]
                        .waived_by
                        .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
                );
                assert!(
                    rep_split.hazards[1]
                        .waived_by
                        .contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                );
                assert!(
                    rep_split.hazards[2]
                        .waived_by
                        .contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                );
            },
        );
    }

    // 4. Mixed `Known` + `Unknown(MacroAlias)` + `Unknown(UndefRedefChain)`
    //    inside an entered header: each chain keeps its own A5 status.
    std::fs::write(
        dir.join("mixed_unk.h"),
        "\
#ifndef OK_EXT
#define OK_EXT 1
#endif
int ok_v = OK_EXT;
#define ALIAS_EXT OK_EXT
int alias_v = ALIAS_EXT;
#ifndef REDEF_EXT
#define REDEF_EXT 1
#endif
#undef REDEF_EXT
#define REDEF_EXT 2
int redef_v = REDEF_EXT;
",
    )
    .unwrap();
    let unit_unk = "#include \"mixed_unk.h\"\nnamespace legacy { int stay(); }\n";
    let at_unit_unk = before(unit_unk, "int stay();");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], unit_unk, PpRecordScope::Full, |u| {
            for (tag, opts) in [("off", &off), ("a5_all", &a5_all)] {
                let rep = u.hazards(at_unit_unk, opts);
                assert_hazards_verdict_equal(
                    &format!("mixed_unk {compat} {tag}"),
                    u.at_opts(at_unit_unk, opts),
                    &rep,
                );
                assert_eq!(rep.hazards.len(), 3, "{compat} {tag}:\n{rep}");
                assert_eq!(
                    rep.hazards[0].a5_macros,
                    AssumedExternalMacros::Known(BTreeSet::from(["OK_EXT".to_owned()]))
                );
                assert_eq!(rep.hazards[1].a5_macros, AssumedExternalMacros::Unknown);
                assert_eq!(
                    rep.hazards[1].a5_unknown_reason,
                    Some(ExternalMacroUnknown::MacroAlias)
                );
                assert_eq!(rep.hazards[2].a5_macros, AssumedExternalMacros::Unknown);
                assert_eq!(
                    rep.hazards[2].a5_unknown_reason,
                    Some(ExternalMacroUnknown::UndefRedefChain)
                );
            }
        });
    }

    // 5. Repeated expansions of the same header-defined conditional open macro
    //    deduplicate cleanly to a single entry (preserving first-seen order).
    std::fs::write(dir.join("attr_def.h"), "#ifndef ATTR_ND\n#define ATTR_ND\n#endif\n").unwrap();
    std::fs::write(
        dir.join("attr_use.h"),
        "#include \"attr_def.h\"\nATTR_ND int f1();\nATTR_ND int f2();\nATTR_ND int f3();\n",
    )
    .unwrap();
    let unit_dedup =
        "#include \"attr_use.h\"\nATTR_ND int f4();\nnamespace legacy { int stay(); }\n";
    let at_unit_dedup = before(unit_dedup, "int stay();");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            unit_dedup,
            PpRecordScope::Full,
            |u| {
                for (tag, opts) in [("off", &off), ("a5_all", &a5_all)] {
                    let rep = u.hazards(at_unit_dedup, opts);
                    assert_hazards_verdict_equal(
                        &format!("dedup {compat} {tag}"),
                        u.at_opts(at_unit_dedup, opts),
                        &rep,
                    );
                    assert_eq!(
                        rep.hazards.len(),
                        1,
                        "{compat} {tag}: repeated ATTR_ND expansions must deduplicate to 1:\n{rep}"
                    );
                    assert_eq!(
                        rep.hazards[0].a5_macros,
                        AssumedExternalMacros::Known(BTreeSet::from(["ATTR_ND".to_owned()]))
                    );
                }
            },
        );
    }
}

/// WP-5294: Normal `FirstRefusal` path preserves exact summary witnesses and
/// evidence on entered child headers (`ext.h` under partial allowlist,
/// `either.h` under partial allowlist + A6, and multi-header allowlist sweeps)
/// while `placement_hazards` keeps exact verdict equality AND per-chain
/// diagnostics at compat 19 and 22.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5294_first_refusal_normal_path_parity() {
    let dir = scratch::scratch("wp5294-first-refusal-parity");

    // 1. `ext.h` under `with_a5_allowlist(["EXT1"])`: normal path refuses with
    //    the header summary's earliest chain witness (`#ifndef EXT1`), while
    //    `placement_hazards` matches that exact verdict AND per-chain hazards
    //    show EXT1 waived and EXT2 blocking.
    let ext_h = "\
#ifndef EXT1
#define EXT1 1
#endif
#ifndef EXT2
#define EXT2 2
#endif
int e1 = EXT1;
int e2 = EXT2;
";
    std::fs::write(dir.join("ext.h"), ext_h).unwrap();
    let unit_ext = "#include \"ext.h\"\nnamespace legacy { int stay(); }\n";
    let at_ext = before(unit_ext, "int stay();");
    let allow_ext1 = PlacementOptions::with_a5_allowlist(["EXT1"]);

    // 2. `either.h` under `with_a5_allowlist(["EXT1"]).with_a6()`: normal path
    //    waives the merged `either` summary via A6 (`a5=None, a6={E_C1, E_C2}`),
    //    and `placement_hazards` returns the exact same `Ok` evidence while
    //    reporting per-chain E_C1 (A5-waived) and E_C2 (A6-waived).
    let either_h = "\
#ifndef EXT1
#define EXT1
#endif
#ifndef EXT2
#define EXT2
#endif
#ifdef E_C1
EXT1 int n1;
#endif
#ifdef E_C2
EXT2 int n2;
#endif
";
    std::fs::write(dir.join("either.h"), either_h).unwrap();
    let unit_either = "#include \"either.h\"\nnamespace legacy { int stay(); }\n";
    let at_either = before(unit_either, "int stay();");
    let allow_ext1_a6 =
        PlacementOptions::with_a5_allowlist(["EXT1"]).with_a6_observed_configurations(true);

    // 3. Multi-header allowlist sweep shape (`h_attrs.h` + `h_use.h`).
    std::fs::write(
        dir.join("h_attrs.h"),
        "\
#ifndef ND_A
#define ND_A
#endif
#ifndef ND_B
#define ND_B
#endif
#ifndef ND_C
#define ND_C
#endif
",
    )
    .unwrap();
    std::fs::write(
        dir.join("h_use.h"),
        "#include \"h_attrs.h\"\nND_A int f1();\nND_B int f2();\nND_C int f3();\n",
    )
    .unwrap();
    let unit_multi = "#include \"h_use.h\"\nnamespace legacy { int stay(); }\n";
    let at_multi = before(unit_multi, "int stay();");

    // 4. `h_mxmy.h`: header summary merges `MX` + `MY` into a blocking A5-only
    //    entry under `allow[MX] + A6`, while every raw per-chain entry is
    //    individually waived (`MX` by A5, `#if defined(SEL)` by A5+A6).
    //    Diagnostic mode MUST prepend the refusing summary hazard so
    //    `blocking_hazards()` is non-empty and its first reason equals the
    //    exact `verdict` witness (`#ifndef MX` with merged `{MX, MY}`), while
    //    the inlined control certifies `Ok` with `a5={MX}` and `a6={SEL}`.
    let h_mxmy = "\
#ifndef MX
#define MX __attribute__((visibility(\"hidden\")))
#endif
#ifndef MY
#define MY __attribute__((visibility(\"default\")))
#endif
#if defined(SEL)
MY int a;
#else
MX int a;
#endif
";
    std::fs::write(dir.join("h_mxmy.h"), h_mxmy).unwrap();
    let unit_mxmy = "#include \"h_mxmy.h\"\nnamespace legacy { int stay(); }\n";
    let inlined_mxmy = format!("{h_mxmy}namespace legacy {{ int stay(); }}\n");
    let at_mxmy = before(unit_mxmy, "int stay();");
    let at_inlined_mxmy = before(&inlined_mxmy, "int stay();");
    let allow_mx_a6 =
        PlacementOptions::with_a5_allowlist(["MX"]).with_a6_observed_configurations(true);

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        // Check `ext.h` witness parity.
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], unit_ext, PpRecordScope::Full, |u| {
            let norm = u.at_opts(at_ext, &allow_ext1);
            let Err(R::ConditionalArmChangesScope { chain, arm }) = norm else {
                panic!("{compat} ext.h allow EXT1 must refuse: {norm:?}");
            };
            assert_eq!(chain, arm);
            let ext_fid = u.file("ext.h");
            assert_eq!(
                u.sm.offset_of(u.pp.cond(chain).hash),
                Some((ext_fid, u32::try_from(before(ext_h, "#ifndef EXT1")).unwrap())),
                "{compat} normal FirstRefusal witness must stay on earliest summary chain #ifndef EXT1"
            );
            let rep = u.hazards(at_ext, &allow_ext1);
            assert_hazards_verdict_equal("ext.h parity", norm.clone(), &rep);
            let expected_err = norm.unwrap_err();
            assert_eq!(rep.hazards.len(), 3, "{compat} ext.h summary + 2 per-chain:\n{rep}");
            assert!(rep.hazards[0].waived_by.is_empty());
            assert_eq!(rep.hazards[0].reason, expected_err);
            assert_eq!(
                rep.hazards[0].a5_macros,
                AssumedExternalMacros::Known(BTreeSet::from([
                    "EXT1".to_owned(),
                    "EXT2".to_owned(),
                ]))
            );
            assert!(!rep.hazards[1].waived_by.is_empty());
            assert_eq!(
                rep.hazards[1].a5_macros,
                AssumedExternalMacros::Known(BTreeSet::from(["EXT1".to_owned()]))
            );
            assert!(rep.hazards[2].waived_by.is_empty());
            assert_eq!(
                rep.hazards[2].a5_macros,
                AssumedExternalMacros::Known(BTreeSet::from(["EXT2".to_owned()]))
            );
        });

        // Check `either.h` `Ok` evidence parity.
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-UE_C1", "-UE_C2"],
            unit_either,
            PpRecordScope::Full,
            |u| {
                let norm = u.at_opts(at_either, &allow_ext1_a6).expect("either.h must certify");
                assert_eq!(norm.assumed_external_macros, AssumedExternalMacros::None);
                assert!(!norm.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
                assert!(
                    norm.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                );
                let waived: BTreeSet<String> = norm
                    .assumed_observed_arms
                    .known()
                    .expect("Known A6 receipt")
                    .iter()
                    .map(|t| match t {
                        WaivedArmTarget::ConditionalArm { condition_text, .. } => {
                            condition_text.clone()
                        }
                        WaivedArmTarget::SkippedInclude { include_text, .. } => {
                            include_text.clone()
                        }
                    })
                    .collect();
                assert_eq!(
                    waived,
                    BTreeSet::from(["#ifdef E_C1".to_owned(), "#ifdef E_C2".to_owned()])
                );
                let rep = u.hazards(at_either, &allow_ext1_a6);
                assert_eq!(rep.verdict, Ok(norm));
                assert_eq!(rep.blocking_hazards().count(), 0);
                assert_eq!(rep.hazards.len(), 2);
                assert!(
                    rep.hazards[0]
                        .waived_by
                        .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
                );
                assert!(
                    rep.hazards[1]
                        .waived_by
                        .contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                );
            },
        );

        // Check multi-header allowlist sweep parity.
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            unit_multi,
            PpRecordScope::Full,
            |u| {
                let policies = [
                    ("off", PlacementOptions::off(), 3usize),
                    ("a", PlacementOptions::with_a5_allowlist(["ND_A"]), 4usize),
                    ("ab", PlacementOptions::with_a5_allowlist(["ND_A", "ND_B"]), 4usize),
                    ("abc", PlacementOptions::with_a5_allowlist(["ND_A", "ND_B", "ND_C"]), 3usize),
                    ("all", PlacementOptions::with_a5_discover_all(), 3usize),
                ];
                for (tag, opts, expected_len) in &policies {
                    let norm = u.at_opts(at_multi, opts);
                    let rep = u.hazards(at_multi, opts);
                    assert_hazards_verdict_equal(&format!("multi_hdr {compat} {tag}"), norm, &rep);
                    assert_eq!(rep.hazards.len(), *expected_len, "{compat} {tag}:\n{rep}");
                }
            },
        );

        // Check `h_mxmy.h` summary refusal vs inlined control under `allow[MX] + A6`.
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-fkiln-pp-record-resolve-skipped"],
            unit_mxmy,
            PpRecordScope::Full,
            |u| {
                let norm = u.at_opts(at_mxmy, &allow_mx_a6);
                let Err(R::ConditionalArmChangesScope { chain, arm }) = norm else {
                    panic!("{compat} h_mxmy.h allow[MX]+A6 must refuse: {norm:?}");
                };
                assert_eq!(chain, arm);
                let hdr_fid = u.file("h_mxmy.h");
                assert_eq!(
                    u.sm.offset_of(u.pp.cond(chain).hash),
                    Some((hdr_fid, u32::try_from(before(h_mxmy, "#ifndef MX")).unwrap())),
                    "{compat} h_mxmy.h summary witness must be #ifndef MX"
                );
                let rep = u.hazards(at_mxmy, &allow_mx_a6);
                assert_hazards_verdict_equal("h_mxmy allow[MX]+A6", norm.clone(), &rep);
                let expected_err = norm.unwrap_err();
                assert_eq!(
                    rep.blocking_hazards().count(),
                    1,
                    "{compat} h_mxmy.h must expose the refusing summary as blocking:\n{rep}"
                );
                assert_eq!(rep.hazards[0].reason, expected_err);
                assert!(rep.hazards[0].waived_by.is_empty());
                assert_eq!(
                    rep.hazards[0].a5_macros,
                    AssumedExternalMacros::Known(BTreeSet::from([
                        "MX".to_owned(),
                        "MY".to_owned(),
                    ]))
                );
                assert!(
                    rep.hazards.len() >= 2
                        && rep.hazards[1..].iter().all(|h| !h.waived_by.is_empty()),
                    "{compat} h_mxmy.h per-chain entries follow the blocking summary:\n{rep}"
                );
            },
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-fkiln-pp-record-resolve-skipped"],
            &inlined_mxmy,
            PpRecordScope::Full,
            |u| {
                let norm = u
                    .at_opts(at_inlined_mxmy, &allow_mx_a6)
                    .expect("inlined MX/MY must certify under allow[MX]+A6");
                assert_eq!(
                    norm.assumed_external_macros,
                    AssumedExternalMacros::Known(BTreeSet::from(["MX".to_owned()]))
                );
                assert!(norm.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
                assert!(
                    norm.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                );
                let waived_conds: BTreeSet<String> = norm
                    .assumed_observed_arms
                    .known()
                    .expect("Known A6 receipt")
                    .iter()
                    .map(|t| match t {
                        WaivedArmTarget::ConditionalArm { condition_text, .. } => {
                            condition_text.clone()
                        }
                        WaivedArmTarget::SkippedInclude { include_text, .. } => {
                            include_text.clone()
                        }
                    })
                    .collect();
                assert_eq!(waived_conds, BTreeSet::from(["#if defined(SEL)".to_owned()]));
                let rep = u.hazards(at_inlined_mxmy, &allow_mx_a6);
                assert_hazards_verdict_equal("inlined MX/MY allow[MX]+A6", Ok(norm), &rep);
            },
        );
    }
}

/// WP-5294: `raising_site` distinguishes multiple hazards raised from the SAME
/// conditional chain at different mention sites (e.g. different A5 macro sets
/// `{OPEN_A, OPEN_B}` vs `{OPEN_A}` sharing one `#if !defined(OPEN_A)` opener)
/// while still collapsing duplicate identical call sites to their first site.
#[test]
fn wp5294_raising_site_distinguishes_same_chain_mentions() {
    let dir = scratch::scratch("wp5294-raising-site");
    let hdr = "\
#if !defined(OPEN_A)
#define OPEN_A 1
#endif
#if !defined(OPEN_B)
#define OPEN_B 2
#endif
#define USE_AB (OPEN_A + OPEN_B)
#define USE_A (OPEN_A + 0)
int first_use = USE_AB;
int second_use = USE_A;
int third_use = USE_A;
";
    std::fs::write(dir.join("attrs.h"), hdr).unwrap();
    let src = "#include \"attrs.h\"\nnamespace legacy { int stay(); }\n";
    let at_stay = before(src, "int stay();");
    let off = PlacementOptions::off();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
            let rep = u.hazards(at_stay, &off);
            assert_hazards_verdict_equal("raising_site", u.at_opts(at_stay, &off), &rep);
            assert_eq!(
                rep.hazards.len(),
                2,
                "{compat} expected 2 distinct payloads (third_use deduplicated):\n{rep}"
            );
            // Both share the EXACT same chain opener (`attrs.h:1`, `#if !defined(OPEN_A)`).
            assert_eq!(rep.hazards[0].chain_opener, rep.hazards[1].chain_opener);
            assert_eq!(rep.hazards[0].chain_opener.as_ref().unwrap().line, 1);
            // Different A5 macro sets (`{OPEN_A, OPEN_B}` vs `{OPEN_A}`).
            assert_eq!(
                rep.hazards[0].a5_macros,
                AssumedExternalMacros::Known(BTreeSet::from([
                    "OPEN_A".to_owned(),
                    "OPEN_B".to_owned(),
                ]))
            );
            assert_eq!(
                rep.hazards[1].a5_macros,
                AssumedExternalMacros::Known(BTreeSet::from(["OPEN_A".to_owned()]))
            );
            // Distinct `raising_site`s pointing at `USE_AB` (line 9) and `USE_A` (line 10).
            let r0 = rep.hazards[0].raising_site.as_ref().expect("raising_site 0");
            let r1 = rep.hazards[1].raising_site.as_ref().expect("raising_site 1");
            assert_ne!(r0, r1, "{compat} raising sites must distinguish the two mentions:\n{rep}");
            assert_eq!(r0.line, 9);
            assert_eq!(r1.line, 10);
            let rendered = format!("{rep}");
            assert!(
                rendered.contains("raised_at"),
                "{compat} Display must include raised_at when raising_site != chain_opener:\n{rendered}"
            );
        });
    }
}

/// WP-5294: `first_unknown_a5` (`A5UnknownContributor`) and `a5_unknown_macro`
/// report the FIRST unmerged leaf contributor of `A5Deps::Unknown` separately
/// from the cut's first blocking refusal, both when refused by an earlier
/// `Known` hazard and when certified `Ok` under `DiscoverAll`.
#[test]
fn wp5294_first_unknown_a5_attribution_separate_from_first_refusal() {
    let dir = scratch::scratch("wp5294-first-unknown-a5");

    // 1. Header where `KNOWN_FIRST` (line 1) is the first refusal, while
    //    `UNDEF_TARGET` (line 5) is the FIRST `Unknown(UndefRedefChain)`
    //    contributor, followed by `ALIAS_LATER` (`Unknown(MacroAlias)`).
    let unk_order_h = "\
#ifndef KNOWN_FIRST
#define KNOWN_FIRST 1
#endif
int k = KNOWN_FIRST;
#ifndef UNDEF_TARGET
#define UNDEF_TARGET 1
#endif
#undef UNDEF_TARGET
#define UNDEF_TARGET 2
int u = UNDEF_TARGET;
#define ALIAS_LATER KNOWN_FIRST
int a = ALIAS_LATER;
";
    std::fs::write(dir.join("unk_order.h"), unk_order_h).unwrap();
    let src_undef = "#include \"unk_order.h\"\nnamespace legacy { int stay(); }\n";
    let at_undef = before(src_undef, "int stay();");

    // 2. Header where `ALIAS_FIRST` is the first `Unknown(MacroAlias)` contributor.
    let alias_first_h = "\
#ifndef OPEN_BASE
#define OPEN_BASE 1
#endif
int base_v = OPEN_BASE;
#define ALIAS_FIRST OPEN_BASE
int alias_v = ALIAS_FIRST;
";
    std::fs::write(dir.join("alias_first.h"), alias_first_h).unwrap();
    let src_alias = "#include \"alias_first.h\"\nnamespace legacy { int stay(); }\n";
    let at_alias = before(src_alias, "int stay();");

    let off = PlacementOptions::off();
    let allow_other = PlacementOptions::with_a5_allowlist(["OTHER"]);
    let a5_all = PlacementOptions::with_a5_discover_all();

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            src_undef,
            PpRecordScope::Full,
            |u| {
                let hdr_fid = u.file("unk_order.h");
                for (tag, opts, expect_ok) in [
                    ("off", &off, false),
                    ("allow_other", &allow_other, false),
                    ("all", &a5_all, true),
                ] {
                    let rep = u.hazards(at_undef, opts);
                    assert_hazards_verdict_equal(
                        &format!("unk_order {compat} {tag}"),
                        u.at_opts(at_undef, opts),
                        &rep,
                    );
                    assert_eq!(rep.verdict.is_ok(), expect_ok);
                    if let Err(R::ConditionalArmChangesScope { chain, .. }) = rep.verdict {
                        // First refusal is on `KNOWN_FIRST` (line 1), NOT `UNDEF_TARGET`.
                        assert_eq!(
                            u.sm.offset_of(u.pp.cond(chain).hash),
                            Some((
                                hdr_fid,
                                u32::try_from(before(unk_order_h, "#ifndef KNOWN_FIRST")).unwrap()
                            ))
                        );
                    } else if let Ok(ev) = &rep.verdict {
                        assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::Unknown);
                    }
                    // `first_unknown_a5` blames `UNDEF_TARGET` BEFORE category merging!
                    let contrib: &A5UnknownContributor =
                        rep.first_unknown_a5.as_ref().expect("first_unknown_a5 must be present");
                    assert_eq!(contrib.reason, ExternalMacroUnknown::UndefRedefChain);
                    assert_eq!(contrib.macro_name.as_deref(), Some("UNDEF_TARGET"));
                    assert_eq!(contrib.chain_opener.as_ref().unwrap().line, 5);
                    assert_eq!(contrib.raising_site.as_ref().unwrap().line, 10);
                    // Per-hazard macro names match both `UNDEF_TARGET` and `ALIAS_LATER`.
                    assert_eq!(rep.hazards[1].a5_unknown_macro.as_deref(), Some("UNDEF_TARGET"));
                    assert_eq!(rep.hazards[2].a5_unknown_macro.as_deref(), Some("ALIAS_LATER"));
                    let rendered = format!("{rep}");
                    assert!(
                        rendered
                            .contains("first_unknown_a5: Unknown(undef-redef-chain: UNDEF_TARGET)"),
                        "{compat} {tag} Display missing first_unknown_a5:\n{rendered}"
                    );
                }
            },
        );

        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            src_alias,
            PpRecordScope::Full,
            |u| {
                let rep = u.hazards(at_alias, &off);
                assert_hazards_verdict_equal("alias_first", u.at_opts(at_alias, &off), &rep);
                let contrib = rep.first_unknown_a5.as_ref().expect("first_unknown_a5");
                assert_eq!(contrib.reason, ExternalMacroUnknown::MacroAlias);
                assert_eq!(contrib.macro_name.as_deref(), Some("ALIAS_FIRST"));
                assert_eq!(contrib.raising_site.as_ref().unwrap().line, 6);
                let rendered = format!("{rep}");
                assert!(rendered.contains("first_unknown_a5: Unknown(macro-alias: ALIAS_FIRST)"));
            },
        );
    }
}

/// WP-5294 + WP-5277: Unified checker keeps `R4_CONDITIONAL_LAST_MEMBER`
/// waivers in sync between `placement_admissible_with_options` and
/// `placement_hazards` / `placement_hazards_in` at compat 19 and 22.
#[test]
fn wp5294_wp5277_conditional_last_member_parity() {
    let dir = scratch::scratch("wp5294-wp5277-parity");
    let src = "\
#ifdef ALT
#define DECL int y();
#else
#define DECL int z();
#endif
namespace ns { int x; DECL /*edge*/ }
";
    let at_edge = after(src, "DECL /*edge*/") - " /*edge*/".len();
    let off = PlacementOptions::off();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for flag in ["-UALT", "-DALT"] {
            with_front_end(dir.as_ref(), compat, &[flag], src, PpRecordScope::Full, |u| {
                let ns = u.ns("ns");
                let rep = u.hazards(at_edge, &off);
                assert_hazards_verdict_equal(
                    &format!("wp5277 {compat} {flag}"),
                    u.at_opts(at_edge, &off),
                    &rep,
                );
                let ev = rep.verdict.as_ref().expect("WP-5277 must certify");
                assert!(ev.assumptions.contains(PlacementAssumptions::R4_CONDITIONAL_LAST_MEMBER));
                assert_eq!(rep.blocking_hazards().count(), 0);
                assert!(
                    rep.waived_hazards().any(|h| {
                        h.rule == PlacementHazardRule::R4H3GapMacro
                            && h.waived_by
                                .contains(PlacementAssumptions::R4_CONDITIONAL_LAST_MEMBER)
                            && h.raising_site.is_some()
                    }),
                    "{compat} {flag} expected waived R4_CONDITIONAL_LAST_MEMBER hazard:\n{rep}"
                );
                let rep_in = u.hazards_in(at_edge, ns, &off);
                assert_hazards_verdict_equal(
                    &format!("wp5277 scoped {compat} {flag}"),
                    u.at_in_opts(at_edge, ns, &off),
                    &rep_in,
                );
            });
        }
    }
}

/// Inserts a marker declaration at `offset` (under the newline-on-each-side
/// paste contract) with `extra_args`, verifies compilation with Clang and kiln,
/// and checks that the pasted declaration's lexical parent is `expected_opening`.
#[allow(clippy::too_many_arguments)]
fn assert_paste_lands_in_opening_with_args(
    dir: &std::path::Path,
    clangs: &[&str],
    compat: &str,
    extra_args: &[&str],
    src: &str,
    offset: usize,
    expected_opening: Option<&str>,
    ctx: &str,
) {
    let mut edited = src.to_owned();
    edited.insert_str(offset, "\nint wp5283_paste_marker;\n");
    for &cc in clangs {
        compile_with_clang(cc, dir, &edited, extra_args);
    }
    with_front_end(dir, compat, extra_args, &edited, PpRecordScope::Structure, |u| {
        let marker = u.decl("wp5283_paste_marker");
        let parent = u.ast.decls.lexical_ctx(marker);
        if let Some(expected_name) = expected_opening {
            assert_eq!(
                u.name(parent),
                Some(expected_name),
                "{ctx} @{offset}: pasted marker landed in wrong opening\n{edited}"
            );
        } else {
            assert_eq!(
                parent,
                Some(u.ast.tu),
                "{ctx} @{offset}: pasted marker expected TU parent\n{edited}"
            );
        }
    });
}

/// WP-5283: An offset at `#` of any live non-continuing, non-closing
/// preprocessing directive preceded by leading Phase-2 line splices (`#define`,
/// `#undef`, `#include`, `#pragma`, `#line`, null `#`, `#if`, `#ifdef`,
/// `#ifndef`) is admitted across all splice spellings (`\<NL>`, `\<CR><NL>`,
/// trailing horizontal whitespace before NL, and chained `\<NL>\<NL>`), matching
/// unspliced `#` and Clang 19/22 paste semantics.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5283_spliced_live_directives_and_splice_spellings() {
    let dir = scratch::scratch("wp5283-spliced-live-directives");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    std::fs::write(dir.join("h.h"), "void from_h();\n").unwrap();
    std::fs::write(dir.join("empty.h"), "").unwrap();
    std::fs::write(dir.join("start.h"), "int first;\nint split =\n").unwrap();
    std::fs::write(
        dir.join("h_hazard.h"),
        "#ifdef ALT\nnamespace shifted {\n#endif\nvoid from_hz();\n",
    )
    .unwrap();

    // All live directive kinds after a leading line splice (`\<NL>`).
    let dir_define = "namespace ns {\nvoid f();\n\\\n#define M 1\n}\n";
    let dir_define_sof = "\\\n#define M 1\nnamespace ns { void f(); }\n";
    let dir_undef = "#define M 1\nnamespace ns {\nvoid f();\n\\\n#undef M\n}\n";
    let dir_include = "namespace ns {\nvoid f();\n\\\n#include \"h.h\"\n}\n";
    let dir_include_empty = "namespace ns {\nvoid f();\n\\\n#include \"empty.h\"\n}\n";
    let dir_include_split = "namespace ns {\n\\\n#include \"start.h\"\n3;\n}\n";
    let dir_include_hazard = "namespace ns {\nvoid f();\n\\\n#include \"h_hazard.h\"\n}\n";
    let dir_pragma = concat!(
        "namespace ns {\nvoid f();\n\\\n#pragma clang diagnostic push\n",
        "#pragma clang diagnostic pop\n}\n",
    );
    let dir_line = "namespace ns {\nvoid f();\n\\\n#line 100\n}\n";
    let dir_null = "namespace ns {\nvoid f();\n\\\n#\n}\n";
    let dir_digraph = "namespace ns {\nvoid f();\n\\\n%:define M 1\n}\n";
    let dir_if = "namespace ns {\nvoid f();\n\\\n#if 1\nvoid g();\n#endif\n}\n";
    let dir_if_zero = "namespace ns {\nvoid f();\n\\\n#if 0\nvoid dead();\n#endif\n}\n";
    let dir_ifdef = "namespace ns {\nvoid f();\n\\\n#ifdef ALT\nvoid g();\n#endif\n}\n";
    let dir_if_not_def = "namespace ns {\nvoid f();\n\\\n#ifndef ALT\nvoid g();\n#endif\n}\n";

    // Splice spellings before `#define`: CRLF, spaces, tab+space, indented, chained double.
    let sp_crlf = "namespace ns {\r\nvoid f();\r\n\\\r\n#define M 1\r\n}\r\n";
    let sp_spaces = "namespace ns {\nvoid f();\n\\  \n#define M 1\n}\n";
    let sp_tab = "namespace ns {\nvoid f();\n\\\t \n#define M 1\n}\n";
    let sp_indented = "namespace ns {\nvoid f();\n   \\\n#define M 1\n}\n";
    let sp_double = "namespace ns {\nvoid f();\n\\\n\\\n#define M 1\n}\n";

    for src in [
        dir_define,
        dir_define_sof,
        dir_undef,
        dir_include,
        dir_include_empty,
        dir_include_split,
        dir_pragma,
        dir_line,
        dir_null,
        dir_digraph,
        dir_if,
        dir_if_zero,
        sp_crlf,
        sp_spaces,
        sp_tab,
        sp_indented,
        sp_double,
    ] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &[]);
        }
    }
    for &cc in &clangs {
        compile_with_clang(cc, dir.as_ref(), dir_include_hazard, &["-UALT"]);
    }
    for src in [dir_ifdef, dir_if_not_def] {
        for flag in ["-UALT", "-DALT"] {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), src, &[flag]);
            }
        }
    }

    // Verify exact byte positions on the primary `#define` repro.
    assert_eq!(dir_define.as_bytes()[25], b'\\');
    assert_eq!(dir_define.as_bytes()[27], b'#');

    // Simple end-of-opening cases (prev = Some("f"), next = None).
    let simple_cases: &[(&str, &str, &str)] = &[
        ("define", dir_define, "#define"),
        ("undef", dir_undef, "#undef"),
        ("include_empty", dir_include_empty, "#include"),
        ("pragma", dir_pragma, "#pragma"),
        ("line", dir_line, "#line"),
        ("null", dir_null, "#\n"),
        ("digraph", dir_digraph, "%:define"),
        ("if_zero", dir_if_zero, "#if 0"),
    ];

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            for &(label, src, needle) in simple_cases {
                with_front_end(dir.as_ref(), compat, &[], src, scope, |u| {
                    let ns = u.ns("ns");
                    let hash = before(src, needle);
                    let bs = hash - 2;
                    let ctx = format!("{label} {compat} {scope:?}");
                    assert_eq!(src.as_bytes()[bs], b'\\', "{ctx}");
                    for ok_off in [bs, hash] {
                        assert_opening_end_admitted(
                            &u,
                            ok_off,
                            ns,
                            &[ns],
                            Some("f"),
                            Some(DeclKind::Function),
                            &ctx,
                        );
                    }
                    assert_eq!(u.at(bs + 1), Err(R::UnknownText), "{ctx} inside splice");
                    assert_eq!(u.at_in(bs + 1, ns), Err(R::UnknownText), "{ctx} inside splice");
                    if needle != "#\n" {
                        assert_eq!(u.at(hash + 1), Err(R::InsideDirective), "{ctx} after hash");
                        assert_eq!(
                            u.at_in(hash + 1, ns),
                            Err(R::InsideDirective),
                            "{ctx} after hash"
                        );
                    }
                });
            }

            // Start-of-file spliced `#define`.
            with_front_end(dir.as_ref(), compat, &[], dir_define_sof, scope, |u| {
                let ctx = format!("define_sof {compat} {scope:?}");
                for ok_off in [0usize, 2] {
                    let p = u.at(ok_off).unwrap_or_else(|e| panic!("{ctx} @{ok_off}: {e:?}"));
                    assert_eq!(p.opening, u.ast.tu, "{ctx} @{ok_off}");
                    assert_eq!(p.prev, None, "{ctx} @{ok_off}");
                    assert_eq!(u.name(p.next), Some("ns"), "{ctx} @{ok_off}");
                }
                assert_eq!(u.at(1), Err(R::UnknownText), "{ctx} inside splice");
                assert_eq!(u.at(3), Err(R::InsideDirective), "{ctx} after hash");
            });

            // Spliced `#include` with members (`prev = f, next = from_h`).
            with_front_end(dir.as_ref(), compat, &[], dir_include, scope, |u| {
                let ns = u.ns("ns");
                let hash = before(dir_include, "#include");
                let bs = hash - 2;
                let ctx = format!("include {compat} {scope:?}");
                for ok_off in [bs, hash] {
                    let p = u.at(ok_off).unwrap_or_else(|e| panic!("{ctx} @{ok_off}: {e:?}"));
                    assert_eq!(p.opening, ns, "{ctx} @{ok_off}");
                    assert_eq!(u.name(p.prev), Some("f"), "{ctx} @{ok_off}");
                    assert_eq!(u.name(p.next), Some("from_h"), "{ctx} @{ok_off}");
                    assert_eq!(u.at_in(ok_off, ns), Ok(p), "{ctx} @{ok_off} outer=ns");
                }
                assert_eq!(u.at(bs + 1), Err(R::UnknownText), "{ctx} inside splice");
                assert_eq!(u.at(hash + 1), Err(R::InsideDirective), "{ctx} after hash");
            });

            // Spliced `#include` sharing a split declaration (`prev = None, next = first`).
            with_front_end(dir.as_ref(), compat, &[], dir_include_split, scope, |u| {
                let ns = u.ns("ns");
                let hash = before(dir_include_split, "#include");
                let bs = hash - 2;
                let ctx = format!("include_split {compat} {scope:?}");
                for ok_off in [bs, hash] {
                    let p = u.at(ok_off).unwrap_or_else(|e| panic!("{ctx} @{ok_off}: {e:?}"));
                    assert_eq!(p.opening, ns, "{ctx} @{ok_off}");
                    assert_eq!(p.prev, None, "{ctx} @{ok_off}");
                    assert_eq!(u.name(p.next), Some("first"), "{ctx} @{ok_off}");
                    assert_eq!(u.at_in(ok_off, ns), Ok(p), "{ctx} @{ok_off} outer=ns");
                }
                assert_eq!(u.at(bs + 1), Err(R::UnknownText), "{ctx} inside splice");
                assert_eq!(u.at(hash + 1), Err(R::NotMemberBoundary), "{ctx} after hash");
            });

            // Spliced `#include` whose header contains an unpaired conditional scope hazard:
            // `#` sits BEFORE the inclusion (admitted), while after the inclusion refuses.
            with_front_end(dir.as_ref(), compat, &["-UALT"], dir_include_hazard, scope, |u| {
                let ns = u.ns("ns");
                let hash = before(dir_include_hazard, "#include");
                let bs = hash - 2;
                let after_inc = after(dir_include_hazard, "#include \"h_hazard.h\"\n");
                let ctx = format!("include_hazard -UALT {compat} {scope:?}");
                for ok_off in [bs, hash] {
                    let p = u.at(ok_off).unwrap_or_else(|e| panic!("{ctx} @{ok_off}: {e:?}"));
                    assert_eq!(p.opening, ns, "{ctx} @{ok_off}");
                    assert_eq!(u.name(p.prev), Some("f"), "{ctx} @{ok_off}");
                    assert_eq!(u.name(p.next), Some("from_hz"), "{ctx} @{ok_off}");
                    assert_eq!(u.at_in(ok_off, ns), Ok(p), "{ctx} @{ok_off} outer=ns");
                }
                assert!(
                    matches!(u.at(after_inc), Err(R::ConditionalArmChangesScope { .. })),
                    "{ctx} after_inc: got {:?}",
                    u.at(after_inc)
                );
                assert!(
                    matches!(u.at_in(after_inc, ns), Err(R::ConditionalArmChangesScope { .. })),
                    "{ctx} after_inc outer=ns: got {:?}",
                    u.at_in(after_inc, ns)
                );
            });

            // Spliced opening conditionals: `#if`, `#ifdef`, `#ifndef`.
            with_front_end(dir.as_ref(), compat, &[], dir_if, scope, |u| {
                let ns = u.ns("ns");
                let hash = before(dir_if, "#if 1");
                let bs = hash - 2;
                let ctx = format!("dir_if {compat} {scope:?}");
                for ok_off in [bs, hash] {
                    let p = u.at(ok_off).unwrap_or_else(|e| panic!("{ctx} @{ok_off}: {e:?}"));
                    assert_eq!(p.opening, ns, "{ctx} @{ok_off}");
                    assert_eq!(u.name(p.prev), Some("f"), "{ctx} @{ok_off}");
                    assert_eq!(u.name(p.next), Some("g"), "{ctx} @{ok_off}");
                    assert_eq!(u.at_in(ok_off, ns), Ok(p), "{ctx} @{ok_off} outer=ns");
                }
                assert_eq!(u.at(bs + 1), Err(R::UnknownText), "{ctx} inside splice");
                assert_eq!(u.at(hash + 1), Err(R::InsideDirective), "{ctx} after hash");
            });
            for (label, src, needle, flag, want_next) in [
                ("ifdef_u", dir_ifdef, "#ifdef", "-UALT", None),
                ("ifdef_d", dir_ifdef, "#ifdef", "-DALT", Some("g")),
                ("ifndef_u", dir_if_not_def, "#ifndef", "-UALT", Some("g")),
                ("ifndef_d", dir_if_not_def, "#ifndef", "-DALT", None),
            ] {
                with_front_end(dir.as_ref(), compat, &[flag], src, scope, |u| {
                    let ns = u.ns("ns");
                    let hash = before(src, needle);
                    let bs = hash - 2;
                    let ctx = format!("{label} {compat} {scope:?}");
                    for ok_off in [bs, hash] {
                        let p = u.at(ok_off).unwrap_or_else(|e| panic!("{ctx} @{ok_off}: {e:?}"));
                        assert_eq!(p.opening, ns, "{ctx} @{ok_off}");
                        assert_eq!(u.name(p.prev), Some("f"), "{ctx} @{ok_off}");
                        assert_eq!(u.name(p.next), want_next, "{ctx} @{ok_off}");
                        assert_eq!(u.at_in(ok_off, ns), Ok(p), "{ctx} @{ok_off} outer=ns");
                    }
                    assert_eq!(u.at(bs + 1), Err(R::UnknownText), "{ctx} inside splice");
                    assert_eq!(u.at(hash + 1), Err(R::InsideDirective), "{ctx} after hash");
                });
            }

            // All splice spellings before `#define`: CRLF, spaces, tab+space, indented, double.
            for (label, src) in [
                ("sp_crlf", sp_crlf),
                ("sp_spaces", sp_spaces),
                ("sp_tab", sp_tab),
                ("sp_indented", sp_indented),
            ] {
                with_front_end(dir.as_ref(), compat, &[], src, scope, |u| {
                    let ns = u.ns("ns");
                    let bs = before(src, "\\");
                    let hash = before(src, "#define");
                    let ctx = format!("{label} {compat} {scope:?}");
                    for ok_off in [bs, hash] {
                        assert_opening_end_admitted(
                            &u,
                            ok_off,
                            ns,
                            &[ns],
                            Some("f"),
                            Some(DeclKind::Function),
                            &ctx,
                        );
                    }
                    for bad in (bs + 1)..hash {
                        assert_eq!(u.at(bad), Err(R::UnknownText), "{ctx} @{bad}");
                        assert_eq!(u.at_in(bad, ns), Err(R::UnknownText), "{ctx} @{bad}");
                    }
                    assert_eq!(u.at(hash + 1), Err(R::InsideDirective), "{ctx} after hash");
                });
            }
            with_front_end(dir.as_ref(), compat, &[], sp_double, scope, |u| {
                let ns = u.ns("ns");
                let bs1 = before(sp_double, "\\\n\\\n#define");
                let bs2 = bs1 + 2;
                let hash = before(sp_double, "#define");
                let ctx = format!("sp_double {compat} {scope:?}");
                for ok_off in [bs1, bs2, hash] {
                    assert_opening_end_admitted(
                        &u,
                        ok_off,
                        ns,
                        &[ns],
                        Some("f"),
                        Some(DeclKind::Function),
                        &ctx,
                    );
                }
                for bad in [bs1 + 1, bs2 + 1] {
                    assert_eq!(u.at(bad), Err(R::UnknownText), "{ctx} @{bad}");
                    assert_eq!(u.at_in(bad, ns), Err(R::UnknownText), "{ctx} @{bad}");
                }
                assert_eq!(u.at(hash + 1), Err(R::InsideDirective), "{ctx} after hash");
            });
        }

        // Differential paste round-trips against Clang 19 & 22 and kiln at both `\` and `#`.
        for (label, src, needle, expected_ns) in [
            ("define", dir_define, "#define", Some("ns")),
            ("define_sof", dir_define_sof, "#define", None),
            ("undef", dir_undef, "#undef", Some("ns")),
            ("include", dir_include, "#include", Some("ns")),
            ("pragma", dir_pragma, "#pragma", Some("ns")),
            ("line", dir_line, "#line", Some("ns")),
            ("null", dir_null, "#\n", Some("ns")),
            ("digraph", dir_digraph, "%:define", Some("ns")),
            ("if", dir_if, "#if", Some("ns")),
            ("if_zero", dir_if_zero, "#if 0", Some("ns")),
            ("sp_crlf", sp_crlf, "#define", Some("ns")),
            ("sp_spaces", sp_spaces, "#define", Some("ns")),
            ("sp_tab", sp_tab, "#define", Some("ns")),
            ("sp_indented", sp_indented, "#define", Some("ns")),
            ("sp_double", sp_double, "#define", Some("ns")),
        ] {
            let bs = before(src, "\\");
            let hash = before(src, needle);
            for (tag, off) in [("bs", bs), ("hash", hash)] {
                assert_paste_lands_in_opening_with_args(
                    dir.as_ref(),
                    &clangs,
                    compat,
                    &[],
                    src,
                    off,
                    expected_ns,
                    &format!("paste {label} {tag} {compat}"),
                );
            }
        }
        assert_paste_lands_in_opening_with_args(
            dir.as_ref(),
            &clangs,
            compat,
            &["-UALT"],
            dir_include_hazard,
            before(dir_include_hazard, "#include"),
            Some("ns"),
            &format!("paste include_hazard -UALT {compat}"),
        );
        for flag in ["-UALT", "-DALT"] {
            assert_paste_lands_in_opening_with_args(
                dir.as_ref(),
                &clangs,
                compat,
                &[flag],
                dir_ifdef,
                before(dir_ifdef, "#ifdef"),
                Some("ns"),
                &format!("paste ifdef {flag} {compat}"),
            );
            assert_paste_lands_in_opening_with_args(
                dir.as_ref(),
                &clangs,
                compat,
                &[flag],
                dir_if_not_def,
                before(dir_if_not_def, "#ifndef"),
                Some("ns"),
                &format!("paste ifndef {flag} {compat}"),
            );
        }
    }
}

/// WP-5283: Negative controls and WP-5217 `-UALT`/`-DALT` spliced conditional
/// pins — spliced continuing/closing conditionals (`#else`, `#elif`, `#elifdef`,
/// `#elifndef`, `#endif`) keep refusing at `#`, spliced directives inside
/// inactive arms keep refusing as `SkippedGroup`, and spliced non-neutral
/// WP-5217 chains preserve scope-change refusal while admitting `#` of a
/// spliced opening `#ifndef`.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5283_spliced_conditionals_wp5217_and_negatives() {
    let dir = scratch::scratch("wp5283-spliced-negatives");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");

    std::fs::write(dir.join("h.h"), "void from_h();\n").unwrap();

    // 1. All 5 spliced continuing/closing conditional directives (under both `-UALT` & `-DALT`).
    let s_endif = "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#endif\n}\n";
    let s_else =
        "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#else\nvoid h();\n#endif\n}\n";
    let s_elif =
        "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#elif 1\nvoid h();\n#endif\n}\n";
    let s_elifdef = concat!(
        "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n",
        "\\\n#elifdef ALT2\nvoid h();\n#endif\n}\n",
    );
    let s_elif_not_def = concat!(
        "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n",
        "\\\n#elifndef ALT2\nvoid h();\n#endif\n}\n",
    );
    let s_endif_indented = "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n   \\\n#endif\n}\n";
    let s_endif_comment = "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#/*c*/endif\n}\n";
    let s_endif_spliced_kw =
        "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#\\\nendif\n}\n";
    let s_endif_digraph = "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n%:endif\n}\n";
    let closing_cases: &[(&str, &str, &str)] = &[
        ("s_endif", s_endif, "#endif"),
        ("s_else", s_else, "#else"),
        ("s_elif", s_elif, "#elif 1"),
        ("s_elifdef", s_elifdef, "#elifdef"),
        ("s_elifndef", s_elif_not_def, "#elifndef"),
        ("s_endif_indented", s_endif_indented, "#endif"),
        ("s_endif_comment", s_endif_comment, "#/*c*/endif"),
        ("s_endif_spliced_kw", s_endif_spliced_kw, "#\\\nendif"),
        ("s_endif_digraph", s_endif_digraph, "%:endif"),
    ];

    // 2. WP-5217 non-neutral chains under both `-UALT` and `-DALT`:
    //    (a) spliced closing `#endif`s (refuse `#` as `InsideDirective`, `other` as scope hazard);
    //    (b) spliced opening `#ifndef ALT` (admits `#` in both configs, refuses `other`).
    let wp5217_spliced_close = concat!(
        "namespace legacy {\n  void keep1();\n#ifndef ALT\n  void keep2();\n",
        "#else\n  void keep2_alt();\n  namespace shifted {\n\\\n#endif\n",
        "  void other();\n#ifdef ALT\n  }\n\\\n#endif\n}\n",
    );
    let wp5217_spliced_open = concat!(
        "namespace legacy {\n  void keep1();\n\\\n#ifndef ALT\n  void keep2();\n",
        "#else\n  void keep2_alt();\n  namespace shifted {\n#endif\n",
        "  void other();\n#ifdef ALT\n  }\n#endif\n}\n",
    );

    // 3. Spliced directives inside an inactive arm (`#if 0` and `#ifdef ALT` with `-UALT`).
    let inactive_if0 = concat!(
        "namespace ns {\nvoid f();\n#if 0\n",
        "\\\n#define DEAD 1\n\\\n#include \"h.h\"\n\\\n#if 1\n#endif\n",
        "#endif\n}\n",
    );
    let inactive_ifdef = concat!(
        "namespace ns {\nvoid f();\n#ifdef ALT\n",
        "\\\n#define DEAD 1\n\\\n#include \"h.h\"\n",
        "#endif\n}\n",
    );

    // 4. Mid-token splice and line-comment splice running into `#define`.
    let mid_token = "namespace ns { vo\\\nid f(); }\n";
    let comment_spliced_dir = "namespace ns {\nvoid f();\n// c\\\n#define M 1\n}\n";

    for &(_, src, _) in closing_cases {
        for flag in ["-UALT", "-DALT"] {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), src, &[flag]);
            }
        }
    }
    for src in [wp5217_spliced_close, wp5217_spliced_open, inactive_ifdef] {
        for flag in ["-UALT", "-DALT"] {
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), src, &[flag]);
            }
        }
    }
    for src in [inactive_if0, mid_token, comment_spliced_dir] {
        for &cc in &clangs {
            compile_with_clang(cc, dir.as_ref(), src, &[]);
        }
    }

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for scope in [PpRecordScope::Structure, PpRecordScope::Full] {
            // 1. Spliced continuing/closing conditionals: refused at `#` under `-UALT` & `-DALT`.
            for &(label, src, needle) in closing_cases {
                let hash = before(src, needle);
                let bs = hash - 2;
                assert_eq!(src.as_bytes()[bs], b'\\', "{label}");
                for flag in ["-UALT", "-DALT"] {
                    with_front_end(dir.as_ref(), compat, &[flag], src, scope, |u| {
                        let ns = u.ns("ns");
                        let ctx = format!("{label} {flag} {compat} {scope:?}");
                        if flag == "-UALT" {
                            assert_eq!(u.at(bs), Err(R::SkippedGroup), "{ctx} bs");
                            assert_eq!(u.at_in(bs, ns), Err(R::SkippedGroup), "{ctx} bs outer");
                        }
                        for bad in [bs + 1, hash] {
                            assert_eq!(u.at(bad), Err(R::InsideDirective), "{ctx} @{bad}");
                            assert_eq!(
                                u.at_in(bad, ns),
                                Err(R::InsideDirective),
                                "{ctx} @{bad} outer"
                            );
                        }
                    });
                }
            }

            // 2a. WP-5217 non-neutral chain with spliced closing `#endif`s (`-UALT` & `-DALT`).
            for flag in ["-UALT", "-DALT"] {
                with_front_end(dir.as_ref(), compat, &[flag], wp5217_spliced_close, scope, |u| {
                    let legacy = u.ns("legacy");
                    let first_hash = before(wp5217_spliced_close, "#endif");
                    let second_hash = wp5217_spliced_close.rfind("#endif").unwrap();
                    let at_other = before(wp5217_spliced_close, "void other();");
                    let ctx = format!("wp5217_close {flag} {compat} {scope:?}");
                    for hash in [first_hash, second_hash] {
                        assert_eq!(u.at(hash), Err(R::InsideDirective), "{ctx} @{hash}");
                        assert_eq!(
                            u.at_in(hash, legacy),
                            Err(R::InsideDirective),
                            "{ctx} @{hash} outer"
                        );
                    }
                    assert!(
                        matches!(u.at(at_other), Err(R::ConditionalArmChangesScope { .. })),
                        "{ctx} other: got {:?}",
                        u.at(at_other)
                    );
                    assert!(
                        matches!(
                            u.at_in(at_other, legacy),
                            Err(R::ConditionalArmChangesScope { .. })
                        ),
                        "{ctx} other outer: got {:?}",
                        u.at_in(at_other, legacy)
                    );
                });
            }

            // 2b. WP-5217 non-neutral chain with spliced opening `#ifndef ALT` (`-UALT` & `-DALT`).
            for flag in ["-UALT", "-DALT"] {
                with_front_end(dir.as_ref(), compat, &[flag], wp5217_spliced_open, scope, |u| {
                    let legacy = u.ns("legacy");
                    let hash = before(wp5217_spliced_open, "#ifndef ALT");
                    let bs = hash - 2;
                    let at_other = before(wp5217_spliced_open, "void other();");
                    let ctx = format!("wp5217_open {flag} {compat} {scope:?}");
                    for ok_off in [bs, hash] {
                        let p = u.at(ok_off).unwrap_or_else(|e| panic!("{ctx} @{ok_off}: {e:?}"));
                        assert_eq!(p.opening, legacy, "{ctx} @{ok_off}");
                        assert_eq!(u.name(p.prev), Some("keep1"), "{ctx} @{ok_off}");
                        assert_eq!(u.at_in(ok_off, legacy), Ok(p), "{ctx} @{ok_off} outer");
                    }
                    assert_eq!(u.at(bs + 1), Err(R::UnknownText), "{ctx} inside splice");
                    assert_eq!(u.at(hash + 1), Err(R::InsideDirective), "{ctx} after hash");
                    assert!(
                        matches!(u.at(at_other), Err(R::ConditionalArmChangesScope { .. })),
                        "{ctx} other: got {:?}",
                        u.at(at_other)
                    );
                });
            }

            // 3. Spliced directives inside inactive arms stay `SkippedGroup`.
            with_front_end(dir.as_ref(), compat, &[], inactive_if0, scope, |u| {
                let ns = u.ns("ns");
                let ctx = format!("inactive_if0 {compat} {scope:?}");
                for needle in ["#define", "#include", "#if 1"] {
                    let hash = before(inactive_if0, needle);
                    for off in [hash - 2, hash - 1, hash] {
                        assert_eq!(u.at(off), Err(R::SkippedGroup), "{ctx} {needle} @{off}");
                        assert_eq!(
                            u.at_in(off, ns),
                            Err(R::SkippedGroup),
                            "{ctx} {needle} @{off} outer"
                        );
                    }
                }
            });
            with_front_end(dir.as_ref(), compat, &["-UALT"], inactive_ifdef, scope, |u| {
                let ns = u.ns("ns");
                let ctx = format!("inactive_ifdef {compat} {scope:?}");
                for needle in ["#define", "#include"] {
                    let hash = before(inactive_ifdef, needle);
                    for off in [hash - 2, hash - 1, hash] {
                        assert_eq!(u.at(off), Err(R::SkippedGroup), "{ctx} {needle} @{off}");
                        assert_eq!(
                            u.at_in(off, ns),
                            Err(R::SkippedGroup),
                            "{ctx} {needle} @{off} outer"
                        );
                    }
                }
            });

            // 4. Mid-token splice and spliced `//` comment running into `#define`.
            with_front_end(dir.as_ref(), compat, &[], mid_token, scope, |u| {
                let ns = u.ns("ns");
                let at_i = before(mid_token, "id f();");
                assert_eq!(u.at(at_i), Err(R::NotMemberBoundary));
                assert_eq!(u.at_in(at_i, ns), Err(R::NotMemberBoundary));
            });
            with_front_end(dir.as_ref(), compat, &[], comment_spliced_dir, scope, |u| {
                let ns = u.ns("ns");
                let bs = before(comment_spliced_dir, "\\\n#define");
                let hash = before(comment_spliced_dir, "#define");
                for off in [bs, bs + 1, hash] {
                    assert_eq!(u.at(off), Err(R::InsideComment));
                    assert_eq!(u.at_in(off, ns), Err(R::InsideComment));
                }
            });
        }

        // Clang 19 & 22 paste round-trip on WP-5217 spliced `#ifndef ALT` under both configs.
        for flag in ["-UALT", "-DALT"] {
            assert_paste_lands_in_opening_with_args(
                dir.as_ref(),
                &clangs,
                compat,
                &[flag],
                wp5217_spliced_open,
                before(wp5217_spliced_open, "#ifndef ALT"),
                Some("legacy"),
                &format!("paste wp5217_open {flag} {compat}"),
            );
        }
    }
}

/// WP-5283: Exhaustive every-byte-offset differential paste sweep across
/// spliced directives, conditionals (`-UALT`/`-DALT`), inactive arms, and
/// splice spellings against `clang++-19` and `clang++-22`: every admitted
/// offset compiles cleanly under both Clangs and lands in the exact predicted
/// lexical opening, with zero false admissions.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5283_every_offset_differential_paste_sweep() {
    let dir = scratch::scratch("wp5283-every-offset-sweep");
    let clangs: Vec<&str> = ["clang++-19", "clang++-22"]
        .into_iter()
        .filter(|cc| std::process::Command::new(cc).arg("--version").output().is_ok())
        .collect();
    assert!(!clangs.is_empty(), "expected clang++-19 or clang++-22 on PATH");
    std::fs::write(dir.join("h.h"), "void from_h();\n").unwrap();

    let cases: &[(&str, &str, &[&str])] = &[
        ("define", "namespace ns {\nvoid f();\n\\\n#define M 1\n}\n", &[]),
        ("undef", "#define M 1\nnamespace ns {\nvoid f();\n\\\n#undef M\n}\n", &[]),
        ("include", "namespace ns {\nvoid f();\n\\\n#include \"h.h\"\n}\n", &[]),
        ("pragma", "namespace ns {\nvoid f();\n\\\n#pragma once\n}\n", &[]),
        ("line", "namespace ns {\nvoid f();\n\\\n#line 100\n}\n", &[]),
        ("null", "namespace ns {\nvoid f();\n\\\n#\n}\n", &[]),
        ("digraph_define", "namespace ns {\nvoid f();\n\\\n%:define M 1\n}\n", &[]),
        ("if1", "namespace ns {\nvoid f();\n\\\n#if 1\nvoid g();\n#endif\n}\n", &[]),
        ("if0", "namespace ns {\nvoid f();\n\\\n#if 0\nvoid g();\n#endif\n}\n", &[]),
        (
            "ifdef_u",
            "namespace ns {\nvoid f();\n\\\n#ifdef ALT\nvoid g();\n#endif\n}\n",
            &["-UALT"],
        ),
        (
            "ifdef_d",
            "namespace ns {\nvoid f();\n\\\n#ifdef ALT\nvoid g();\n#endif\n}\n",
            &["-DALT"],
        ),
        (
            "ifndef_u",
            "namespace ns {\nvoid f();\n\\\n#ifndef ALT\nvoid g();\n#endif\n}\n",
            &["-UALT"],
        ),
        (
            "ifndef_d",
            "namespace ns {\nvoid f();\n\\\n#ifndef ALT\nvoid g();\n#endif\n}\n",
            &["-DALT"],
        ),
        ("crlf", "namespace ns {\r\nvoid f();\r\n\\\r\n#define M 1\r\n}\r\n", &[]),
        ("spaces", "namespace ns {\nvoid f();\n\\  \n#define M 1\n}\n", &[]),
        ("tab", "namespace ns {\nvoid f();\n\\\t \n#define M 1\n}\n", &[]),
        ("indented", "namespace ns {\nvoid f();\n   \\\n#define M 1\n}\n", &[]),
        ("double", "namespace ns {\nvoid f();\n\\\n\\\n#define M 1\n}\n", &[]),
        (
            "close_endif_u",
            "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#endif\n}\n",
            &["-UALT"],
        ),
        (
            "close_endif_d",
            "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#endif\n}\n",
            &["-DALT"],
        ),
        (
            "close_else_u",
            "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#else\nvoid h();\n#endif\n}\n",
            &["-UALT"],
        ),
        (
            "close_else_d",
            "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#else\nvoid h();\n#endif\n}\n",
            &["-DALT"],
        ),
        (
            "close_elif_u",
            "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#elif 1\nvoid h();\n#endif\n}\n",
            &["-UALT"],
        ),
        (
            "close_elifdef_u",
            "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#elifdef X\n#endif\n}\n",
            &["-UALT"],
        ),
        (
            "close_elifndef_u",
            "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n#elifndef X\n#endif\n}\n",
            &["-UALT"],
        ),
        (
            "close_digraph_u",
            "namespace ns {\nvoid f();\n#ifdef ALT\nvoid g();\n\\\n%:endif\n}\n",
            &["-UALT"],
        ),
        ("inactive_arm", "namespace ns {\nvoid f();\n#if 0\n\\\n#define D 1\n#endif\n}\n", &[]),
    ];

    let mut total_admitted = 0usize;
    for &(label, src, extra) in cases {
        let mut admitted: Vec<(usize, Option<String>)> = Vec::new();
        with_front_end(
            dir.as_ref(),
            "-fclang-compat=22",
            extra,
            src,
            PpRecordScope::Structure,
            |u| {
                for at in 0..=src.len() {
                    if let Ok(pos) = u.at(at) {
                        let expected = if pos.opening == u.ast.tu {
                            None
                        } else {
                            Some(u.name(Some(pos.opening)).unwrap().to_owned())
                        };
                        admitted.push((at, expected));
                    }
                }
            },
        );
        assert!(!admitted.is_empty(), "{label}: expected admitted offsets");
        for (at, expected) in admitted {
            total_admitted += 1;
            let mut edited = src.to_owned();
            edited.insert_str(at, "\nint __wp5283_sweep__;\n");
            for &cc in &clangs {
                compile_with_clang(cc, dir.as_ref(), &edited, extra);
            }
            with_front_end(
                dir.as_ref(),
                "-fclang-compat=22",
                extra,
                &edited,
                PpRecordScope::Structure,
                |p| {
                    let found: Vec<_> = p
                        .ast
                        .decl_extents
                        .iter()
                        .map(|(d, _)| d)
                        .filter(|&d| p.name(Some(d)) == Some("__wp5283_sweep__"))
                        .collect();
                    assert_eq!(found.len(), 1, "{label} @{at}: marker missing/dup\n{edited}");
                    let parent = p.ast.decls.lexical_ctx(found[0]);
                    if let Some(ref name) = expected {
                        assert_eq!(
                            p.name(parent),
                            Some(name.as_str()),
                            "{label} @{at}: wrong opening\n{edited}"
                        );
                    } else {
                        assert_eq!(
                            parent,
                            Some(p.ast.tu),
                            "{label} @{at}: expected TU parent\n{edited}"
                        );
                    }
                },
            );
        }
    }
    assert!(total_admitted >= 200, "expected >= 200 swept offsets, got {total_admitted}");
}

fn wp5293_llvm_macro_policies(name: &str) -> [PlacementOptions; 4] {
    [
        PlacementOptions::off(),
        PlacementOptions::with_a6(),
        PlacementOptions::with_a5_allowlist([name]).with_a6_observed_configurations(true),
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
    ]
}

fn assert_wp5293_live_external_operand(
    u: &Unit<'_>,
    cut: (FileId, usize),
    witness: (FileId, usize),
    name: &str,
) {
    let [strict, a6, qualified, discover] = wp5293_llvm_macro_policies(name);
    for policy in [&strict, &a6] {
        let check = u.check_opts(cut.0, cut.1, policy);
        let Err(R::ConditionalArmChangesScope { chain, arm }) = check else {
            panic!("{}: {policy:?}: {check:?}", u.sm.file_name(cut.0));
        };
        assert_eq!(chain, arm);
        assert_eq!(u.pp.cond(arm).outcome(), kiln_pp::CondOutcome::Taken);
        assert_eq!(
            u.sm.offset_of(u.pp.cond(arm).hash),
            Some((witness.0, u32::try_from(witness.1).unwrap()))
        );
    }
    let qualified = u.check_opts(cut.0, cut.1, &qualified).unwrap();
    let discovered = u.check_opts(cut.0, cut.1, &discover).unwrap();
    assert_eq!(qualified, discovered);
    assert_eq!(
        qualified.assumed_external_macros,
        AssumedExternalMacros::Known(BTreeSet::from([name.to_owned()]))
    );
    assert!(qualified.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
    assert!(!qualified.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
    assert_eq!(qualified.assumed_observed_arms, AssumedObservedArms::None);
}

const WP5293_FEATURE_WRAPPER: &str = "\
#ifndef LLVM_HAS_CPP_ATTRIBUTE
#if defined(__cplusplus) && defined(__has_cpp_attribute)
# define LLVM_HAS_CPP_ATTRIBUTE(x) __has_cpp_attribute(x)
#else
# define LLVM_HAS_CPP_ATTRIBUTE(x) 0
#endif
#endif
";

/// LLVM 19.1.7's `APFloat` and `CommandLine` cuts enter `Compiler.h` and the
/// generated ABI header in opposite orders. The open wrapper's visibility
/// operand reaches a running token through the ABI macro. See spec/ast.md
/// §4.3.1, Namespace paste positions (A5, A6, and the step 7 scope checks).
#[test]
fn wp5293_llvm_abi_visibility_requires_a5_in_both_include_orders() {
    let abi = r#"
#ifndef LLVM_ABI_BREAKING_CHECKS_H
#define LLVM_ABI_BREAKING_CHECKS_H
#define LLVM_ENABLE_ABI_BREAKING_CHECKS 0
#if !defined(LLVM_DISABLE_ABI_BREAKING_CHECKS_ENFORCING) || !LLVM_DISABLE_ABI_BREAKING_CHECKS_ENFORCING
#if defined(_MSC_VER)
#elif defined(_WIN32) || defined(__CYGWIN__)
#elif defined(__cplusplus)
#if !(defined(_AIX) && defined(__GNUC__) && !defined(__clang__))
#define LLVM_HIDDEN_VISIBILITY __attribute__((visibility("hidden")))
#else
#define LLVM_HIDDEN_VISIBILITY
#endif
namespace llvm {
#if LLVM_ENABLE_ABI_BREAKING_CHECKS
extern int EnableABIBreakingChecks;
LLVM_HIDDEN_VISIBILITY
__attribute__((weak)) int *VerifyEnableABIBreakingChecks = &EnableABIBreakingChecks;
#else
extern int DisableABIBreakingChecks;
LLVM_HIDDEN_VISIBILITY
__attribute__((weak)) int *VerifyDisableABIBreakingChecks = &DisableABIBreakingChecks;
#endif
}
#undef LLVM_HIDDEN_VISIBILITY
#endif
#endif
#endif
"#;
    let feature = format!(
        r#"{WP5293_FEATURE_WRAPPER}
#if LLVM_HAS_CPP_ATTRIBUTE(gnu::visibility)
#define LLVM_ATTRIBUTE_VISIBILITY_HIDDEN [[gnu::visibility("hidden")]]
#define LLVM_ATTRIBUTE_VISIBILITY_DEFAULT [[gnu::visibility("default")]]
#elif __has_attribute(visibility)
#define LLVM_ATTRIBUTE_VISIBILITY_HIDDEN __attribute__((visibility("hidden")))
#define LLVM_ATTRIBUTE_VISIBILITY_DEFAULT __attribute__((visibility("default")))
#else
#define LLVM_ATTRIBUTE_VISIBILITY_HIDDEN
#define LLVM_ATTRIBUTE_VISIBILITY_DEFAULT
#endif
"#
    );
    let abi_first = "#include \"abi-breaking.h\"\n";
    let compiler_first = "#include \"Compiler.h\"\n";
    let cases = [
        ("wp5293-llvm-apfloat", "ADL.h", compiler_first, abi_first),
        ("wp5293-llvm-commandline", "CommandLine.h", abi_first, compiler_first),
    ];
    // Same taken defining arm. The observed replacement reopens a namespace
    // around the emitted ABI declaration, so even qualified A5 must refuse.
    let hostile = "-Dvisibility(x)=unused)) int inserted; } namespace redirected { using namespace llvm; __attribute__((unused";
    for (label, target, first, second) in cases {
        let dir = scratch::scratch(label);
        std::fs::write(dir.join("abi-breaking.h"), abi).unwrap();
        std::fs::write(dir.join("Compiler.h"), &feature).unwrap();
        let header = format!("{first}{second}namespace legacy {{\nint stay();\n}}\n");
        std::fs::write(dir.join(target), &header).unwrap();
        let source = format!("#include \"{target}\"\n");
        let at = before(&header, "int stay();");
        let condition_at = before(abi, "#if !(defined(_AIX)");
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17"],
                &source,
                PpRecordScope::Full,
                |u| {
                    assert_wp5293_live_external_operand(
                        &u,
                        (u.file(target), at),
                        (u.file("abi-breaking.h"), condition_at),
                        "visibility",
                    );
                },
            );
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", hostile],
                &source,
                PpRecordScope::Full,
                |u| {
                    u.ns("redirected");
                    for policy in wp5293_llvm_macro_policies("visibility") {
                        assert!(u.check_opts(u.file(target), at, &policy).is_err(), "{policy:?}");
                    }
                },
            );
        }
    }
}

/// LLVM 19.1.7's Path command reads a literal attribute from `SmallVector.h`
/// after the feature test in `Compiler.h`. See spec/ast.md §4.3.1, Namespace
/// paste positions (A5, A6, and the step 7 scope checks).
#[test]
fn wp5293_llvm_path_nodiscard_requires_a5() {
    let dir = scratch::scratch("wp5293-llvm-path");
    let feature = format!(
        "{WP5293_FEATURE_WRAPPER}\
#if LLVM_HAS_CPP_ATTRIBUTE(nodiscard) >= 201907L
#define LLVM_CTOR_NODISCARD [[nodiscard]]
#else
#define LLVM_CTOR_NODISCARD
#endif
"
    );
    let small_vector = "\
#include \"Compiler.h\"
namespace llvm {
class SmallVectorBase {
  unsigned Size;
public:
  [[nodiscard]] bool empty() const { return !Size; }
};
}
";
    std::fs::write(dir.join("Compiler.h"), &feature).unwrap();
    std::fs::write(dir.join("SmallVector.h"), small_vector).unwrap();
    let source = "#include \"SmallVector.h\"\nnamespace legacy {\nint stay();\n}\n";
    let at = before(source, "int stay();");
    let condition_at = before(&feature, "#if LLVM_HAS_CPP_ATTRIBUTE(nodiscard)");
    // Select the same feature-test arm while allowing the literal attribute's
    // running identifier to change the scope of the member declaration.
    let wrapper = "-DLLVM_HAS_CPP_ATTRIBUTE(x)=201907L";
    let hostile = "-Dnodiscard=maybe_unused]] int inserted; }; } namespace redirected { class Wrapper { unsigned Size; public: [[maybe_unused";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], source, PpRecordScope::Full, |u| {
            assert_wp5293_live_external_operand(
                &u,
                (u.main, at),
                (u.file("Compiler.h"), condition_at),
                "nodiscard",
            );
        });
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", wrapper, hostile],
            source,
            PpRecordScope::Full,
            |u| {
                u.ns("redirected");
                for policy in wp5293_llvm_macro_policies("nodiscard") {
                    assert!(u.at_opts(at, &policy).is_err(), "{policy:?}");
                }
            },
        );
    }
}

/// WP-5317, spec/ast.md §4.3.1: skipped alias and literal fallbacks nested
/// under a non-taken `#if !defined(NAME)` guard close under A5+A6 with matching
/// placement and per-command neutrality receipts, across both direct R2 uses,
/// R1 live conditional arms, macro arguments, and entered child inclusions.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5317_guarded_skipped_alias_and_literal_fallbacks() {
    let dir = scratch::scratch("wp5317-guarded-skipped-fallback");
    let guard_text = "#if !defined(PATH_MAX)";
    let path_prefix = "\
#include \"path_limits.h\"
#if !defined(PATH_MAX)
#if defined(__GNU__)
#define PATH_MAX 4096
#elif defined(__MVS__)
";
    let path_suffix =
        "\n#endif\n#endif\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n";
    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow_path_a6 =
        PlacementOptions::with_a5_allowlist(["PATH_MAX"]).with_a6_observed_configurations(true);
    let allow_other_a6 =
        PlacementOptions::with_a5_allowlist(["OTHER"]).with_a6_observed_configurations(true);
    let allow_path_no_a6 = PlacementOptions::with_a5_allowlist(["PATH_MAX"]);
    let expected_a5 = AssumedExternalMacros::Known(BTreeSet::from(["PATH_MAX".to_owned()]));

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (case, replacement, defs, placement_needs_a6) in [
            ("skipped-alias", "_XOPEN_PATH_MAX", "#define PATH_MAX 4096\n", true),
            (
                "skipped-numeric-alias",
                "_XOPEN_PATH_MAX",
                "#define PATH_MAX 4096\n#define _XOPEN_PATH_MAX 1024\n",
                true,
            ),
            ("skipped-literal", "4096", "#define PATH_MAX 4096\n", false),
        ] {
            let path_inc = format!("{path_prefix}#define PATH_MAX {replacement}{path_suffix}");
            std::fs::write(dir.join("path_limits.h"), defs).unwrap();
            std::fs::write(dir.join("path.inc"), &path_inc).unwrap();
            let main = "#include \"path.inc\"\n";
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], main, PpRecordScope::Full, |u| {
                let inc_file = u.file("path.inc");
                let cut = before(&path_inc, "int moved();");
                let guard_start = u32::try_from(before(&path_inc, guard_text)).unwrap();
                let guard_target = WaivedArmTarget::ConditionalArm {
                    file: u.sm.file_name(inc_file).to_owned(),
                    chain_id: 0,
                    arm_index: 0,
                    byte_range: (
                        guard_start,
                        guard_start + u32::try_from(guard_text.len()).unwrap(),
                    ),
                    condition_text: guard_text.to_owned(),
                };
                let expected_guard = AssumedObservedArms::Known(BTreeSet::from([guard_target]));

                // Strict and A6-only (A5 OFF) refuse every case.
                assert!(
                    u.check_opts(inc_file, cut, &PlacementOptions::off()).is_err(),
                    "{compat} {case}"
                );
                assert!(
                    u.check_opts(inc_file, cut, &PlacementOptions::with_a6()).is_err(),
                    "{compat} {case}"
                );
                assert!(u.check_opts(inc_file, cut, &allow_other_a6).is_err(), "{compat} {case}");

                if placement_needs_a6 {
                    // A6 OFF refuses allowlist replay and leaves discovery Unknown.
                    assert!(
                        u.check_opts(inc_file, cut, &allow_path_no_a6).is_err(),
                        "{compat} {case}"
                    );
                    let no_a6_disc = u
                        .check_opts(inc_file, cut, &PlacementOptions::with_a5_discover_all())
                        .unwrap();
                    assert_eq!(
                        no_a6_disc.assumed_external_macros,
                        AssumedExternalMacros::Unknown,
                        "{compat} {case}"
                    );
                    assert_eq!(
                        no_a6_disc.assumed_observed_arms,
                        AssumedObservedArms::None,
                        "{compat} {case}"
                    );
                }

                // Discovery + A6 and Allowlist(["PATH_MAX"]) + A6 produce identical proofs.
                for policy in [&discover_a6, &allow_path_a6] {
                    let ev = u.check_opts(inc_file, cut, policy).unwrap();
                    assert_eq!(ev.placement.opening, u.ns("legacy"), "{compat} {case}");
                    assert_eq!(ev.assumed_external_macros, expected_a5, "{compat} {case}");
                    assert_eq!(
                        ev.assumed_observed_arms,
                        if placement_needs_a6 {
                            expected_guard.clone()
                        } else {
                            AssumedObservedArms::None
                        },
                        "{compat} {case}",
                    );
                }

                // Per-command neutrality refuses under A6 OFF and certifies under A6 ON with the same arm.
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, "PATH_MAX"),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{compat} {case}",
                );
                let neutrality = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "PATH_MAX",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(
                    neutrality.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{compat} {case}"
                );
                assert_eq!(
                    neutrality.assumptions,
                    PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                    "{compat} {case}",
                );
                assert_eq!(neutrality.assumed_observed_arms, expected_guard, "{compat} {case}");
            });
        }

        // Exercise R1 live conditional arm, macro-argument use, and entered child
        // inclusion inside an outer conditional arm (matching platform dispatch).
        let cond_path_inc = "\
#include \"path_limits.h\"
#if !defined(PATH_MAX)
#if defined(__GNU__)
#define PATH_MAX 4096
#elif defined(__MVS__)
#define PATH_MAX _XOPEN_PATH_MAX
#endif
#endif
#define WRAP_SIZE(x) (x)
#if defined(TARGET_UNIX)
static int arr[PATH_MAX];
static int wrapped = WRAP_SIZE(PATH_MAX);
#endif
namespace legacy {
int moved_in_inc();
}
";
        let cond_main = "\
#if defined(TARGET_UNIX)
#include \"cond_path.inc\"
#endif
namespace outer {
int moved_after_inc();
}
";
        std::fs::write(dir.join("path_limits.h"), "#define PATH_MAX 4096\n").unwrap();
        std::fs::write(dir.join("cond_path.inc"), cond_path_inc).unwrap();
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-DTARGET_UNIX=1"],
            cond_main,
            PpRecordScope::Full,
            |u| {
                let inc_file = u.file("cond_path.inc");
                let guard_start = u32::try_from(before(cond_path_inc, guard_text)).unwrap();
                let guard_target = WaivedArmTarget::ConditionalArm {
                    file: u.sm.file_name(inc_file).to_owned(),
                    chain_id: 0,
                    arm_index: 0,
                    byte_range: (
                        guard_start,
                        guard_start + u32::try_from(guard_text.len()).unwrap(),
                    ),
                    condition_text: guard_text.to_owned(),
                };
                let expected_guard = AssumedObservedArms::Known(BTreeSet::from([guard_target]));

                for (file, cut, ns_name) in [
                    (inc_file, before(cond_path_inc, "int moved_in_inc();"), "legacy"),
                    (u.main, before(cond_main, "int moved_after_inc();"), "outer"),
                ] {
                    assert!(
                        u.check_opts(file, cut, &PlacementOptions::with_a6()).is_err(),
                        "{compat} {ns_name}"
                    );
                    assert!(
                        u.check_opts(file, cut, &allow_path_no_a6).is_err(),
                        "{compat} {ns_name}"
                    );
                    for policy in [&discover_a6, &allow_path_a6] {
                        let ev = u.check_opts(file, cut, policy).unwrap();
                        assert_eq!(ev.placement.opening, u.ns(ns_name), "{compat} {ns_name}");
                        assert_eq!(ev.assumed_external_macros, expected_a5, "{compat} {ns_name}");
                        assert_eq!(ev.assumed_observed_arms, expected_guard, "{compat} {ns_name}");
                    }
                }
            },
        );
    }
}

/// WP-5317, spec/ast.md §4.3.1: real hosted `<limits.h>` with nested
/// `#if !defined(PATH_MAX)` alias fallback certifies identically in placement
/// and per-command neutrality under A5+A6.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn wp5317_guarded_skipped_alias_hosted_limits_header() {
    let dir = scratch::scratch("wp5317-hosted-limits");
    let guard_text = "#if !defined(PATH_MAX)";
    let source = "\
#include <limits.h>
#if !defined(PATH_MAX)
#if defined(__GNU__)
#define PATH_MAX 4096
#elif defined(__MVS__)
#define PATH_MAX _XOPEN_PATH_MAX
#endif
#endif
#if defined(__linux__)
static char buf[PATH_MAX];
#endif
namespace legacy {
int stay();
}
";
    let cut = before(source, "int stay();");
    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow_path_a6 =
        PlacementOptions::with_a5_allowlist(["PATH_MAX"]).with_a6_observed_configurations(true);
    let expected_a5 = AssumedExternalMacros::Known(BTreeSet::from(["PATH_MAX".to_owned()]));

    for (clang, compat) in
        [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
    {
        compile_with_clang(clang, dir.as_ref(), source, &["-std=c++17"]);
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], source, PpRecordScope::Full, |u| {
            let guard = wp5296_fallback_arm(&u, source, 0, guard_text);
            assert!(u.at_opts(cut, &PlacementOptions::off()).is_err(), "{compat}");
            assert!(u.at_opts(cut, &PlacementOptions::with_a6()).is_err(), "{compat}");
            assert!(
                u.at_opts(cut, &PlacementOptions::with_a5_allowlist(["PATH_MAX"])).is_err(),
                "{compat}"
            );
            for policy in [&discover_a6, &allow_path_a6] {
                let ev = u.at_opts(cut, policy).unwrap();
                assert_eq!(ev.placement.opening, u.ns("legacy"), "{compat}");
                assert_eq!(ev.assumed_external_macros, expected_a5, "{compat}");
                let arms = ev.assumed_observed_arms.known().expect("complete A6 receipts");
                assert!(arms.contains(&guard), "{compat}: {arms:?}");
            }
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "PATH_MAX"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                "{compat}",
            );
            let neutrality = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "PATH_MAX",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(neutrality.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            let n_arms = neutrality.assumed_observed_arms.known().expect("complete A6 receipts");
            assert!(n_arms.contains(&guard), "{compat}: {n_arms:?}");
        });
    }
}

const WP5309_EXPORT: &str = r#"#ifndef API
#ifdef _MSC_VER
#if LINK_SHARED
#define API __declspec(dllimport)
#elif CREATE_SHARED
#define API __declspec(dllexport)
#endif
#elif __has_attribute(visibility)
#define API __attribute__((visibility("default")))
#endif
#endif
#ifndef API
#define API
#endif
"#;

#[test]
fn wp5309_export_annotation_keeps_the_open_name_and_outer_arm() {
    let dir = scratch::scratch("wp5309-export");
    let header =
        format!("#ifndef DEP_H\n#define DEP_H\n{WP5309_EXPORT}\nAPI int annotate();\n#endif\n");
    std::fs::write(dir.join("dep.h"), &header).unwrap();
    let src = "#include \"dep.h\"\nnamespace legacy {\nint moved();\n}\n";
    let cut = before(src, "int moved()");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
            let discovery =
                PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
            assert!(u.at(cut).is_err());
            assert_eq!(
                u.at_opts(cut, &PlacementOptions::with_a5_discover_all())
                    .unwrap()
                    .assumed_external_macros,
                AssumedExternalMacros::Unknown
            );
            let found = u.at_opts(cut, &discovery).unwrap();
            let names = found.assumed_external_macros.known().expect("complete external names");
            assert!(names.contains("API"));
            assert!(
                u.at_opts(cut, &PlacementOptions::with_a5_allowlist(names.iter().cloned()))
                    .is_err()
            );
            let replay = PlacementOptions::with_a5_allowlist(names.iter().cloned())
                .with_a6_observed_configurations(true);
            assert_eq!(u.at_opts(cut, &replay), Ok(found.clone()));
            let dropped =
                PlacementOptions::with_a5_allowlist(["LINK_SHARED", "CREATE_SHARED", "visibility"])
                    .with_a6_observed_configurations(true);
            assert!(u.at_opts(cut, &dropped).is_err());
            assert!(u.at_opts(cut, &PlacementOptions::with_a6()).is_err());
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "API"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine)
            );
            let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "API", &discovery);
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
            let ms = "#ifdef _MSC_VER";
            let fallback = "#ifndef API";
            let last = u32::try_from(header.rfind(fallback).unwrap()).unwrap();
            let expected = [
                (2, ms, wp5296_directive_range(&header, ms)),
                (4, fallback, (last, last + u32::try_from(fallback.len()).unwrap())),
            ]
            .map(|(chain_id, condition, byte_range)| WaivedArmTarget::ConditionalArm {
                file: u.sm.file_name(u.file("dep.h")).to_owned(),
                chain_id,
                arm_index: 0,
                byte_range,
                condition_text: condition.to_owned(),
            });
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::Known(expected.into()));
            assert_eq!(found.assumed_observed_arms, ev.assumed_observed_arms);
        });
    }
}

/// [cpp.cond] A selector can finish without choosing any definition.
/// A later use cannot retroactively gain coverage from a guarded fallback.
#[test]
fn wp5309_missing_selection_charges_the_implicit_arm() {
    let dir = scratch::scratch("wp5309-no-else");
    let prefix = "#ifndef EXP\n#if __GNUC__\n#define EXP __attribute__((visibility(\"default\")))\n#elif _WIN32\n#define EXP __declspec(dllexport)\n";
    let fallback = "#ifndef EXP\n#define EXP\n#endif\n";
    let tail = "EXP int annotate();\nnamespace legacy { int moved(); }\n";
    for (choice, gap, guard, implicit) in [
        ("", "", "", true),
        ("", "", fallback, false),
        ("", "EXP int earlier();\n", fallback, true),
        ("#else\n", "", "", false),
    ] {
        let source = format!("{prefix}{choice}#endif\n#endif\n{gap}{guard}{tail}");
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &[], &source, PpRecordScope::Full, |u| {
                let mut expected = vec![(1, 1, "#elif _WIN32", "#elif _WIN32")];
                if implicit {
                    expected.push((1, 2, "#endif", "implicit #else"));
                } else if !choice.is_empty() {
                    expected.push((1, 2, "#else", "#else"));
                }
                if !guard.is_empty() {
                    expected.push((2, 0, "#ifndef EXP", "#ifndef EXP"));
                }
                wp5309_assert_selection(&u, &source, &["EXP"], &expected);
            });
        }
    }
}

/// An excluded definition of the attribute detector can remove the
/// only live provider. Its own alternative travels with the declaration.
#[test]
fn wp5309_export_selector_charges_skipped_wrapper_fallback() {
    let dir = scratch::scratch("wp5309-detector");
    let prefix = "#ifdef __has_attribute\n#define HAVE_ATTR(x) __has_attribute(x)\n#else\n#define HAVE_ATTR(x) 0\n#endif\n";
    let source = format!(
        "{prefix}#ifndef EXP\n#if HAVE_ATTR(visibility)\n#define EXP __attribute__((visibility(\"default\")))\n#elif _WIN32\n#define EXP __declspec(dllexport)\n#endif\n#endif\n#ifndef EXP\n#define EXP\n#endif\nEXP int annotate();\nnamespace legacy {{ int moved(); }}\n"
    );
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &[], &source, PpRecordScope::Full, |u| {
            wp5309_assert_selection(
                &u,
                &source,
                &["EXP", "visibility"],
                &[
                    (0, 1, "#else", "#else"),
                    (2, 1, "#elif _WIN32", "#elif _WIN32"),
                    (3, 0, "#ifndef EXP", "#ifndef EXP"),
                ],
            );
        });
    }
}

/// WP-5304, spec/ast.md §4.3.1: R4 H3 admits a bare numeric-fallback gap macro
/// using the exact A6 integer-fallback neutrality proof while preserving A5
/// external-macro allowlist/discovery dependencies and complete A6 receipts.
#[test]
fn wp5304_r4_h3_numeric_fallback_gap_macro_certifies_with_a5_and_a6() {
    let dir = scratch::scratch("wp5304-r4-h3-numeric-ok");
    let system = wp5296_system_fixture(dir.as_ref());
    let datatypes_hdr = "\
#include <limits-fixture.h>
#if !defined(LIMIT)
# define LIMIT 0xffffffffffffffffULL
#endif
";
    std::fs::write(dir.join("datatypes.h"), datatypes_hdr).unwrap();
    let source = "\
#include \"datatypes.h\"
namespace legacy {
#if FEATURE
struct Tracker {
  unsigned long long epoch = LIMIT;
};
#else
struct Tracker {};
#endif
}
";
    let args = ["-isystem", system.to_str().unwrap()];
    let cut = before(source, "struct Tracker {};");
    let discover = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow =
        PlacementOptions::with_a5_allowlist(["LIMIT"]).with_a6_observed_configurations(true);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &args, source, PpRecordScope::Full, |u| {
            // Default, A6-only (A5 off), A5-only (A6 off), and A5 allowlist
            // omitting `LIMIT` (empty or unrelated name) all refuse.
            for refused in [
                PlacementOptions::off(),
                PlacementOptions::with_a6(),
                PlacementOptions::with_a5_discover_all(),
                PlacementOptions::with_a5_allowlist(["LIMIT"]),
                PlacementOptions::with_a5_allowlist(["OTHER"])
                    .with_a6_observed_configurations(true),
                PlacementOptions::with_a5_allowlist([] as [&str; 0])
                    .with_a6_observed_configurations(true),
            ] {
                assert!(
                    u.at_opts(cut, &refused).is_err(),
                    "{compat} must refuse under {refused:?}"
                );
            }
            let neutrality = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "LIMIT",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(neutrality.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            let found = u.at_opts(cut, &discover).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            assert_eq!(found.placement.opening, u.ns("legacy"), "{compat}");
            assert!(found.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL));
            assert!(found.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
            assert_eq!(
                found.assumed_external_macros,
                AssumedExternalMacros::Known(["LIMIT".to_owned()].into()),
                "{compat}"
            );
            assert_eq!(
                found.assumed_observed_arms, neutrality.assumed_observed_arms,
                "{compat}: R4 H3 must report the exact numeric-fallback A6 receipts"
            );
            assert_eq!(u.at_opts(cut, &allow), Ok(found), "{compat}: replay must match discovery");
        });

        // Incomplete `PpRecordScope::Structure` must fail closed.
        with_front_end(dir.as_ref(), compat, &args, source, PpRecordScope::Structure, |u| {
            assert!(
                u.at_opts(cut, &discover).is_err(),
                "{compat}: Structure-only record must refuse R4 H3 numeric fallback"
            );
        });
    }
}

/// WP-5304, R4 H3. A conditional around an include can select the
/// equivalent fallback. Inside the provider, only include guards qualify.
#[test]
fn wp5304_h3_checks_the_provider_instance_not_its_includer() {
    let dir = scratch::scratch("wp5304-conditional-provider");
    let system = wp5296_system_fixture(dir.as_ref());
    let definition = std::fs::read_to_string(system.join("limits-fixture.h")).unwrap();
    std::fs::write(system.join("limits-cond.h"), format!("#ifdef __linux__\n{definition}#endif\n"))
        .unwrap();
    let conditional = "#ifdef __linux__\n#include <limits-fixture.h>\n#endif\n";
    std::fs::write(dir.join("wrapper.h"), conditional).unwrap();
    let fallback = "#if !defined(LIMIT)\n# define LIMIT 0xffffffffffffffffULL\n#endif\n";
    let tracker = "namespace legacy {
#if FEATURE
struct Tracker {
  unsigned long long epoch = LIMIT;
};
#else
struct Tracker {};
#endif
}
";
    let live = "namespace [[vendor::ver(LIMIT)]] legacy {\nint stay();\n}\n";
    let args = ["-isystem", system.to_str().unwrap(), "-D__linux__"];
    let discover = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow =
        PlacementOptions::with_a5_allowlist(["LIMIT"]).with_a6_observed_configurations(true);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        // The fallback is chain 1 only when the first conditional is in
        // unit.cpp. In the wrapper case that conditional belongs to wrapper.h.
        for (include, chain) in [
            (conditional, Some(1)),
            ("#include \"wrapper.h\"\n", Some(0)),
            ("#include <limits-cond.h>\n", None),
        ] {
            for (body, marker) in [(tracker, "struct Tracker {};"), (live, "int stay();")] {
                let src = format!("{include}{fallback}{body}");
                let cut = before(&src, marker);
                with_front_end(dir.as_ref(), compat, &args, &src, PpRecordScope::Full, |u| {
                    let found = u.at_opts(cut, &discover);
                    let replay = u.at_opts(cut, &allow);
                    let Some(chain_id) = chain else {
                        assert!(found.is_err() && replay.is_err(), "{compat}: {src}");
                        return;
                    };
                    let ev = found.unwrap_or_else(|e| panic!("{compat}: {e:?}\n{src}"));
                    assert_eq!(ev.placement.opening, u.ns("legacy"));
                    assert!(
                        ev.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
                    );
                    assert!(
                        ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                    );
                    assert_eq!(
                        ev.assumed_external_macros,
                        AssumedExternalMacros::Known(["LIMIT".to_owned()].into())
                    );
                    let arm = wp5296_fallback_arm(&u, &src, chain_id, "#if !defined(LIMIT)");
                    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::Known([arm].into()));
                    assert_eq!(replay, Ok(ev), "{compat}: {src}");
                });
            }
        }
    }
}

/// WP-5304, spec/ast.md §4.3.1: real hosted `<stdint.h>` `UINT64_MAX` fallback
/// in an R4 H3 gap certifies with exact A5 + A6 receipts, refuses when non-open
/// (`A5Deps::None` without a user fallback guard), and refuses under
/// `-ffreestanding`.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn wp5304_r4_h3_hosted_uint64_max_gap_matches_neutrality_receipts() {
    let dir = scratch::scratch("wp5304-r4-h3-uint64-max");
    let source = "\
#include <stdint.h>
#if !defined(UINT64_MAX)
# define UINT64_MAX 0xffffffffffffffffULL
#endif
namespace legacy {
#if FEATURE
struct Tracker {
  uint64_t epoch = UINT64_MAX;
};
#else
struct Tracker {};
#endif
}
";
    let cut = before(source, "struct Tracker {};");
    let discover = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow =
        PlacementOptions::with_a5_allowlist(["UINT64_MAX"]).with_a6_observed_configurations(true);
    let non_open_source = "\
#include <stdint.h>
namespace legacy {
#if FEATURE
struct Tracker {
  uint64_t epoch = UINT64_MAX;
};
#else
struct Tracker {};
#endif
}
";
    let non_open_cut = before(non_open_source, "struct Tracker {};");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &[], source, PpRecordScope::Full, |u| {
            assert!(u.at(cut).is_err(), "{compat}");
            assert!(u.at_opts(cut, &PlacementOptions::with_a6()).is_err(), "{compat}");
            assert!(u.at_opts(cut, &PlacementOptions::with_a5_allowlist(["UINT64_MAX"])).is_err());
            assert!(
                u.at_opts(
                    cut,
                    &PlacementOptions::with_a5_allowlist(["OTHER"])
                        .with_a6_observed_configurations(true),
                )
                .is_err(),
                "{compat}: allowlist omitting UINT64_MAX must refuse"
            );
            let neutrality = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "UINT64_MAX",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(neutrality.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            let found = u.at_opts(cut, &discover).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            assert_eq!(found.placement.opening, u.ns("legacy"), "{compat}");
            assert_eq!(
                found.assumed_external_macros,
                AssumedExternalMacros::Known(["UINT64_MAX".to_owned()].into()),
                "{compat}"
            );
            let neutrality_cond_arms: BTreeSet<_> = neutrality
                .assumed_observed_arms
                .known()
                .expect("complete A6 receipts")
                .iter()
                .filter(|arm| matches!(arm, WaivedArmTarget::ConditionalArm { .. }))
                .cloned()
                .collect();
            assert_eq!(neutrality_cond_arms.len(), 2, "{compat}");
            assert_eq!(
                found.assumed_observed_arms,
                AssumedObservedArms::Known(neutrality_cond_arms),
                "{compat}"
            );
            assert_eq!(u.at_opts(cut, &allow), Ok(found), "{compat}");
        });

        // Without a user fallback guard, `UINT64_MAX` is a non-open platform
        // macro (`A5Deps::None`); R4 H3 requires closed `A5Deps::Known` and
        // refuses even though `<stdint.h>` has its own `#else` alternative.
        with_front_end(dir.as_ref(), compat, &[], non_open_source, PpRecordScope::Full, |u| {
            assert!(
                u.at_opts(non_open_cut, &PlacementOptions::with_a6()).is_err(),
                "{compat}: non-open A5Deps::None must refuse under A6-only"
            );
            assert!(
                u.at_opts(non_open_cut, &discover).is_err(),
                "{compat}: non-open A5Deps::None must refuse under DiscoverAll + A6"
            );
        });

        // Freestanding `<stdint.h>` uses an unproved paste -> must refuse.
        with_front_end(
            dir.as_ref(),
            compat,
            &["-ffreestanding"],
            source,
            PpRecordScope::Full,
            |u| {
                assert!(u.at_opts(cut, &discover).is_err(), "{compat}: freestanding must refuse");
            },
        );
    }
}

/// WP-5304, spec/ast.md §4.3.1: fail-closed refused twins for R4 H3 numeric
/// fallback (mismatched value, non-integer/different literal kind, macro alias,
/// token paste in fallback, extra arm contents, conditional/self-guarded live
/// definition, `#undef`, fallback arm live in another inclusion, function-like
/// call site, macro-argument mention, and scope-keyword suffix helper where
/// `NeutralityIndex` reports `NonNeutral`).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5304_r4_h3_numeric_fallback_refuses_unproved_twins() {
    let dir = scratch::scratch("wp5304-r4-h3-numeric-refuse");
    let system = wp5296_system_fixture(dir.as_ref());
    let live_def = std::fs::read_to_string(system.join("limits-fixture.h")).unwrap();
    std::fs::write(system.join("limits-cond.h"), format!("#ifdef __linux__\n{live_def}#endif\n"))
        .unwrap();
    std::fs::write(
        system.join("limits-self-guard.h"),
        format!("#ifndef LIMIT\n{live_def}#endif\n"),
    )
    .unwrap();
    std::fs::write(
        system.join("limits-scope-helper.h"),
        "#define module(n) n ## UL\n#define LIMIT (module(18446744073709551615))\n",
    )
    .unwrap();

    let template = "\
#include <HEADER>
PREAMBLE
namespace legacy {
#if FEATURE
struct Tracker {
  unsigned long long epoch = LIMIT;
};
#else
struct Tracker {};
#endif
}
";
    let discover = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let args = ["-isystem", system.to_str().unwrap(), "-D__linux__"];
    let twins = [
        // Mismatched integer value.
        ("limits-fixture.h", "#if !defined(LIMIT)\n# define LIMIT 1ULL\n#endif"),
        // Non-integer literal kind (floating point).
        ("limits-fixture.h", "#if !defined(LIMIT)\n# define LIMIT 1.0\n#endif"),
        // Non-numeric literal kind (string literal).
        ("limits-fixture.h", "#if !defined(LIMIT)\n# define LIMIT \"max\"\n#endif"),
        // Macro alias fallback.
        (
            "limits-fixture.h",
            "#define ALT_LIMIT 0xffffffffffffffffULL\n#if !defined(LIMIT)\n# define LIMIT ALT_LIMIT\n#endif",
        ),
        // Token paste inside fallback definition.
        (
            "limits-fixture.h",
            "#if !defined(LIMIT)\n# define LIMIT 0xffffffffffffffff ## ULL\n#endif",
        ),
        // Extra directive inside fallback guard arm.
        (
            "limits-fixture.h",
            "#if !defined(LIMIT)\n# define LIMIT 0xffffffffffffffffULL\n# define OTHER 1\n#endif",
        ),
        // Fallback guard with `#else`.
        (
            "limits-fixture.h",
            "#if !defined(LIMIT)\n# define LIMIT 0xffffffffffffffffULL\n#else\n#endif",
        ),
        // Live definition inside a non-guard conditional (`#ifdef __linux__`).
        ("limits-cond.h", "#if !defined(LIMIT)\n# define LIMIT 0xffffffffffffffffULL\n#endif"),
        // Live definition inside a guard controlled by `LIMIT` itself.
        (
            "limits-self-guard.h",
            "#if !defined(LIMIT)\n# define LIMIT 0xffffffffffffffffULL\n#endif",
        ),
        // Macro state change (`#undef` in unit).
        (
            "limits-fixture.h",
            "#if !defined(LIMIT)\n# define LIMIT 0xffffffffffffffffULL\n#endif\n#undef LIMIT\n#define LIMIT 0xffffffffffffffffULL",
        ),
    ];

    let func_call_src = "\
#include <limits-fixture.h>
#if !defined(LIMIT)
# define LIMIT 0xffffffffffffffffULL
#endif
namespace legacy {
#if FEATURE
struct Tracker {
  unsigned long long epoch = LIMIT(1);
};
#else
struct Tracker {};
#endif
}
";
    let macro_arg_src = "\
#include <limits-fixture.h>
#if !defined(LIMIT)
# define LIMIT 0xffffffffffffffffULL
#endif
#define ID(v) v
namespace legacy {
#if FEATURE
struct Tracker {
  unsigned long long epoch = ID(LIMIT);
};
#else
struct Tracker {};
#endif
}
";
    let scope_helper_src = "\
#include <limits-scope-helper.h>
#if !defined(LIMIT)
# define LIMIT 0xffffffffffffffffULL
#endif
namespace legacy {
#if FEATURE
struct Tracker {
  unsigned long long epoch = LIMIT;
};
#else
struct Tracker {};
#endif
}
";

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (hdr, preamble) in twins {
            let source = template.replace("HEADER", hdr).replace("PREAMBLE", preamble);
            with_front_end(dir.as_ref(), compat, &args, &source, PpRecordScope::Full, |u| {
                let cut = before(&source, "struct Tracker {};");
                assert!(
                    u.at_opts(cut, &discover).is_err(),
                    "{compat} R4 H3 must refuse twin:\n{source}"
                );
            });
        }

        // Function-like use `LIMIT(` and mention as a macro argument both refuse.
        for (label, src) in [("func_like_use", func_call_src), ("macro_arg", macro_arg_src)] {
            with_front_end(dir.as_ref(), compat, &args, src, PpRecordScope::Full, |u| {
                let cut = before(src, "struct Tracker {};");
                assert!(u.at_opts(cut, &discover).is_err(), "{compat}: R4 H3 must refuse {label}");
            });
        }

        // Live suffix helper named as a scope keyword (`module`) is judged
        // `NonNeutral(ScopeKeyword)` by `NeutralityIndex` even though
        // `prove_definitions` would accept the suffix paste; R4 H3 must refuse.
        with_front_end(dir.as_ref(), compat, &args, scope_helper_src, PpRecordScope::Full, |u| {
            let cut = before(scope_helper_src, "struct Tracker {};");
            let neutrality = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "LIMIT",
                &PlacementOptions::with_a6(),
            );
            assert!(
                matches!(
                    neutrality.verdict,
                    ExternalMacroNeutrality::NonNeutral(ref prov)
                        if prov.reason == NonNeutralMacroReason::ScopeKeyword
                ),
                "{compat}: expected NonNeutral(ScopeKeyword), got {:?}",
                neutrality.verdict
            );
            assert!(
                u.at_opts(cut, &discover).is_err(),
                "{compat}: R4 H3 must refuse when NeutralityIndex is not Unknown(SkippedDefine)"
            );
        });

        // Fallback arm live in an earlier inclusion of the same header (`LiveElsewhere`).
        std::fs::write(
            dir.join("reentered_fallback.h"),
            "#if !defined(LIMIT)\n# define LIMIT 0xffffffffffffffffULL\n#endif\n",
        )
        .unwrap();
        let reentered_src = "\
#include \"reentered_fallback.h\"
#include \"reentered_fallback.h\"
namespace legacy {
#if FEATURE
struct Tracker {
  unsigned long long epoch = LIMIT;
};
#else
struct Tracker {};
#endif
}
";
        with_front_end(dir.as_ref(), compat, &args, reentered_src, PpRecordScope::Full, |u| {
            let cut = before(reentered_src, "struct Tracker {};");
            assert!(
                u.at_opts(cut, &discover).is_err(),
                "{compat}: fallback arm live in another inclusion must refuse"
            );
        });
    }
}

/// WP-5304, spec/ast.md §4.3.1: unread skipped user `#include` handling
/// (`Opaque` `SkippedInclude` receipt, `LiveConflict` refusal, and skipped-lex
/// budget-overflow refusal) and lexed never-entered user header twins
/// (scope tokens, alias of skipped scope-bearing macro, benign alias giving
/// `A5Deps::Unknown`, unclosable paste, and head-neutral alternative integer).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5304_r4_h3_unread_and_lexed_skipped_include_twins() {
    let dir = scratch::scratch("wp5304-r4-h3-skipped-inc");
    let system = wp5296_system_fixture(dir.as_ref());
    let target_hdr = "\
#ifndef WP5304_TARGET_H
#define WP5304_TARGET_H
#include <limits-fixture.h>
#if !defined(LIMIT)
# define LIMIT 0xffffffffffffffffULL
#endif
namespace legacy {
#if FEATURE
struct Tracker {
  unsigned long long epoch = LIMIT;
};
#else
struct Tracker {};
#endif
}
#endif
";
    std::fs::write(dir.join("target.h"), target_hdr).unwrap();
    std::fs::write(dir.join("empty.h"), "").unwrap();
    std::fs::write(dir.join("multi_inc.h"), "#ifdef FLAG\n#include HDR_NAME\n#endif\n").unwrap();
    for d in 0..66 {
        let body = if d < 65 { format!("#include \"depth_{}.h\"\n", d + 1) } else { String::new() };
        std::fs::write(dir.join(format!("depth_{d}.h")), body).unwrap();
    }
    std::fs::write(dir.join("alt_scope.h"), "#define LIMIT namespace evil {\n").unwrap();
    std::fs::write(
        dir.join("alt_paste.h"),
        "#define PASTE_H(x) x ## ULL\n#define LIMIT PASTE_H(1)\n",
    )
    .unwrap();
    std::fs::write(dir.join("alt_alias_evil.h"), "#define LIMIT EVIL_SKIPPED\n").unwrap();
    std::fs::write(dir.join("alt_alias_benign.h"), "#define LIMIT BENIGN_ALIAS\n").unwrap();
    std::fs::write(dir.join("alt_other_int.h"), "#define LIMIT 1ULL\n").unwrap();

    let args = ["-isystem", system.to_str().unwrap()];
    let cut_in_target = before(target_hdr, "struct Tracker {};");
    let discover = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow =
        PlacementOptions::with_a5_allowlist(["LIMIT"]).with_a6_observed_configurations(true);

    // 1. Opaque unread skipped `#include` after `target.h` (Rule E does not
    //    waive it; only R4 H3's unread-include merge emits its SkippedInclude
    //    receipt).
    let opaque_src = "\
#include \"target.h\"
#ifdef UNSEEN
#include UNSEEN_HDR
#endif
";
    // 2. Opaque unread skipped `#include` whose site was live in an earlier
    //    inclusion (`LiveConflict`).
    let live_conflict_src = "\
#include \"target.h\"
#define FLAG 1
#define HDR_NAME \"empty.h\"
#include \"multi_inc.h\"
#undef FLAG
#include \"multi_inc.h\"
";
    // 3. Skipped user header chain exceeding `MAX_SKIPPED_DEPTH` (`budget_exceeded`).
    let budget_src = "\
#include \"target.h\"
#ifdef UNSEEN
#include \"depth_0.h\"
#endif
";
    // 4. Lexed never-entered user headers after `target.h` (so only `NameTable`
    //    candidate-filter flags / closed `A5Deps::Known` decide admission).
    let alt_scope_src = "\
#include \"target.h\"
#ifdef ALT
#include \"alt_scope.h\"
#endif
";
    let alt_paste_src = "\
#include \"target.h\"
#ifdef ALT
#include \"alt_paste.h\"
#endif
";
    let alt_alias_evil_src = "\
#include \"target.h\"
#if 0
#define EVIL_SKIPPED namespace evil {
#endif
#ifdef ALT
#include \"alt_alias_evil.h\"
#endif
";
    let alt_alias_benign_src = "\
#include \"target.h\"
#define BENIGN_ALIAS 1ULL
#ifdef ALT
#include \"alt_alias_benign.h\"
#endif
";
    let alt_other_int_src = "\
#include \"target.h\"
#ifdef ALT
#include \"alt_other_int.h\"
#endif
";

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        // Opaque unread skipped include: refuses with A6 off; certifies under
        // A5 + A6 ONLY with both the fallback ConditionalArm and the exact
        // SkippedInclude receipt matching `external_macro_neutrality_with_options`.
        with_front_end(dir.as_ref(), compat, &args, opaque_src, PpRecordScope::Full, |u| {
            let hdr = u.file("target.h");
            assert!(
                u.check_opts(hdr, cut_in_target, &PlacementOptions::with_a5_discover_all())
                    .is_err(),
                "{compat}: A6 off must refuse"
            );
            let neutrality = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "LIMIT",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(neutrality.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            let found = u
                .check_opts(hdr, cut_in_target, &discover)
                .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
            assert_eq!(
                found.assumed_external_macros,
                AssumedExternalMacros::Known(["LIMIT".to_owned()].into()),
                "{compat}"
            );
            let inc_text = "#include UNSEEN_HDR";
            let inc_start = u32::try_from(before(opaque_src, inc_text)).unwrap();
            let expected_inc = WaivedArmTarget::SkippedInclude {
                file: u.sm.file_name(u.main).to_owned(),
                chain_id: 0,
                arm_index: 0,
                byte_range: (inc_start, inc_start + u32::try_from(inc_text.len()).unwrap()),
                include_text: inc_text.to_owned(),
            };
            let known_arms =
                found.assumed_observed_arms.known().expect("complete A6 receipts for opaque");
            assert!(
                known_arms.contains(&expected_inc),
                "{compat}: placement must carry SkippedInclude receipt {expected_inc:?}, got {known_arms:?}"
            );
            assert_eq!(
                found.assumed_observed_arms, neutrality.assumed_observed_arms,
                "{compat}: placement and neutrality A6 receipts must match on opaque include"
            );
            assert_eq!(u.check_opts(hdr, cut_in_target, &allow), Ok(found), "{compat}");
        });

        // LiveConflict unread skipped include and budget overflow both refuse.
        for (label, src) in [("live_conflict", live_conflict_src), ("budget_exceeded", budget_src)]
        {
            with_front_end(dir.as_ref(), compat, &args, src, PpRecordScope::Full, |u| {
                let hdr = u.file("target.h");
                assert!(
                    u.check_opts(hdr, cut_in_target, &discover).is_err(),
                    "{compat}: {label} must refuse"
                );
            });
        }

        // Lexed never-entered user headers with scope tokens, paste, skipped
        // scope-bearing alias, or benign alias (`A5Deps::Unknown`) all refuse.
        for (label, src) in [
            ("alt_scope", alt_scope_src),
            ("alt_paste", alt_paste_src),
            ("alt_alias_evil", alt_alias_evil_src),
            ("alt_alias_benign_unknown_a5", alt_alias_benign_src),
        ] {
            with_front_end(dir.as_ref(), compat, &args, src, PpRecordScope::Full, |u| {
                let hdr = u.file("target.h");
                assert!(
                    u.check_opts(hdr, cut_in_target, &discover).is_err(),
                    "{compat}: lexed never-entered {label} must refuse"
                );
            });
        }

        // Lexed never-entered user header defining a different plain integer
        // (`1ULL`) passes `NameTable` head-neutrality and closed `A5Deps::Known`
        // (matching spec/ast.md §4.3.1), certifying under A5 + A6 while still
        // refusing without A6 or without `LIMIT` in the A5 allowlist.
        with_front_end(dir.as_ref(), compat, &args, alt_other_int_src, PpRecordScope::Full, |u| {
            let hdr = u.file("target.h");
            assert!(
                u.check_opts(hdr, cut_in_target, &PlacementOptions::with_a5_discover_all())
                    .is_err(),
                "{compat}: A6 off must refuse alt_other_int"
            );
            assert!(
                u.check_opts(
                    hdr,
                    cut_in_target,
                    &PlacementOptions::with_a5_allowlist(["OTHER"])
                        .with_a6_observed_configurations(true),
                )
                .is_err(),
                "{compat}: allowlist without LIMIT must refuse alt_other_int"
            );
            let neutrality = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "LIMIT",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(neutrality.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            let found = u
                .check_opts(hdr, cut_in_target, &discover)
                .unwrap_or_else(|e| panic!("{compat}: alt_other_int: {e:?}"));
            assert_eq!(
                found.assumed_external_macros,
                AssumedExternalMacros::Known(["LIMIT".to_owned()].into()),
                "{compat}"
            );
            let neutrality_cond_arms: BTreeSet<_> = neutrality
                .assumed_observed_arms
                .known()
                .expect("complete A6 receipts")
                .iter()
                .filter(|arm| matches!(arm, WaivedArmTarget::ConditionalArm { .. }))
                .cloned()
                .collect();
            assert_eq!(
                found.assumed_observed_arms,
                AssumedObservedArms::Known(neutrality_cond_arms),
                "{compat}: ConditionalArm receipts must match neutrality"
            );
            assert_eq!(u.check_opts(hdr, cut_in_target, &allow), Ok(found), "{compat}");
        });
    }
}

/// WP-5304, spec/ast.md §4.3.1: R4 H3 numeric-fallback admission for (a) a
/// live mention inside the gap in the same arm as the cut (enclosing namespace
/// opening head gap) and (b) a mention in a skipped arm of an unrelated
/// conditional chain spanning the gap start.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5304_r4_h3_gap_positions_live_same_arm_and_spanning_chain() {
    let dir = scratch::scratch("wp5304-r4-h3-gap-pos");
    let system = wp5296_system_fixture(dir.as_ref());
    let discover = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow =
        PlacementOptions::with_a5_allowlist(["LIMIT"]).with_a6_observed_configurations(true);

    // Live mention in the same arm as the cut, inside the enclosing opening's
    // gap `[g_lo, lbrace_lo)`.
    let live_same_arm_src = "\
#include <limits-fixture.h>
#if !defined(LIMIT)
# define LIMIT 0xffffffffffffffffULL
#endif
namespace [[vendor::ver(LIMIT)]] legacy {
int stay();
}
";
    let live_cut = before(live_same_arm_src, "int stay();");

    // Mention in a skipped arm of an unrelated conditional chain (`#if OUTER`)
    // that opens before `int prev();` and therefore spans `g_lo`.
    let spanning_chain_src = "\
#include <limits-fixture.h>
#if !defined(LIMIT)
# define LIMIT 0xffffffffffffffffULL
#endif
namespace legacy {
#if OUTER
int prev();
#else
unsigned long long epoch = LIMIT;
#endif
int stay();
}
";
    let spanning_cut = before(spanning_chain_src, "int stay();");

    let args_base = ["-isystem", system.to_str().unwrap()];
    let args_outer = ["-isystem", system.to_str().unwrap(), "-DOUTER=1"];

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &args_base,
            live_same_arm_src,
            PpRecordScope::Full,
            |u| {
                assert!(u.at_opts(live_cut, &PlacementOptions::off()).is_err(), "{compat}");
                assert!(u.at_opts(live_cut, &PlacementOptions::with_a6()).is_err(), "{compat}");
                assert!(
                    u.at_opts(live_cut, &PlacementOptions::with_a5_discover_all()).is_err(),
                    "{compat}"
                );
                let neutrality = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LIMIT",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(neutrality.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
                let found =
                    u.at_opts(live_cut, &discover).unwrap_or_else(|e| panic!("{compat}: {e:?}"));
                assert_eq!(found.placement.opening, u.ns("legacy"), "{compat}");
                assert_eq!(
                    found.assumed_external_macros,
                    AssumedExternalMacros::Known(["LIMIT".to_owned()].into()),
                    "{compat}"
                );
                assert_eq!(
                    found.assumed_observed_arms, neutrality.assumed_observed_arms,
                    "{compat}: live-same-arm opening-gap receipts must match neutrality"
                );
                assert_eq!(u.at_opts(live_cut, &allow), Ok(found), "{compat}");
            },
        );

        with_front_end(
            dir.as_ref(),
            compat,
            &args_outer,
            spanning_chain_src,
            PpRecordScope::Full,
            |u| {
                assert!(u.at_opts(spanning_cut, &PlacementOptions::off()).is_err(), "{compat}");
                assert!(u.at_opts(spanning_cut, &PlacementOptions::with_a6()).is_err(), "{compat}");
                assert!(
                    u.at_opts(spanning_cut, &PlacementOptions::with_a5_discover_all()).is_err(),
                    "{compat}"
                );
                let neutrality = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LIMIT",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(neutrality.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
                let found = u
                    .at_opts(spanning_cut, &discover)
                    .unwrap_or_else(|e| panic!("{compat}: {e:?}"));
                assert_eq!(found.placement.opening, u.ns("legacy"), "{compat}");
                assert_eq!(
                    found.assumed_external_macros,
                    AssumedExternalMacros::Known(["LIMIT".to_owned()].into()),
                    "{compat}"
                );
                let found_arms = found
                    .assumed_observed_arms
                    .known()
                    .expect("complete A6 receipts for spanning chain");
                let neutrality_arms = neutrality
                    .assumed_observed_arms
                    .known()
                    .expect("complete neutrality A6 receipts");
                for arm in neutrality_arms {
                    assert!(
                        found_arms.contains(arm),
                        "{compat}: spanning-chain receipts must include fallback arm {arm:?}"
                    );
                }
                assert_eq!(u.at_opts(spanning_cut, &allow), Ok(found), "{compat}");
            },
        );
    }
}

fn wp5309_assert_selection(
    u: &Unit<'_>,
    source: &str,
    names: &[&str],
    expected: &[(u32, u32, &str, &str)],
) {
    let at = before(source, "int moved()");
    let discovery = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "EXP", &discovery);
    assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{source}");
    let targets = expected
        .iter()
        .map(|&(chain_id, arm_index, line, spelling)| {
            let start = if line == "#ifndef EXP" {
                source.rfind(line).unwrap()
            } else {
                before(source, line)
            };
            WaivedArmTarget::ConditionalArm {
                file: u.sm.file_name(u.main).to_owned(),
                chain_id,
                arm_index,
                byte_range: (
                    u32::try_from(start).unwrap(),
                    u32::try_from(start + line.len()).unwrap(),
                ),
                condition_text: spelling.to_owned(),
            }
        })
        .collect();
    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::Known(targets), "{source}");
    let found = u.at_opts(at, &discovery).unwrap();
    assert_eq!(
        found.assumed_external_macros,
        AssumedExternalMacros::Known(names.iter().copied().map(str::to_owned).collect())
    );
    assert_eq!(found.assumed_observed_arms, ev.assumed_observed_arms);
    let replay = PlacementOptions::with_a5_allowlist(names.iter().copied())
        .with_a6_observed_configurations(true);
    assert_eq!(u.at_opts(at, &replay), Ok(found));
    for &missing in names {
        let omitted = PlacementOptions::with_a5_allowlist(
            names.iter().copied().filter(|&name| name != missing),
        )
        .with_a6_observed_configurations(true);
        assert!(u.at_opts(at, &omitted).is_err(), "{source} omitted {missing}");
    }
    assert!(u.at_opts(at, &PlacementOptions::with_a6()).is_err());
}

#[test]
fn wp5309_export_annotation_refuses_other_bodies_and_positions() {
    let dir = scratch::scratch("wp5309-negative");
    let source =
        format!("{WP5309_EXPORT}API int annotate();\nnamespace legacy {{ int moved(); }}\n");
    let mut variants = Vec::new();
    for body in [
        "namespace x {",
        "}",
        "extern \"C\" {",
        "int extra;",
        "A ## B",
        "# a",
        "__declspec(dllexport) x",
        "__declspec(alias)",
        "OPENX",
    ] {
        variants.push(source.replace("__declspec(dllexport)", body));
    }
    for extra in [
        "#if 0\nint n = API value;\n#endif",
        "#if 0\nvoid f(API);\n#endif",
        "#define WRAP API",
        "#define CHK defined(dllimport)",
        "#if 0\n#define dllimport namespace\n#endif",
        "#if 0\n#undef API\n#endif",
        "#define QUOTE(x) #x\nconst char *s = QUOTE(API);",
    ] {
        variants.push(format!("{source}{extra}\n"));
    }
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for src in &variants {
            with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "API",
                    &PlacementOptions::with_a6(),
                );
                assert!(matches!(ev.verdict, ExternalMacroNeutrality::Unknown(_)), "{src} {ev:?}");
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
                let replay = PlacementOptions::with_a5_allowlist([
                    "API",
                    "LINK_SHARED",
                    "CREATE_SHARED",
                    "visibility",
                ])
                .with_a6_observed_configurations(true);
                assert!(u.at_opts(before(src, "int moved()"), &replay).is_err(), "{src}");
            });
        }
    }
}

const WP5309_EMPTY_FLAGS: [&str; 3] = ["-D_MSC_VER=1930", "-fms-extensions", "-fdeclspec"];

fn wp5309_assert_unproved_position(dir: &std::path::Path, compat: &str, source: &str) {
    with_front_end(dir, compat, &[], source, PpRecordScope::Full, |u| {
        for options in [
            PlacementOptions::off(),
            PlacementOptions::with_a6(),
            PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
        ] {
            let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "API", &options);
            assert_eq!(
                ev.verdict,
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                "{compat} {options:?}\n{source}"
            );
            assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
        }
    });
}

/// [cpp.cond], [cpp.subst]: neither inactive group can supply declaration
/// context for a variadic operand. Its emptiness changes the namespace.
#[test]
fn wp5309_inactive_tokens_cannot_disguise_variadic_operands() {
    let dir = scratch::scratch("wp5309-variadic-position");
    std::fs::write(dir.join("port.h"), WP5309_EXPORT).unwrap();
    let source = r#"#include "port.h"
#define SECOND(a, b, ...) b
#define OPENQ(...) SECOND(__VA_OPT__(;,) int live_open;, namespace q {, )
#define CLOSEQ(...) SECOND(__VA_OPT__(;,) int live_close;, }, )
OPENQ(
#if 0
;
#endif
API
#if 0
T x;
#endif
)
int inner_marker();
CLOSEQ(
#if 0
;
#endif
API
#if 0
T x;
#endif
)
namespace legacy { int moved(); }
"#;
    let live =
        format!("{source}int check() {{ return ::inner_marker() + live_open + live_close; }}");
    let empty = format!("{source}int check() {{ return q::inner_marker(); }}");
    for (cc, compat) in [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")] {
        compile_with_clang(cc, dir.as_ref(), &live, &[]);
        compile_with_clang(cc, dir.as_ref(), &empty, &WP5309_EMPTY_FLAGS);
        wp5309_assert_unproved_position(dir.as_ref(), compat, source);
    }
}

/// An actual declaration after expansion does not make its macro argument
/// a declaration prefix. Check both expanded and discarded operands, and
/// keep an independent valid use so the skipped class twin tests its site.
#[test]
fn wp5309_annotation_positions_in_arguments_and_skipped_expressions() {
    let dir = scratch::scratch("wp5309-operand-position");
    std::fs::write(dir.join("port.h"), WP5309_EXPORT).unwrap();
    for body in [
        "#define ID(...) __VA_ARGS__\nID(\n#if 0\n;\n#endif\nAPI int idv;\n)",
        "#define ID(...) __VA_ARGS__\nID(; API int variable;)",
        "#define IGNORE(...)\nIGNORE(; API int discarded;)",
        "#if 0\nint z = sizeof(x) class API Q {};\n#endif",
        "#if 0\nint z = sizeof(x) struct API Q {};\n#endif",
        "#if 0\nsizeof(4275) class API Q {};\n#endif",
        "#if 0\nUNSEEN(4275) class API Q {};\n#endif",
        "#define EMPTY(n)\n#if 0\nEMPTY(4275) class API Q {};\n#endif\nEMPTY(4251)",
        "#define EMPTY(n)\nEMPTY(4251)\n#if 0\nint z = EMPTY(4275) class API Q {};\n#endif",
        "#define EMPTY(n)\nEMPTY(4251)\n#undef EMPTY\n#if 0\nEMPTY(4275) class API Q {};\n#endif",
        "#define NONEMPTY(n) ;\nNONEMPTY(4251)\n#if 0\nNONEMPTY(4275) class API Q {};\n#endif",
        "API\n#if 0\nint dead;\n#endif\nint split();",
        "#define IGNORE(...)\nIGNORE(\n#if 0\n)\n#endif\n; API int hidden; )",
        "#define WRAPPED(x) IGNORE(namespace flags { API int x; })",
    ] {
        let source = format!(
            "#include \"port.h\"\nAPI int valid();\n{body}\nnamespace legacy {{ int moved(); }}\n"
        );
        for (cc, compat) in
            [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
        {
            compile_with_clang(cc, dir.as_ref(), &source, &[]);
            compile_with_clang(cc, dir.as_ref(), &source, &WP5309_EMPTY_FLAGS);
            wp5309_assert_unproved_position(dir.as_ref(), compat, &source);
        }
    }
}

/// [cpp.subst], [cpp.stringize]: BEGIN supplies the opening parenthesis
/// from a replacement list. A raw semicolon or brace cannot end the call.
#[test]
fn wp5309_annotation_inside_macro_supplied_parentheses() {
    let dir = scratch::scratch("wp5309-replacement-paren");
    std::fs::write(dir.join("port.h"), WP5309_EXPORT).unwrap();
    let ignore = "#define IGNORE(...)\n#define BEGIN IGNORE(";
    for (defs, body) in [
        (ignore, "BEGIN ; API int discarded; )"),
        (ignore, "BEGIN { API int discarded; } )"),
        ("#define ID(...) __VA_ARGS__\n#define BEGIN ID(", "BEGIN ; API int variable; )"),
        (
            "#define S2(...) #__VA_ARGS__\n#define S1(...) S2(__VA_ARGS__)\n#define BEGIN S1(",
            "const char *spelled = BEGIN ; API int f(); );",
        ),
    ] {
        let source = format!(
            "#include \"port.h\"\n{defs}\nAPI int valid();\n{body}\nnamespace legacy {{ int moved(); }}\n"
        );
        for (cc, compat) in
            [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
        {
            compile_with_clang(cc, dir.as_ref(), &source, &[]);
            compile_with_clang(cc, dir.as_ref(), &source, &WP5309_EMPTY_FLAGS);
            wp5309_assert_unproved_position(dir.as_ref(), compat, &source);
        }
    }
}

/// [cpp.cond]: an unobserved arm can start an invocation that discards
/// the declaration. The preceding declaration boundary cannot cross it.
#[test]
fn wp5309_annotation_after_skipped_invocation_opener() {
    let dir = scratch::scratch("wp5309-skipped-opener");
    std::fs::write(dir.join("port.h"), WP5309_EXPORT).unwrap();
    let source = r#"#include "port.h"
#define IGNORE(...)
API int valid();
#if HIDE
IGNORE(
#endif
API int hidden();
#if HIDE
)
#endif
namespace legacy { int moved(); }
"#;
    let visible = format!("{source}int check() {{ return ::hidden(); }}");
    // A variable of the same name would conflict with a surviving function.
    let hidden = format!("{source}int hidden;");
    let storage = "#include \"port.h\"\nAPI int valid();\n#if HIDE\nstatic\n#endif\nAPI int hidden();\nnamespace legacy { int moved(); }\n";
    for (cc, compat) in [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")] {
        for flags in [&[][..], WP5309_EMPTY_FLAGS.as_slice()] {
            compile_with_clang(cc, dir.as_ref(), &visible, flags);
            compile_with_clang(cc, dir.as_ref(), &hidden, &[flags, &["-DHIDE=1"]].concat());
        }
        compile_with_clang(cc, dir.as_ref(), storage, &[]);
        compile_with_clang(cc, dir.as_ref(), storage, &["-DHIDE=1"]);
        wp5309_assert_unproved_position(dir.as_ref(), compat, storage);
        wp5309_assert_unproved_position(dir.as_ref(), compat, source);
    }
}

/// A recorded empty expansion preserves a boundary only when its
/// inactive replacement is also empty or a warning directive.
#[test]
fn wp5309_warning_endpoints_check_skipped_alternatives() {
    let dir = scratch::scratch("wp5309-warning-endpoints");
    std::fs::write(dir.join("port.h"), WP5309_EXPORT).unwrap();
    for (call, params, pragma) in [
        ("POP()", "()", "__pragma(warning(pop))"),
        ("PUSH(4251)", "(n)", "__pragma(warning(push)) __pragma(warning(disable : n))"),
    ] {
        let name = call.split_once('(').unwrap().0;
        for replacement in [pragma, "static"] {
            let source = format!(
                r#"#include "port.h"
#ifdef OTHER
#define {name}{params} {replacement}
#else
#define {name}{params}
#endif
API int first();
#if 1
int x;
{call}
#endif
API int after();
namespace legacy {{ int moved(); }}
"#
            );
            for (cc, compat) in
                [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
            {
                compile_with_clang(cc, dir.as_ref(), &source, &[]);
                if replacement == "static" {
                    compile_with_clang(cc, dir.as_ref(), &source, &["-DOTHER"]);
                    wp5309_assert_unproved_position(dir.as_ref(), compat, &source);
                } else {
                    with_front_end(dir.as_ref(), compat, &[], &source, PpRecordScope::Full, |u| {
                        let ev = external_macro_neutrality_with_options(
                            u.ast,
                            u.sm,
                            u.pp,
                            "API",
                            &PlacementOptions::with_a6(),
                        );
                        assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{source}");
                    });
                }
            }
        }
    }
}

const WP5309_DECLARE: &str = "#define DECLARE(n) namespace flags { API extern bool n; }";

/// [cpp.replace]: every call of the wrapper is a declaration, and a
/// skipped replacement requires its own receipt, separate from API's.
#[test]
fn wp5309_annotation_wrapper_charges_alternative_definition() {
    let dir = scratch::scratch("wp5309-annotation-wrapper");
    std::fs::write(dir.join("port.h"), WP5309_EXPORT).unwrap();
    let alternative = format!(
        "#ifdef X\n#define DECLARE(n) namespace other {{ extern bool n; }}\n#else\n{WP5309_DECLARE}\n#endif"
    );
    for (defs, switched) in [(WP5309_DECLARE, false), (alternative.as_str(), true)] {
        let source = format!(
            "#include \"port.h\"\n{defs}\nAPI int valid();\nDECLARE(one); DECLARE(two);\nnamespace legacy {{ int moved(); }}\n"
        );
        for (cc, compat) in
            [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
        {
            let normal = format!("{source}bool check() {{ return flags::one && flags::two; }}");
            compile_with_clang(cc, dir.as_ref(), &normal, &[]);
            compile_with_clang(cc, dir.as_ref(), &normal, &WP5309_EMPTY_FLAGS);
            if switched {
                let other = format!("{source}bool check() {{ return other::one && other::two; }}");
                compile_with_clang(cc, dir.as_ref(), &other, &["-DX"]);
            }
            with_front_end(dir.as_ref(), compat, &[], &source, PpRecordScope::Full, |u| {
                let mut expected = BTreeSet::new();
                for (chain_id, guard) in [(1, "#ifdef _MSC_VER"), (3, "#ifndef API")] {
                    let at = WP5309_EXPORT.rfind(guard).unwrap();
                    expected.insert(WaivedArmTarget::ConditionalArm {
                        file: u.sm.file_name(u.file("port.h")).to_owned(),
                        chain_id,
                        arm_index: 0,
                        byte_range: (
                            u32::try_from(at).unwrap(),
                            u32::try_from(at + guard.len()).unwrap(),
                        ),
                        condition_text: guard.to_owned(),
                    });
                }
                if switched {
                    expected.insert(wp5296_fallback_arm(&u, &source, 0, "#ifdef X"));
                }
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, "API"),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine)
                );
                let arms = AssumedObservedArms::Known(expected);
                for options in [
                    PlacementOptions::with_a6(),
                    PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
                ] {
                    let answer =
                        external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "API", &options);
                    assert_eq!(answer.verdict, ExternalMacroNeutrality::HeadNeutral, "{source}");
                    assert_eq!(
                        answer.assumptions,
                        PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS
                    );
                    assert_eq!(
                        answer.assumed_observed_arms, arms,
                        "{compat} {options:?}\n{source}"
                    );
                }
            });
        }
    }
}

/// A valid raw occurrence and two ordinary calls cannot cover a third
/// invocation nested in a pass-through or discarded macro argument.
#[test]
fn wp5309_annotation_wrapper_refuses_argument_sites() {
    let dir = scratch::scratch("wp5309-wrapper-operand");
    std::fs::write(dir.join("port.h"), WP5309_EXPORT).unwrap();
    for (defs, invocation) in [
        ("#define ID(...) __VA_ARGS__", "ID(DECLARE(three));"),
        ("#define IGNORE(...)\n#define BEGIN IGNORE(", "BEGIN DECLARE(three) )"),
    ] {
        let source = format!(
            "#include \"port.h\"\n{WP5309_DECLARE}\n{defs}\nAPI int valid();\nDECLARE(one); DECLARE(two);\n{invocation}\nnamespace legacy {{ int moved(); }}\n"
        );
        for (cc, compat) in
            [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
        {
            compile_with_clang(cc, dir.as_ref(), &source, &[]);
            compile_with_clang(cc, dir.as_ref(), &source, &WP5309_EMPTY_FLAGS);
            wp5309_assert_unproved_position(dir.as_ref(), compat, &source);
        }
    }
}

/// [cpp.concat], [cpp.subst]: neither a pasted expansion nor a latent
/// invocation in skipped text has a checked raw API token at the use site.
#[test]
fn wp5309_pasted_annotation_changes_variadic_operand_emptiness() {
    let dir = scratch::scratch("wp5309-pasted-operand");
    std::fs::write(dir.join("port.h"), WP5309_EXPORT).unwrap();
    let preamble = r#"#include "port.h"
#define SECOND(a, b, ...) b
#define OPENQ(...) SECOND(__VA_OPT__(;,) int live_open;, namespace q {, )
#define CLOSEQ(...) SECOND(__VA_OPT__(;,) int live_close;, }, )
#define CAT(a, b) a##b
API int valid();
"#;
    let pasted = "OPENQ(CAT(A, PI))\nint inner_marker();\nCLOSEQ(CAT(A, PI))";
    let skipped = format!("#if PASTE_ON\n{pasted}\n#endif");
    let wrappers = r"#if PASTE_ON
#define OPEN_IT OPENQ(CAT(A, PI))
#define CLOSE_IT CLOSEQ(CAT(A, PI))
#else
#define OPEN_IT
#define CLOSE_IT
#endif
OPEN_IT
int inner_marker();
CLOSE_IT";
    let enabled = ["-DPASTE_ON=1"];
    for (body, flags) in
        [(pasted, &[][..]), (skipped.as_str(), enabled.as_slice()), (wrappers, enabled.as_slice())]
    {
        let source = format!("{preamble}{body}\nnamespace legacy {{ int moved(); }}\n");
        let live =
            format!("{source}int check() {{ return ::inner_marker() + live_open + live_close; }}");
        let empty = format!("{source}int check() {{ return q::inner_marker(); }}");
        for (cc, compat) in
            [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
        {
            compile_with_clang(cc, dir.as_ref(), &live, flags);
            compile_with_clang(
                cc,
                dir.as_ref(),
                &empty,
                &[flags, WP5309_EMPTY_FLAGS.as_slice()].concat(),
            );
            // Keep PASTE_ON off in the observed run for both skipped twins.
            wp5309_assert_unproved_position(dir.as_ref(), compat, &source);
        }
    }
}

#[test]
fn wp5309_live_log_paste_stays_held() {
    let dir = scratch::scratch("wp5309-log");
    let src = "#if !defined(LOG)\n#define LOG(severity) sink(GTEST_##severity)\n#endif\nenum { GTEST_Info }; inline int sink(int s) { return s; } inline int log() { return LOG(Info); }\nnamespace legacy { int moved(); }\n";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
            let discover =
                PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
            assert!(u.at_opts(before(src, "int moved()"), &discover).is_err());
            let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "LOG", &discover);
            assert_eq!(
                ev.verdict,
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::TokenPaste)
            );
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
        });
    }
}

#[test]
fn wp5309_export_annotation_in_friend_and_macro_declarations() {
    let dir = scratch::scratch("wp5309-friend");
    let source = format!(
        "{WP5309_EXPORT}
namespace detail {{
struct Mutex {{}};
#define DECLARE_MUTEX(name) extern ::detail::Mutex name
API DECLARE_MUTEX(guard);
template<class> struct Local {{}};
#if 0
void unused();
#endif
#define EMPTY_WARNING(n)
EMPTY_WARNING(4251)
#if 0
EMPTY_WARNING(4275)
class API Skipped {{}};
#endif
class API Token {{
    Token() {{}}
    friend API Token get_token();
}};
API Token get_token();
API extern Local<Token*> slot;
}}
namespace legacy {{ int moved(); }}
"
    );
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &[], &source, PpRecordScope::Full, |u| {
            let ev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "API",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
            assert_eq!(ev.assumed_observed_arms.known().unwrap().len(), 2);
        });
    }
}

/// WP-5317, spec/ast.md §4.3.1: fail-closed twins for guarded skipped-alias
/// fallbacks — both placement (`Allowlist(["PATH_MAX"]) + A6`) and per-command
/// neutrality (`A6 ON`) refuse every unproved shape.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5317_guarded_skipped_alias_refuses_fail_closed_twins() {
    let dir = scratch::scratch("wp5317-fail-closed-twins");
    let allow_path_a6 =
        PlacementOptions::with_a5_allowlist(["PATH_MAX"]).with_a6_observed_configurations(true);
    let limits = "#define PATH_MAX 4096\n";
    let base_inc = "\
#include \"path_limits.h\"
#if !defined(PATH_MAX)
#if defined(__GNU__)
#define PATH_MAX 4096
#elif defined(__MVS__)
#define PATH_MAX _XOPEN_PATH_MAX
#endif
#endif
static int arr[PATH_MAX];
namespace legacy {
int moved();
}
";
    let cases: Vec<(&str, &str, &str, Vec<&str>, PpRecordScope)> = vec![
        (
            "outer-guard-different-name",
            limits,
            "#include \"path_limits.h\"\n#if defined(PATH_MAX)\n#endif\n#define OTHER 1\n#if !defined(OTHER)\n#if defined(__MVS__)\n#define PATH_MAX _XOPEN_PATH_MAX\n#endif\n#endif\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n",
            vec!["-std=c++17"],
            PpRecordScope::Full,
        ),
        (
            "undef-before-guard",
            limits,
            "#include \"path_limits.h\"\n#undef PATH_MAX\n#define PATH_MAX 4096\n#if !defined(PATH_MAX)\n#define PATH_MAX _XOPEN_PATH_MAX\n#endif\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n",
            vec!["-std=c++17"],
            PpRecordScope::Full,
        ),
        (
            "live-alias-after-guard",
            limits,
            "#include \"path_limits.h\"\n#if !defined(PATH_MAX)\n#define PATH_MAX _XOPEN_PATH_MAX\n#endif\n#define PATH_MAX _XOPEN_PATH_MAX\nconstexpr int _XOPEN_PATH_MAX = 1024;\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n",
            vec!["-std=c++17"],
            PpRecordScope::Full,
        ),
        (
            "live-redef-after-guard",
            limits,
            "#include \"path_limits.h\"\n#if !defined(PATH_MAX)\n#define PATH_MAX _XOPEN_PATH_MAX\n#endif\n#define PATH_MAX 2048\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n",
            vec!["-std=c++17"],
            PpRecordScope::Full,
        ),
        (
            "taken-fallback-arm-mvs",
            "",
            "#include \"path_limits.h\"\n#if !defined(PATH_MAX)\n#if defined(__GNU__)\n#define PATH_MAX 4096\n#elif defined(__MVS__)\n#define PATH_MAX _XOPEN_PATH_MAX\n#endif\n#endif\nconstexpr int _XOPEN_PATH_MAX = 1024;\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n",
            vec!["-std=c++17", "-D__MVS__=1"],
            PpRecordScope::Full,
        ),
        (
            "outer-dead-if-zero",
            limits,
            "#include \"path_limits.h\"\n#if 0\n#if !defined(PATH_MAX)\n#define PATH_MAX _XOPEN_PATH_MAX\n#endif\n#endif\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n",
            vec!["-std=c++17"],
            PpRecordScope::Full,
        ),
        (
            "outer-guard-has-else",
            limits,
            "#include \"path_limits.h\"\n#if !defined(PATH_MAX)\n#define PATH_MAX _XOPEN_PATH_MAX\n#else\n#endif\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n",
            vec!["-std=c++17"],
            PpRecordScope::Full,
        ),
        (
            "outer-guard-has-elif",
            limits,
            "#include \"path_limits.h\"\n#if !defined(PATH_MAX)\n#define PATH_MAX _XOPEN_PATH_MAX\n#elif defined(OTHER)\n#endif\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n",
            vec!["-std=c++17"],
            PpRecordScope::Full,
        ),
        (
            "skipped-non-neutral-namespace",
            limits,
            "#include \"path_limits.h\"\n#if !defined(PATH_MAX)\n#define PATH_MAX namespace evil {\n#endif\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n",
            vec!["-std=c++17"],
            PpRecordScope::Full,
        ),
        (
            "skipped-token-paste",
            limits,
            "#include \"path_limits.h\"\n#if !defined(PATH_MAX)\n#define PATH_MAX a ## b\n#endif\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n",
            vec!["-std=c++17"],
            PpRecordScope::Full,
        ),
        (
            "skipped-function-like",
            limits,
            "#include \"path_limits.h\"\n#if !defined(PATH_MAX)\n#define PATH_MAX(x) 4096\n#endif\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n",
            vec!["-std=c++17"],
            PpRecordScope::Full,
        ),
        (
            "define-other-inside-guard",
            limits,
            "#include \"path_limits.h\"\n#if !defined(PATH_MAX)\n#define PATH_MAX _XOPEN_PATH_MAX\n#define OTHER_MACRO 1\n#endif\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n",
            vec!["-std=c++17"],
            PpRecordScope::Full,
        ),
        (
            "pragma-inside-guard",
            limits,
            "#include \"path_limits.h\"\n#if !defined(PATH_MAX)\n#define PATH_MAX _XOPEN_PATH_MAX\n#pragma once\n#endif\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n",
            vec!["-std=c++17"],
            PpRecordScope::Full,
        ),
        (
            "stray-tokens-inside-guard",
            limits,
            "#include \"path_limits.h\"\n#if !defined(PATH_MAX)\n#define PATH_MAX _XOPEN_PATH_MAX\nint stray_decl();\n#endif\nstatic int arr[PATH_MAX];\nnamespace legacy {\nint moved();\n}\n",
            vec!["-std=c++17"],
            PpRecordScope::Full,
        ),
        (
            "cmdline-def-no-file-def",
            "",
            base_inc,
            vec!["-std=c++17", "-DPATH_MAX=4096"],
            PpRecordScope::Full,
        ),
        ("structure-only-record", limits, base_inc, vec!["-std=c++17"], PpRecordScope::Structure),
    ];

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (label, defs, inc_src, flags, scope) in &cases {
            std::fs::write(dir.join("path_limits.h"), defs).unwrap();
            std::fs::write(dir.join("path.inc"), inc_src).unwrap();
            let main = "#include \"path.inc\"\n";
            with_front_end(dir.as_ref(), compat, flags, main, *scope, |u| {
                let inc_file = u.file("path.inc");
                let cut = before(inc_src, "int moved();");
                assert!(
                    u.check_opts(inc_file, cut, &allow_path_a6).is_err(),
                    "{compat} {label}: placement must refuse",
                );
                let neutrality = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "PATH_MAX",
                    &PlacementOptions::with_a6(),
                );
                assert_ne!(
                    neutrality.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{compat} {label}: neutrality must refuse",
                );
                assert_eq!(
                    neutrality.assumed_observed_arms,
                    AssumedObservedArms::None,
                    "{compat} {label}",
                );
            });
        }

        // Multiply-included header with LiveConflict: first inclusion enters
        // `#if !defined(PATH_MAX)` (live), second skips it after `path_limits.h`.
        let multi_inc = "\
#if !defined(PATH_MAX)
#if defined(__MVS__)
#define PATH_MAX _XOPEN_PATH_MAX
#endif
#endif
int prevent_include_guard();
";
        let multi_main = "\
#include \"multi_path.inc\"
#include \"path_limits.h\"
#include \"multi_path.inc\"
static int arr[PATH_MAX];
namespace legacy {
int moved();
}
";
        std::fs::write(dir.join("path_limits.h"), limits).unwrap();
        std::fs::write(dir.join("multi_path.inc"), multi_inc).unwrap();
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            multi_main,
            PpRecordScope::Full,
            |u| {
                let cut = before(multi_main, "int moved();");
                assert!(
                    u.at_opts(cut, &allow_path_a6).is_err(),
                    "{compat} multiply-included LiveConflict: placement must refuse",
                );
                let neutrality = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "PATH_MAX",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(
                    neutrality.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{compat} multiply-included LiveConflict",
                );
                assert_eq!(neutrality.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
            },
        );
    }
}

/// WP-5325, spec/ast.md §4.3.1: skipped `#undef INT64_MAX` / `#undef INT64_MIN`
/// under a non-taken `#ifdef _AIX` arm combined with guarded fallbacks (including
/// the `((-INT64_MAX)-1)` signed-minimum idiom) certify identically under A5+A6
/// in placement and per-command neutrality while refusing under A6 OFF or A5 OFF.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
#[allow(clippy::too_many_lines)]
fn wp5325_skipped_undef_and_signed_min_fallback_hosted_stdint() {
    let dir = scratch::scratch("wp5325-hosted-stdint");
    let dep = "\
#include <stdint.h>
#ifdef _AIX
#undef INT64_MAX
#undef INT64_MIN
#endif
#if !defined(INT64_MAX)
#define INT64_MAX 9223372036854775807LL
#endif
#if !defined(INT64_MIN)
#define INT64_MIN ((-INT64_MAX)-1)
#endif
";
    std::fs::write(dir.join("dep.h"), dep).unwrap();
    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let resource_text = include_str!("../../../resource/include/stdint.h");
    let else_at = wp5296_directive_range(resource_text, "#else\n\n/* C99 7.18.1.1 Exact-width").0;

    for (clang, compat) in
        [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
    {
        for (macro_name, guard_text, expr) in [
            ("INT64_MIN", "#if !defined(INT64_MIN)", "INT64_MIN"),
            ("INT64_MAX", "#if !defined(INT64_MAX)", "INT64_MAX"),
        ] {
            let source = format!(
                "#include \"dep.h\"\nconstexpr auto limit = {expr};\nnamespace legacy {{\nint moved();\n}}\n"
            );
            compile_with_clang(
                clang,
                dir.as_ref(),
                &source,
                &["-std=c++17", "-I", dir.to_str().unwrap()],
            );
            let cut = before(&source, "int moved();");
            let allow_a6 = PlacementOptions::with_a5_allowlist([macro_name])
                .with_a6_observed_configurations(true);
            let allow_no_a6 = PlacementOptions::with_a5_allowlist([macro_name]);
            let expected_a5 = AssumedExternalMacros::Known(BTreeSet::from([macro_name.to_owned()]));

            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17"],
                &source,
                PpRecordScope::Full,
                |u| {
                    let dep_file = u.file("dep.h");
                    let dep_name = u.sm.file_name(dep_file).to_owned();
                    let aix_start = u32::try_from(before(dep, "#ifdef _AIX")).unwrap();
                    let aix_arm = WaivedArmTarget::ConditionalArm {
                        file: dep_name.clone(),
                        chain_id: 0,
                        arm_index: 0,
                        byte_range: (
                            aix_start,
                            aix_start + u32::try_from("#ifdef _AIX".len()).unwrap(),
                        ),
                        condition_text: "#ifdef _AIX".to_owned(),
                    };
                    let guard_chain = if macro_name == "INT64_MAX" { 1 } else { 2 };
                    let guard_start = u32::try_from(before(dep, guard_text)).unwrap();
                    let guard_arm = WaivedArmTarget::ConditionalArm {
                        file: dep_name,
                        chain_id: guard_chain,
                        arm_index: 0,
                        byte_range: (
                            guard_start,
                            guard_start + u32::try_from(guard_text.len()).unwrap(),
                        ),
                        condition_text: guard_text.to_owned(),
                    };
                    let resource =
                        u.sm.file_ids()
                            .find(|&id| u.sm.text(id) == resource_text)
                            .expect("shipped stdint.h");
                    let resource_else = WaivedArmTarget::ConditionalArm {
                        file: u.sm.file_name(resource).to_owned(),
                        chain_id: 3,
                        arm_index: 1,
                        byte_range: (else_at, else_at + 5),
                        condition_text: "#else".to_owned(),
                    };

                    // Strict, A5-OFF, and A6-OFF allowlist refuse.
                    assert!(
                        u.at_opts(cut, &PlacementOptions::off()).is_err(),
                        "{compat} {macro_name}"
                    );
                    assert!(
                        u.at_opts(cut, &PlacementOptions::with_a6()).is_err(),
                        "{compat} {macro_name}"
                    );
                    assert!(u.at_opts(cut, &allow_no_a6).is_err(), "{compat} {macro_name}");
                    let disc_no_a6 =
                        u.at_opts(cut, &PlacementOptions::with_a5_discover_all()).unwrap();
                    assert_eq!(
                        disc_no_a6.assumed_external_macros,
                        AssumedExternalMacros::Unknown,
                        "{compat} {macro_name}",
                    );
                    assert_eq!(
                        disc_no_a6.assumed_observed_arms,
                        AssumedObservedArms::None,
                        "{compat} {macro_name}",
                    );

                    // Discovery + A6 and Allowlist + A6 agree on exact A5 and A6 receipts.
                    for policy in [&discover_a6, &allow_a6] {
                        let ev = u.at_opts(cut, policy).unwrap();
                        assert_eq!(ev.placement.opening, u.ns("legacy"), "{compat} {macro_name}");
                        assert_eq!(
                            ev.assumed_external_macros, expected_a5,
                            "{compat} {macro_name}"
                        );
                        let arms = ev.assumed_observed_arms.known().expect("complete A6 receipts");
                        assert!(arms.contains(&aix_arm), "{compat} {macro_name}: {arms:?}");
                        assert!(arms.contains(&guard_arm), "{compat} {macro_name}: {arms:?}");
                        assert!(arms.contains(&resource_else), "{compat} {macro_name}: {arms:?}");
                    }

                    // Per-command neutrality refuses under A6 OFF and certifies under A6 ON with matching arms.
                    assert_eq!(
                        external_macro_neutrality(u.ast, u.sm, u.pp, macro_name),
                        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                        "{compat} {macro_name}",
                    );
                    let neutrality = external_macro_neutrality_with_options(
                        u.ast,
                        u.sm,
                        u.pp,
                        macro_name,
                        &PlacementOptions::with_a6(),
                    );
                    assert_eq!(
                        neutrality.verdict,
                        ExternalMacroNeutrality::HeadNeutral,
                        "{compat} {macro_name}",
                    );
                    assert_eq!(
                        neutrality.assumptions,
                        PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                        "{compat} {macro_name}",
                    );
                    let n_arms =
                        neutrality.assumed_observed_arms.known().expect("complete neutrality A6");
                    assert!(n_arms.contains(&aix_arm), "{compat} {macro_name}: {n_arms:?}");
                    assert!(n_arms.contains(&guard_arm), "{compat} {macro_name}: {n_arms:?}");
                    assert!(n_arms.contains(&resource_else), "{compat} {macro_name}: {n_arms:?}");
                },
            );
        }
    }
}

/// WP-5325, spec/ast.md §4.3.1: skipped `#undef` and guarded fallback split
/// across two headers, plus the C17 translation-unit route (`-x c`).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5325_skipped_undef_two_header_chain_and_c_tu() {
    let dir = scratch::scratch("wp5325-two-header-and-c");
    std::fs::write(
        dir.join("limits_base.h"),
        "#define LIMIT_MAX 9223372036854775807LL\n#define LIMIT_MIN (-9223372036854775807LL - 1)\n",
    )
    .unwrap();
    let header_a = "#ifdef _AIX\n#undef LIMIT_MAX\n#undef LIMIT_MIN\n#endif\n";
    let header_b = "\
#if !defined(LIMIT_MAX)
#define LIMIT_MAX 9223372036854775807LL
#endif
#if !defined(LIMIT_MIN)
#define LIMIT_MIN ((-LIMIT_MAX)-1)
#endif
";
    std::fs::write(dir.join("a.h"), header_a).unwrap();
    std::fs::write(dir.join("b.h"), header_b).unwrap();

    let cpp_main = "\
#include \"limits_base.h\"
#include \"a.h\"
#include \"b.h\"
static long long lo = LIMIT_MIN;
static long long hi = LIMIT_MAX;
namespace legacy {
int moved();
}
";
    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow_both_a6 = PlacementOptions::with_a5_allowlist(["LIMIT_MIN", "LIMIT_MAX"])
        .with_a6_observed_configurations(true);
    let allow_both_no_a6 = PlacementOptions::with_a5_allowlist(["LIMIT_MIN", "LIMIT_MAX"]);
    let expected_both_a5 = AssumedExternalMacros::Known(BTreeSet::from([
        "LIMIT_MAX".to_owned(),
        "LIMIT_MIN".to_owned(),
    ]));

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], cpp_main, PpRecordScope::Full, |u| {
            let cut = before(cpp_main, "int moved();");
            let a_file = u.file("a.h");
            let b_file = u.file("b.h");
            let aix_arm = WaivedArmTarget::ConditionalArm {
                file: u.sm.file_name(a_file).to_owned(),
                chain_id: 0,
                arm_index: 0,
                byte_range: (0, u32::try_from("#ifdef _AIX".len()).unwrap()),
                condition_text: "#ifdef _AIX".to_owned(),
            };
            let max_text = "#if !defined(LIMIT_MAX)";
            let max_arm = WaivedArmTarget::ConditionalArm {
                file: u.sm.file_name(b_file).to_owned(),
                chain_id: 0,
                arm_index: 0,
                byte_range: (0, u32::try_from(max_text.len()).unwrap()),
                condition_text: max_text.to_owned(),
            };
            let min_text = "#if !defined(LIMIT_MIN)";
            let min_start = u32::try_from(before(header_b, min_text)).unwrap();
            let min_arm = WaivedArmTarget::ConditionalArm {
                file: u.sm.file_name(b_file).to_owned(),
                chain_id: 1,
                arm_index: 0,
                byte_range: (min_start, min_start + u32::try_from(min_text.len()).unwrap()),
                condition_text: min_text.to_owned(),
            };

            assert!(u.at_opts(cut, &PlacementOptions::with_a6()).is_err(), "{compat}");
            assert!(u.at_opts(cut, &allow_both_no_a6).is_err(), "{compat}");
            for policy in [&discover_a6, &allow_both_a6] {
                let ev = u.at_opts(cut, policy).unwrap();
                assert_eq!(ev.placement.opening, u.ns("legacy"), "{compat}");
                assert_eq!(ev.assumed_external_macros, expected_both_a5, "{compat}");
                assert_eq!(
                    ev.assumed_observed_arms,
                    AssumedObservedArms::Known(BTreeSet::from([
                        aix_arm.clone(),
                        max_arm.clone(),
                        min_arm.clone(),
                    ])),
                    "{compat}",
                );
            }
            for (name, guard) in [("LIMIT_MAX", &max_arm), ("LIMIT_MIN", &min_arm)] {
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, name),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{compat} {name}",
                );
                let n = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    name,
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(n.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat} {name}");
                assert_eq!(
                    n.assumed_observed_arms,
                    AssumedObservedArms::Known(BTreeSet::from([aix_arm.clone(), guard.clone()])),
                    "{compat} {name}",
                );
            }
        });

        // C17 TU route (`-x c -std=c17`).
        let c_src = "\
#include \"limits_base.h\"
#include \"a.h\"
#include \"b.h\"
static long long read_min(void) { return LIMIT_MIN; }
int moved(void);
";
        let c_path = dir.join("unit.c");
        std::fs::write(&c_path, c_src).unwrap();
        let mut opts = kiln_driver::front_end::FrontEndOptions::default();
        opts.working_directory = Some(dir.to_path_buf());
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        opts.decl_extents = true;
        let argv: Vec<String> = vec![
            "-x".into(),
            "c".into(),
            "-std=c17".into(),
            compat.into(),
            "-I".into(),
            dir.to_str().unwrap().into(),
            "-fsyntax-only".into(),
            "unit.c".into(),
        ];
        let cut = u32::try_from(before(c_src, "int moved(void);")).unwrap();
        let res = kiln_driver::front_end::run_front_end("kiln", &argv, opts, |fe| {
            let main = fe.main_file.unwrap();
            let pp = fe.pp.record().unwrap();
            let allow_min_a6 = PlacementOptions::with_a5_allowlist(["LIMIT_MIN"])
                .with_a6_observed_configurations(true);
            assert!(
                placement_admissible_with_options(
                    fe.ast,
                    fe.sm,
                    pp,
                    main,
                    cut,
                    &PlacementOptions::with_a5_allowlist(["LIMIT_MIN"]),
                )
                .is_err(),
                "{compat} C17 A6 OFF must refuse",
            );
            for policy in [&discover_a6, &allow_min_a6] {
                let ev = placement_admissible_with_options(fe.ast, fe.sm, pp, main, cut, policy)
                    .unwrap();
                assert_eq!(
                    ev.assumed_external_macros,
                    AssumedExternalMacros::Known(BTreeSet::from(["LIMIT_MIN".to_owned()])),
                    "{compat} C17",
                );
                let arms = ev.assumed_observed_arms.known().expect("complete C17 A6 receipts");
                assert_eq!(arms.len(), 2, "{compat} C17: {arms:?}");
            }
            let n = external_macro_neutrality_with_options(
                fe.ast,
                fe.sm,
                pp,
                "LIMIT_MIN",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(n.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat} C17");
            assert_eq!(n.assumed_observed_arms.known().map(BTreeSet::len), Some(2), "{compat} C17");
        })
        .unwrap();
        assert_eq!(res.errors, 0, "{compat} C17 errors");
        assert_eq!(res.driver_errors, 0, "{compat} C17 driver errors");
    }
}

/// WP-5325, spec/ast.md §4.3.1: fail-closed twins for skipped `#undef` and
/// signed-minimum fallbacks — live `#undef`, live redefinition, live `#define`
/// after skipped `#undef`, multiply-included `LiveConflict`, non-neutral
/// signed-minimum fallbacks, `push_macro`, and `Structure`-only records all
/// stay refused under both placement (`Allowlist + A6`) and neutrality (`A6 ON`).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5325_skipped_undef_refuses_fail_closed_twins() {
    let dir = scratch::scratch("wp5325-fail-closed-twins");
    let allow_a6 = PlacementOptions::with_a5_allowlist(["LIMIT_MAX", "LIMIT_MIN"])
        .with_a6_observed_configurations(true);
    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let base_limits =
        "#define LIMIT_MAX 9223372036854775807LL\n#define LIMIT_MIN (-9223372036854775807LL - 1)\n";

    let cases = [
        (
            "live-undef-aix-defined",
            base_limits,
            "#include \"limits_base.h\"\n#ifdef _AIX\n#undef LIMIT_MAX\n#endif\n#if !defined(LIMIT_MAX)\n#define LIMIT_MAX 9223372036854775807LL\n#endif\n#if !defined(LIMIT_MAX)\n#define LIMIT_MAX 1024LL\n#endif\nstatic long long v = LIMIT_MAX;\nnamespace legacy {\nint moved();\n}\n",
            &["-std=c++17", "-D_AIX=1"][..],
            PpRecordScope::Full,
            "LIMIT_MAX",
        ),
        (
            "live-undef-then-live-redef",
            base_limits,
            "#include \"limits_base.h\"\n#undef LIMIT_MAX\n#define LIMIT_MAX 1024LL\n#if !defined(LIMIT_MAX)\n#define LIMIT_MAX 9223372036854775807LL\n#endif\nstatic long long v = LIMIT_MAX;\nnamespace legacy {\nint moved();\n}\n",
            &["-std=c++17"][..],
            PpRecordScope::Full,
            "LIMIT_MAX",
        ),
        (
            "live-define-after-skipped-undef",
            "",
            "#include \"limits_base.h\"\n#ifdef _AIX\n#undef LIMIT_MAX\n#endif\n#define LIMIT_MAX 9223372036854775807LL\n#if !defined(LIMIT_MAX)\n#define LIMIT_MAX 9223372036854775807LL\n#endif\nstatic long long v = LIMIT_MAX;\nnamespace legacy {\nint moved();\n}\n",
            &["-std=c++17"][..],
            PpRecordScope::Full,
            "LIMIT_MAX",
        ),
        (
            "guarded-plain-int-fallback-for-signed-min",
            base_limits,
            "#include \"limits_base.h\"\n#ifdef _AIX\n#undef LIMIT_MIN\n#endif\n#if !defined(LIMIT_MIN)\n#define LIMIT_MIN 1024LL\n#endif\nstatic long long v = LIMIT_MIN;\nnamespace legacy {\nint moved();\n}\n",
            &["-std=c++17"][..],
            PpRecordScope::Full,
            "LIMIT_MIN",
        ),
        (
            "skipped-undef-in-not-evaluated-elif",
            base_limits,
            "#include \"limits_base.h\"\n#if 1\n#elif defined(_AIX)\n#undef LIMIT_MAX\n#endif\n#if !defined(LIMIT_MAX)\n#define LIMIT_MAX 9223372036854775807LL\n#endif\nstatic long long v = LIMIT_MAX;\nnamespace legacy {\nint moved();\n}\n",
            &["-std=c++17"][..],
            PpRecordScope::Full,
            "LIMIT_MAX",
        ),
        (
            "live-redef-after-fallback",
            base_limits,
            "#include \"limits_base.h\"\n#ifdef _AIX\n#undef LIMIT_MAX\n#endif\n#if !defined(LIMIT_MAX)\n#define LIMIT_MAX 9223372036854775807LL\n#endif\n#define LIMIT_MAX 1024LL\nstatic long long v = LIMIT_MAX;\nnamespace legacy {\nint moved();\n}\n",
            &["-std=c++17"][..],
            PpRecordScope::Full,
            "LIMIT_MAX",
        ),
        (
            "guarded-fallback-differing-int-value",
            base_limits,
            "#include \"limits_base.h\"\n#ifdef _AIX\n#undef LIMIT_MAX\n#endif\n#if !defined(LIMIT_MAX)\n#define LIMIT_MAX 1024LL\n#endif\nstatic long long v = LIMIT_MAX;\nnamespace legacy {\nint moved();\n}\n",
            &["-std=c++17"][..],
            PpRecordScope::Full,
            "LIMIT_MAX",
        ),
        (
            "guarded-fallback-differing-signed-min-value",
            base_limits,
            "#include \"limits_base.h\"\n#ifdef _AIX\n#undef LIMIT_MIN\n#endif\n#if !defined(LIMIT_MIN)\n#define LIMIT_MIN (-1024LL - 1)\n#endif\nstatic long long v = LIMIT_MIN;\nnamespace legacy {\nint moved();\n}\n",
            &["-std=c++17"][..],
            PpRecordScope::Full,
            "LIMIT_MIN",
        ),
        (
            "non-neutral-signed-min-keyword",
            base_limits,
            "#include \"limits_base.h\"\n#ifdef _AIX\n#undef LIMIT_MIN\n#endif\n#if !defined(LIMIT_MIN)\n#define LIMIT_MIN ((-namespace)-1)\n#endif\nstatic long long v = LIMIT_MIN;\nnamespace legacy {\nint moved();\n}\n",
            &["-std=c++17"][..],
            PpRecordScope::Full,
            "LIMIT_MIN",
        ),
        (
            "non-neutral-signed-min-float",
            base_limits,
            "#include \"limits_base.h\"\n#ifdef _AIX\n#undef LIMIT_MIN\n#endif\n#if !defined(LIMIT_MIN)\n#define LIMIT_MIN ((-1.0)-1)\n#endif\nstatic long long v = LIMIT_MIN;\nnamespace legacy {\nint moved();\n}\n",
            &["-std=c++17"][..],
            PpRecordScope::Full,
            "LIMIT_MIN",
        ),
        (
            "non-neutral-signed-min-paste",
            base_limits,
            "#include \"limits_base.h\"\n#ifdef _AIX\n#undef LIMIT_MIN\n#endif\n#if !defined(LIMIT_MIN)\n#define LIMIT_MIN ((-a ## b)-1)\n#endif\nstatic long long v = LIMIT_MIN;\nnamespace legacy {\nint moved();\n}\n",
            &["-std=c++17"][..],
            PpRecordScope::Full,
            "LIMIT_MIN",
        ),
        (
            "skipped-undef-with-polluted-fallback",
            base_limits,
            "#include \"limits_base.h\"\n#ifdef _AIX\n#undef LIMIT_MAX\n#endif\n#if !defined(LIMIT_MAX)\n#define LIMIT_MAX 9223372036854775807LL\n#define POLLUTE 1\n#endif\nstatic long long v = LIMIT_MAX;\nnamespace legacy {\nint moved();\n}\n",
            &["-std=c++17"][..],
            PpRecordScope::Full,
            "LIMIT_MAX",
        ),
        (
            "skipped-undef-with-push-macro",
            base_limits,
            "#include \"limits_base.h\"\n#pragma push_macro(\"LIMIT_MAX\")\n#ifdef _AIX\n#undef LIMIT_MAX\n#endif\n#if !defined(LIMIT_MAX)\n#define LIMIT_MAX 9223372036854775807LL\n#endif\nstatic long long v = LIMIT_MAX;\nnamespace legacy {\nint moved();\n}\n",
            &["-std=c++17"][..],
            PpRecordScope::Full,
            "LIMIT_MAX",
        ),
        (
            "structure-only-record",
            base_limits,
            "#include \"limits_base.h\"\n#ifdef _AIX\n#undef LIMIT_MAX\n#endif\n#if !defined(LIMIT_MAX)\n#define LIMIT_MAX 9223372036854775807LL\n#endif\nstatic long long v = LIMIT_MAX;\nnamespace legacy {\nint moved();\n}\n",
            &["-std=c++17"][..],
            PpRecordScope::Structure,
            "LIMIT_MAX",
        ),
    ];

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for &(label, defs, main_src, flags, scope, queried) in &cases {
            std::fs::write(dir.join("limits_base.h"), defs).unwrap();
            with_front_end(dir.as_ref(), compat, flags, main_src, scope, |u| {
                let cut = before(main_src, "int moved();");
                assert!(
                    u.at_opts(cut, &allow_a6).is_err(),
                    "{compat} {label}: placement must refuse",
                );
                if let Ok(ev) = u.at_opts(cut, &discover_a6) {
                    assert_eq!(
                        ev.assumed_external_macros,
                        AssumedExternalMacros::Unknown,
                        "{compat} {label}: discover+a6 must not certify Known",
                    );
                }
                let neutrality = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    queried,
                    &PlacementOptions::with_a6(),
                );
                assert_ne!(
                    neutrality.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{compat} {label}: neutrality must refuse",
                );
                assert_eq!(
                    neutrality.assumed_observed_arms,
                    AssumedObservedArms::None,
                    "{compat} {label}",
                );
            });
        }

        // Skipped `#undef` inside a forced `-include` (`IncKind::CommandLine`) or
        // `#import` (`IncKind::Import`) must not be accepted as an entered
        // `#include` / `#include_next` arm.
        std::fs::write(dir.join("limits_base.h"), base_limits).unwrap();
        let forced_prefix = dir.join("undef_prefix.h");
        std::fs::write(
            &forced_prefix,
            "#include \"limits_base.h\"\n#ifdef _AIX\n#undef LIMIT_MAX\n#endif\n",
        )
        .unwrap();
        let forced_main = "\
#if !defined(LIMIT_MAX)
#define LIMIT_MAX 9223372036854775807LL
#endif
static long long v = LIMIT_MAX;
namespace legacy {
int moved();
}
";
        let forced_path = forced_prefix.to_string_lossy().into_owned();
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-include", &forced_path],
            forced_main,
            PpRecordScope::Full,
            |u| {
                let cut = before(forced_main, "int moved();");
                assert!(
                    u.at_opts(cut, &allow_a6).is_err(),
                    "{compat} skipped-undef-in-forced-include: placement must refuse",
                );
                if let Ok(ev) = u.at_opts(cut, &discover_a6) {
                    assert_eq!(
                        ev.assumed_external_macros,
                        AssumedExternalMacros::Unknown,
                        "{compat} skipped-undef-in-forced-include: discover+a6 must stay Unknown",
                    );
                }
                let neutrality = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LIMIT_MAX",
                    &PlacementOptions::with_a6(),
                );
                assert_ne!(
                    neutrality.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{compat} skipped-undef-in-forced-include: neutrality must refuse",
                );
                assert_eq!(neutrality.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
            },
        );

        std::fs::write(dir.join("undef_imp.h"), "#ifdef _AIX\n#undef LIMIT_MAX\n#endif\n").unwrap();
        let import_main = "\
#include \"limits_base.h\"
#import \"undef_imp.h\"
#if !defined(LIMIT_MAX)
#define LIMIT_MAX 9223372036854775807LL
#endif
static long long v = LIMIT_MAX;
namespace legacy {
int moved();
}
";
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-Wno-deprecated"],
            import_main,
            PpRecordScope::Full,
            |u| {
                let cut = before(import_main, "int moved();");
                assert!(
                    u.at_opts(cut, &allow_a6).is_err(),
                    "{compat} skipped-undef-in-import: placement must refuse",
                );
                if let Ok(ev) = u.at_opts(cut, &discover_a6) {
                    assert_eq!(
                        ev.assumed_external_macros,
                        AssumedExternalMacros::Unknown,
                        "{compat} skipped-undef-in-import: discover+a6 must stay Unknown",
                    );
                }
                let neutrality = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LIMIT_MAX",
                    &PlacementOptions::with_a6(),
                );
                assert_ne!(
                    neutrality.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{compat} skipped-undef-in-import: neutrality must refuse",
                );
                assert_eq!(neutrality.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
            },
        );

        // Multiply-included header where `#ifdef OUTER_LIVE` wrapping `#ifdef _AIX / #undef`
        // is live in one inclusion and skipped in another (`LiveConflict`).
        let multi_aix = "\
#ifdef OUTER_LIVE
#ifdef _AIX
#undef LIMIT_MAX
#endif
#endif
int prevent_include_guard();
";
        let multi_main = "\
#include \"limits_base.h\"
#define OUTER_LIVE 1
#include \"multi_aix.h\"
#undef OUTER_LIVE
#include \"multi_aix.h\"
#if !defined(LIMIT_MAX)
#define LIMIT_MAX 9223372036854775807LL
#endif
static long long v = LIMIT_MAX;
namespace legacy {
int moved();
}
";
        std::fs::write(dir.join("limits_base.h"), base_limits).unwrap();
        std::fs::write(dir.join("multi_aix.h"), multi_aix).unwrap();
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            multi_main,
            PpRecordScope::Full,
            |u| {
                let cut = before(multi_main, "int moved();");
                assert!(
                    u.at_opts(cut, &allow_a6).is_err(),
                    "{compat} multiply-included LiveConflict: placement must refuse",
                );
                let neutrality = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LIMIT_MAX",
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(
                    neutrality.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{compat} multiply-included LiveConflict",
                );
                assert_eq!(neutrality.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
            },
        );
    }
}

/// WP-5325, spec/ast.md §4.3.1: when A6 is enabled and an exact admissible
/// `A5(Known) + non-empty A6(Known)` pair exists for the same hazard, an
/// `Unknown` standalone A5 waiver steps aside in both the placement walk and
/// diagnostic `placement_hazards` report (inline and through entered child
/// headers), while A6 OFF keeps `Unknown` with the same `Ok` verdict and
/// inadmissible or absent pairs keep standalone `Unknown` A5.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5325_unknown_a5_waiver_precedence_and_keep_unknown_twins() {
    let dir = scratch::scratch("wp5325-a5-precedence");
    let sys_dir = dir.join("sys");
    std::fs::create_dir_all(&sys_dir).unwrap();
    std::fs::write(
        sys_dir.join("limits_defs.h"),
        "#define LIMIT_MAX 9223372036854775807LL\n#define PATH_LIMIT 4096\n",
    )
    .unwrap();

    let arm_conditions = |arms: &AssumedObservedArms| -> BTreeSet<String> {
        arms.known()
            .expect("expected known A6 arms")
            .iter()
            .map(|target| match target {
                WaivedArmTarget::ConditionalArm { condition_text, .. } => condition_text.clone(),
                WaivedArmTarget::SkippedInclude { include_text, .. } => include_text.clone(),
            })
            .collect()
    };

    let undef_body = "\
#include <limits_defs.h>
#ifdef _AIX
#undef LIMIT_MAX
#endif
#if !defined(LIMIT_MAX)
#define LIMIT_MAX 9223372036854775807LL
#endif
static long long limit_val = LIMIT_MAX;
";
    let alias_body = "\
#include <limits_defs.h>
#if !defined(PATH_LIMIT)
#if defined(__MVS__)
#define PATH_LIMIT _XOPEN_PATH_LIMIT
#endif
#endif
static int path_buf[PATH_LIMIT];
";
    std::fs::write(dir.join("undef_hdr.h"), undef_body).unwrap();
    std::fs::write(dir.join("alias_hdr.h"), alias_body).unwrap();

    let isystem = format!("-isystem{}", sys_dir.display());
    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let discover_no_a6 = PlacementOptions::with_a5_discover_all();
    let allow_other_a6 =
        PlacementOptions::with_a5_allowlist(["OTHER"]).with_a6_observed_configurations(true);

    let defer_cases: [(&str, String, &str, &[&str], ExternalMacroUnknown); 4] = [
        (
            "inline-skipped-undef",
            format!("{undef_body}namespace legacy {{\nint moved();\n}}\n"),
            "LIMIT_MAX",
            &["#ifdef _AIX", "#if !defined(LIMIT_MAX)"],
            ExternalMacroUnknown::UndefRedefChain,
        ),
        (
            "child-header-skipped-undef",
            "#include \"undef_hdr.h\"\nnamespace legacy {\nint moved();\n}\n".to_owned(),
            "LIMIT_MAX",
            &["#ifdef _AIX", "#if !defined(LIMIT_MAX)"],
            ExternalMacroUnknown::UndefRedefChain,
        ),
        (
            "inline-guarded-alias",
            format!("{alias_body}namespace legacy {{\nint moved();\n}}\n"),
            "PATH_LIMIT",
            &["#if !defined(PATH_LIMIT)"],
            ExternalMacroUnknown::MacroAlias,
        ),
        (
            "child-header-guarded-alias",
            "#include \"alias_hdr.h\"\nnamespace legacy {\nint moved();\n}\n".to_owned(),
            "PATH_LIMIT",
            &["#if !defined(PATH_LIMIT)"],
            ExternalMacroUnknown::MacroAlias,
        ),
    ];

    // Keep-Unknown fixtures:
    // 1. LiveConflict in a multiply-included header invalidates the A5+A6 pair.
    std::fs::write(
        dir.join("conflict.h"),
        "\
#ifdef _AIX
#undef LIMIT_MAX
#endif
#if !defined(LIMIT_MAX)
#define LIMIT_MAX 9223372036854775807LL
#endif
static_assert(LIMIT_MAX > 0);
",
    )
    .unwrap();
    let live_conflict_src = "\
#include <limits_defs.h>
#include \"conflict.h\"
#define _AIX 1
#include \"conflict.h\"
namespace legacy {
int moved();
}
";
    // 2. Standalone Unknown A5 + standalone A6 (no exact A5+A6 pair).
    let a6_only_coexist_src = "\
#ifdef EXT_OPEN
#endif
#define ALIAS EXT_OPEN
#ifdef ALT
static int skipped_use = ALIAS;
#endif
namespace legacy {
int moved();
}
";
    // 3. Mixed entered child header: exact LIMIT_MAX + irreducible BAD_ALIAS.
    std::fs::write(
        dir.join("mixed.h"),
        "\
#include <limits_defs.h>
#ifdef _AIX
#undef LIMIT_MAX
#endif
#if !defined(LIMIT_MAX)
#define LIMIT_MAX 9223372036854775807LL
#endif
#ifdef EXT_OPEN
#endif
#define BAD_ALIAS EXT_OPEN
constexpr int EXT_OPEN = 1;
static long long mixed_limit = LIMIT_MAX;
static int mixed_alias = BAD_ALIAS;
",
    )
    .unwrap();
    let mixed_child_src = "\
#include \"mixed.h\"
namespace legacy {
int moved();
}
";

    let allow_limit_a6 =
        PlacementOptions::with_a5_allowlist(["LIMIT_MAX"]).with_a6_observed_configurations(true);

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (label, source, macro_name, expected_conds, expected_unknown_reason) in &defer_cases {
            let allow_exact_a6 = PlacementOptions::with_a5_allowlist([*macro_name])
                .with_a6_observed_configurations(true);
            let allow_exact_no_a6 = PlacementOptions::with_a5_allowlist([*macro_name]);
            let expected_a5 =
                AssumedExternalMacros::Known(BTreeSet::from([(*macro_name).to_owned()]));
            let expected_cond_set: BTreeSet<String> =
                expected_conds.iter().map(|s| (*s).to_owned()).collect();

            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", &isystem],
                source,
                PpRecordScope::Full,
                |u| {
                    let cut = before(source, "int moved();");

                    for (policy_name, opts) in
                        [("discover+a6", &discover_a6), ("allowlist+a6", &allow_exact_a6)]
                    {
                        let ev = u
                            .at_opts(cut, opts)
                            .unwrap_or_else(|e| panic!("{label} {compat} {policy_name}: {e:?}"));
                        assert_eq!(
                            ev.assumed_external_macros, expected_a5,
                            "{label} {compat} {policy_name}"
                        );
                        assert_eq!(
                            arm_conditions(&ev.assumed_observed_arms),
                            expected_cond_set,
                            "{label} {compat} {policy_name}"
                        );
                        assert!(
                            ev.assumptions.contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
                        );
                        assert!(
                            ev.assumptions
                                .contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                        );

                        let rep = u.hazards(cut, opts);
                        assert!(rep.verdict.is_ok(), "{label} {compat} {policy_name}");
                        assert!(
                            rep.first_unknown_a5.is_none(),
                            "{label} {compat} {policy_name}: unexpected first_unknown_a5 {:?}",
                            rep.first_unknown_a5
                        );
                        assert!(
                            rep.hazards.iter().all(|h| {
                                h.a5_macros != AssumedExternalMacros::Unknown
                                    && h.a5_unknown_reason.is_none()
                            }),
                            "{label} {compat} {policy_name}: unexpected Unknown hazard {:?}",
                            rep.hazards
                        );
                        assert!(
                            rep.hazards.iter().any(|h| {
                                h.a5_macros == expected_a5
                                    && h.waived_by
                                        .contains(PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL)
                                    && h.waived_by
                                        .contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS)
                            }),
                            "{label} {compat} {policy_name}: missing A5+A6 waived hazard {:?}",
                            rep.hazards
                        );
                    }

                    // A6 OFF: verdict unchanged (Ok), standalone Unknown A5 kept, no A6 arms.
                    let ev_no_a6 = u
                        .at_opts(cut, &discover_no_a6)
                        .unwrap_or_else(|e| panic!("{label} {compat} discover-no-a6: {e:?}"));
                    assert_eq!(
                        ev_no_a6.assumed_external_macros,
                        AssumedExternalMacros::Unknown,
                        "{label} {compat} discover-no-a6"
                    );
                    assert_eq!(
                        ev_no_a6.assumed_observed_arms,
                        AssumedObservedArms::None,
                        "{label} {compat} discover-no-a6"
                    );
                    let rep_no_a6 = u.hazards(cut, &discover_no_a6);
                    assert_eq!(
                        rep_no_a6.first_unknown_a5.as_ref().map(|c| c.reason),
                        Some(*expected_unknown_reason),
                        "{label} {compat} discover-no-a6"
                    );

                    assert!(
                        u.at_opts(cut, &allow_other_a6).is_err(),
                        "{label} {compat} allow-other+a6 must refuse"
                    );
                    assert!(
                        u.at_opts(cut, &allow_exact_no_a6).is_err(),
                        "{label} {compat} allow-exact-no-a6 must refuse"
                    );
                },
            );
        }

        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", &isystem],
            live_conflict_src,
            PpRecordScope::Full,
            |u| {
                let cut = before(live_conflict_src, "int moved();");
                let ev = u.at_opts(cut, &discover_a6).expect("LiveConflict DiscoverAll+A6 Ok");
                assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::Unknown, "{compat}");
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
                assert!(!ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
                assert!(u.hazards(cut, &discover_a6).first_unknown_a5.is_some(), "{compat}");
                assert!(u.at_opts(cut, &allow_limit_a6).is_err(), "{compat} LiveConflict refuses");
            },
        );

        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            a6_only_coexist_src,
            PpRecordScope::Full,
            |u| {
                let cut = before(a6_only_coexist_src, "int moved();");
                let ev = u.at_opts(cut, &discover_a6).expect("A6-only coexist DiscoverAll+A6 Ok");
                assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::Unknown, "{compat}");
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
                assert!(!ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS));
                assert_eq!(
                    u.hazards(cut, &discover_a6).first_unknown_a5.as_ref().map(|c| c.reason),
                    Some(ExternalMacroUnknown::MacroAlias),
                    "{compat}"
                );
            },
        );

        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", &isystem],
            mixed_child_src,
            PpRecordScope::Full,
            |u| {
                let cut = before(mixed_child_src, "int moved();");
                let ev = u.at_opts(cut, &discover_a6).expect("mixed child DiscoverAll+A6 Ok");
                assert_eq!(ev.assumed_external_macros, AssumedExternalMacros::Unknown, "{compat}");
                assert_eq!(
                    arm_conditions(&ev.assumed_observed_arms),
                    BTreeSet::from([
                        "#ifdef _AIX".to_owned(),
                        "#if !defined(LIMIT_MAX)".to_owned()
                    ]),
                    "{compat}"
                );
                assert!(u.at_opts(cut, &allow_limit_a6).is_err(), "{compat} BAD_ALIAS refuses");
            },
        );
    }
}

fn wp5313_query(u: &Unit<'_>, name: &str, expected: &ExternalMacroNeutrality) {
    for options in [PlacementOptions::off(), PlacementOptions::with_a6()] {
        let result = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, name, &options);
        assert_eq!(&result.verdict, expected, "{name} {options:?}");
        assert_eq!(result.assumptions, PlacementAssumptions::NONE, "{name}");
        assert_eq!(result.assumed_observed_arms, AssumedObservedArms::None, "{name}");
    }
}

/// [cpp.cond], [cpp.replace]: both switch and empty bodies can be checked
/// from read text. A separate [cpp.concat] obligation still propagates.
#[test]
fn wp5313_statement_blocker_and_logging_paste() {
    let dir = scratch::scratch("wp5313-statement-blocker");
    let source = r"
#ifdef __INTEL_COMPILER
#define GTEST_AMBIGUOUS_ELSE_BLOCKER_
#else
#define GTEST_AMBIGUOUS_ELSE_BLOCKER_ \
  switch (0)                          \
  case 0:                             \
  default:  // NOLINT
#endif
#define GTEST_LOG_(severity) GTEST_##severity
#define GTEST_CHECK_(condition) GTEST_AMBIGUOUS_ELSE_BLOCKER_ \
  if (condition) ; else (void)GTEST_LOG_(FATAL)
enum { GTEST_FATAL = 0 };
void f(bool b) { GTEST_CHECK_(b); }
";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for args in [&["-std=c++17"][..], &["-std=c++17", "-D__INTEL_COMPILER"]] {
            for (src, expected) in [
                (
                    source.to_owned(),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::TokenPaste),
                ),
                (source.replace("GTEST_##severity", "(0)"), ExternalMacroNeutrality::HeadNeutral),
            ] {
                with_front_end(dir.as_ref(), compat, args, &src, PpRecordScope::Full, |u| {
                    let blocker = "GTEST_AMBIGUOUS_ELSE_BLOCKER_";
                    assert!(u.pp.skipped_macros().iter().any(|d| d.name() == Some(blocker)));
                    wp5313_query(&u, blocker, &ExternalMacroNeutrality::HeadNeutral);
                    wp5313_query(&u, "GTEST_LOG_", &expected);
                    wp5313_query(&u, "GTEST_CHECK_", &expected);
                });
            }
        }
    }
}

/// [cpp.replace]: each alternative must stand on its own with the exact
/// signature. In particular, never resolve skipped names in the live arm.
#[test]
fn wp5313_skipped_sibling_definitions_require_independent_bodies() {
    let dir = scratch::scratch("wp5313-skipped-siblings");
    let src = include_str!("fixtures/wp5313-skipped-siblings.cpp");
    let guards = include_str!("fixtures/wp5313-skipped-guards.cpp");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        // Use a separate unit: the sibling fixture redefines the keyword
        // `default` and would independently invalidate the switch bodies.
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], guards, PpRecordScope::Full, |u| {
            wp5313_query(&u, "CLEAN", &ExternalMacroNeutrality::HeadNeutral);
            for name in [
                "TRI_SPLICE",
                "TRI_BRACE",
                "TRI_PASTE",
                "COMMENT",
                "SPLICE",
                "LIVE_UNDEF",
                "SKIPPED_UNDEF",
                "STACK",
            ] {
                wp5313_query(
                    &u,
                    name,
                    &ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                );
            }
        });
        with_front_end(dir.as_ref(), compat, &["-DCMD={"], src, PpRecordScope::Full, |u| {
            // `wp5313-skipped-siblings.cpp` contains `#define UNSAFE _Pragma("push_macro")`
            // inside the skipped `#if 0` arm. Because skipped `#define` pragma bodies
            // are recorded unconditionally without a referenced-name filter, sibling
            // macros in the same TU require A6 with that `#if 0` arm receipted.
            for name in ["SIMPLE", "PAIR", "ZERO"] {
                let off = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    name,
                    &PlacementOptions::off(),
                );
                assert_eq!(
                    off.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::PushPopMacro),
                    "{name} A6 off"
                );
                let on = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    name,
                    &PlacementOptions::with_a6(),
                );
                assert_eq!(on.verdict, ExternalMacroNeutrality::HeadNeutral, "{name} A6 on");
                assert_eq!(
                    on.assumptions,
                    PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS,
                    "{name} A6 on"
                );
                let arms = on.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), 1, "{name} A6 on: {arms:?}");
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::ConditionalArm { condition_text, .. }
                            if condition_text == "#if 0"
                    )),
                    "{name} A6 on: missing #if 0 in {arms:?}"
                );
            }
            for name in [
                "INDIRECT",
                "LATER",
                "FROM_COMMAND",
                "KEYWORD",
                "OPEN",
                "CLOSE",
                "SCOPE",
                "BAD_PARENS",
                "BAD_BRACKETS",
                "STRAY",
                "EXTENSION",
                "UNSAFE",
                "PASTED",
                "STRINGIFIED",
                "KIND",
                "ARITY",
                "RENAMED",
                "VARIADIC",
                "MULTIPLE",
            ] {
                wp5313_query(
                    &u,
                    name,
                    &ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                );
            }
            wp5313_query(
                &u,
                "CALLER",
                &ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias),
            );
            let verdict = external_macro_neutrality(u.ast, u.sm, u.pp, "BAD_LIVE");
            assert!(matches!(&verdict, ExternalMacroNeutrality::NonNeutral(p)
                if p.reason == NonNeutralMacroReason::ScopeKeyword
                    && p.line as usize == src.lines().position(|s| s.starts_with("#define BAD_LIVE namespace")).unwrap() + 1));
            wp5313_query(&u, "LIVE_ALIAS", &verdict);
        });
    }
}

/// [cpp.include]: sibling proof discharges no unread text. Only the unread
/// inclusion contributes a receipt under A6.
#[test]
fn wp5313_sibling_proof_preserves_unread_include_obligation() {
    let dir = scratch::scratch("wp5313-unread");
    std::fs::write(dir.join("hidden.h"), "#define BLOCK namespace evil {\n").unwrap();
    let inc = "#include \"hidden.h\"";
    let src = format!(
        "#ifdef OTHER\n#define BLOCK\n{inc}\n#else\n#define BLOCK switch (0) case 0: default:\n#endif\n"
    );
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &[], &src, PpRecordScope::Full, |u| {
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "BLOCK"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::NeverEnteredHeader)
            );
            let ev = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "BLOCK",
                &PlacementOptions::with_a6(),
            );
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral);
            assert_eq!(ev.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
            assert_eq!(
                ev.assumed_observed_arms,
                AssumedObservedArms::Known(
                    [WaivedArmTarget::SkippedInclude {
                        file: u.sm.file_name(u.main).to_owned(),
                        chain_id: 0,
                        arm_index: 0,
                        byte_range: wp5296_directive_range(&src, inc),
                        include_text: inc.to_owned(),
                    }]
                    .into()
                )
            );
        });
    }
}

#[path = "placement/wp5314.rs"]
mod wp5314;

/// WP-5318: An object-like file macro aliasing a preceding file-scope unscoped
/// enumerator (`[dcl.enum]`) in the same inclusion instance proves
/// `HeadNeutral` in `external_macro_neutrality` /
/// `external_macro_neutrality_with_options` when untested in `[cpp.cond]`,
/// agreeing with A5+A6 placement for system headers while preserving A6-off
/// never-entered-header checks and conservative user-alias placement.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5318_enumerator_alias_neutrality_and_placement() {
    let dir = scratch::scratch("wp5318-enum-alias");
    let a6_on = PlacementOptions::with_a6();
    let a6_off = PlacementOptions::off();
    let discover = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow =
        PlacementOptions::with_a5_allowlist(["RLIMIT_RSS"]).with_a6_observed_configurations(true);
    let empty_allow =
        PlacementOptions::with_a5_allowlist([] as [&str; 0]).with_a6_observed_configurations(true);

    // 1. System-header enumerator aliases (glibc-style, parenthesized,
    //    extern "C"-wrapped) and numeric literal control agree across
    //    placement A5+A6 and external-macro neutrality.
    let system = dir.join("sys");
    std::fs::create_dir(&system).unwrap();
    let sys_args = ["-isystem", system.to_str().unwrap()];
    let program = "\
#include <resource_fixture.h>
#define MY_RSS RLIMIT_RSS
static int memory_limit() {
#ifdef RLIMIT_RSS
  return RLIMIT_RSS;
#else
  return 0;
#endif
}
namespace legacy {
int move();
int stay();
}
";
    let cut = before(program, "int stay();");
    for (label, header) in [
        (
            "glibc-style",
            "enum __rlimit_resource {\n  __RLIMIT_RSS = 5,\n#define RLIMIT_RSS __RLIMIT_RSS\n};\n",
        ),
        (
            "parenthesized",
            "enum __rlimit_resource {\n  __RLIMIT_RSS = 5,\n};\n#define RLIMIT_RSS (__RLIMIT_RSS)\n",
        ),
        (
            "extern-c",
            "extern \"C\" {\nenum __rlimit_resource {\n  __RLIMIT_RSS = 5,\n#define RLIMIT_RSS __RLIMIT_RSS\n};\n}\n",
        ),
        ("numeric-control", "#define RLIMIT_RSS 5\n"),
    ] {
        std::fs::write(system.join("resource_fixture.h"), header).unwrap();
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &sys_args, program, PpRecordScope::Full, |u| {
                for refused in [&a6_off, &a6_on, &empty_allow] {
                    assert!(u.at_opts(cut, refused).is_err(), "{label} {compat} {refused:?}");
                }
                let found = u.at_opts(cut, &discover).unwrap();
                assert_eq!(found.placement.opening, u.ns("legacy"), "{label} {compat}");
                assert_eq!(
                    found.assumed_external_macros,
                    AssumedExternalMacros::Known(["RLIMIT_RSS".to_owned()].into()),
                    "{label} {compat}"
                );
                assert_eq!(found.assumed_observed_arms, AssumedObservedArms::None);
                assert_eq!(u.at_opts(cut, &allow), Ok(found), "{label} {compat}");

                for query in ["RLIMIT_RSS", "MY_RSS"] {
                    assert_eq!(
                        external_macro_neutrality(u.ast, u.sm, u.pp, query),
                        ExternalMacroNeutrality::HeadNeutral,
                        "{label} {compat} {query} A6 off"
                    );
                    let ev =
                        external_macro_neutrality_with_options(u.ast, u.sm, u.pp, query, &a6_on);
                    assert_eq!(
                        ev.verdict,
                        ExternalMacroNeutrality::HeadNeutral,
                        "{label} {compat} {query} A6 on"
                    );
                    assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
                    assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);
                }
            });
        }
    }

    // 2. Header-free user enum control + value-context use: neutrality proves
    //    `HeadNeutral`, while user-defined alias placement stays conservative.
    std::fs::write(
        dir.join("user_resource.h"),
        "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n",
    )
    .unwrap();
    let user_prog = "\
#include \"user_resource.h\"
static int memory_limit() {
#ifdef RLIMIT_RSS
  return RLIMIT_RSS;
#else
  return 0;
#endif
}
static int direct_value = RLIMIT_RSS;
namespace legacy {
int move();
int stay();
}
";
    let user_cut = before(user_prog, "int stay();");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &[], user_prog, PpRecordScope::Full, |u| {
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "RLIMIT_RSS"),
                ExternalMacroNeutrality::HeadNeutral,
                "{compat} user enum control A6 off"
            );
            let ev =
                external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "RLIMIT_RSS", &a6_on);
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat} A6 on");
            assert_eq!(ev.assumptions, PlacementAssumptions::NONE);
            assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None);

            // User-defined alias in value context stays conservative in placement.
            let found = u.at_opts(user_cut, &discover).unwrap();
            assert_eq!(
                found.assumed_external_macros,
                AssumedExternalMacros::Unknown,
                "{compat} user value-context alias stays Unknown in placement"
            );
            assert!(u.at_opts(user_cut, &allow).is_err(), "{compat} allowlist refuses Unknown");
        });
    }

    // 3. Never-entered skipped `#include` stays `Unknown(NeverEnteredHeader)`
    //    under A6 OFF and certifies with exact `SkippedInclude` receipt under A6 ON.
    let with_skipped_inc = "\
#if 0
#include \"missing_optional_header.h\"
#endif
enum __rlimit_resource {
  __RLIMIT_RSS = 5,
#define RLIMIT_RSS __RLIMIT_RSS
};
int x = RLIMIT_RSS;
";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &[], with_skipped_inc, PpRecordScope::Full, |u| {
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "RLIMIT_RSS"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::NeverEnteredHeader),
                "{compat} A6 off must refuse never-entered header"
            );
            let off_ev =
                external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "RLIMIT_RSS", &a6_off);
            assert_eq!(
                off_ev.verdict,
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::NeverEnteredHeader),
                "{compat} explicit A6 off must refuse never-entered header"
            );
            assert_eq!(off_ev.assumptions, PlacementAssumptions::NONE);
            assert_eq!(off_ev.assumed_observed_arms, AssumedObservedArms::None);

            let on_ev =
                external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "RLIMIT_RSS", &a6_on);
            assert_eq!(on_ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat} A6 on");
            assert_eq!(on_ev.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
            let arms = on_ev.assumed_observed_arms.known().expect("known skipped-include receipt");
            assert_eq!(arms.len(), 1);
            assert!(arms.iter().any(|arm| matches!(
                arm,
                WaivedArmTarget::SkippedInclude { include_text, .. }
                    if include_text == "#include \"missing_optional_header.h\""
            )));
        });
    }

    // 4. File-scope namespace enumerators (named, inline, and anonymous
    //    namespaces) certify `HeadNeutral` under both A6 off and A6 on.
    for (label, src) in [
        (
            "named-namespace-enum",
            "namespace ns { enum E { __RLIMIT_RSS = 5 }; }\n#define RLIMIT_RSS __RLIMIT_RSS\n",
        ),
        (
            "inline-namespace-enum",
            "inline namespace inl { enum E { __RLIMIT_RSS = 5 }; }\n#define RLIMIT_RSS __RLIMIT_RSS\n",
        ),
        (
            "anon-namespace-enum",
            "namespace { enum E { __RLIMIT_RSS = 5 }; }\n#define RLIMIT_RSS __RLIMIT_RSS\n",
        ),
    ] {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, "RLIMIT_RSS"),
                    ExternalMacroNeutrality::HeadNeutral,
                    "{label} {compat} A6 off"
                );
                let ev =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "RLIMIT_RSS", &a6_on);
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{label} {compat} A6 on"
                );
                assert_eq!(ev.assumptions, PlacementAssumptions::NONE, "{label} {compat}");
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{label} {compat}");
            });
        }
    }
}

/// WP-5318: Fail-closed twins for enumerator-alias external-macro neutrality
/// covering `[cpp.cond]` conditional tests (direct, expanded, pasted, and
/// unevaluated), `[lex.name]` UTF-8 identifiers, `[lex.trigraph]` trigraph
/// line splices, and `[dcl.enum]` scoping and ordering constraints.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5318_enumerator_alias_fail_closed_twins() {
    let dir = scratch::scratch("wp5318-fail-closed");
    std::fs::write(dir.join("enum_only.h"), "enum { __RLIMIT_RSS = 5 };\n").unwrap();
    std::fs::write(dir.join("alias_only.h"), "#define RLIMIT_RSS __RLIMIT_RSS\n").unwrap();

    let a6_on = PlacementOptions::with_a6();
    let unknown_alias = ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::MacroAlias);

    let unknown_cases: &[(&str, &[&str], &str, ExternalMacroNeutrality)] = &[
        (
            "live-unknown-macro-target",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#define __RLIMIT_RSS OTHER_UNDEF\n",
            unknown_alias.clone(),
        ),
        (
            "skipped-macro-target",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#if 0\n#define __RLIMIT_RSS 5\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "live-undef-target",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#undef __RLIMIT_RSS\n",
            unknown_alias.clone(),
        ),
        (
            "skipped-undef-target",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#if 0\n#undef __RLIMIT_RSS\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "push-macro-target",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#pragma push_macro(\"__RLIMIT_RSS\")\n",
            unknown_alias.clone(),
        ),
        (
            "ifdef-target",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#ifdef __RLIMIT_RSS\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "if-defined-target",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#if defined(__RLIMIT_RSS)\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "elif-defined-target-evaluated",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#if 0\n#elif defined(__RLIMIT_RSS)\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "elif-defined-target-unevaluated",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#if 1\n#elif defined(__RLIMIT_RSS)\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "line-spliced-ifdef-target",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#ifdef __\\\nRLIMIT_RSS\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "line-spliced-skipped-ifdef-target",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#if 0\n#ifdef __\\\nRLIMIT_RSS\n#endif\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "utf8-enumerator-skipped-ifdef",
            &["-std=c++23"],
            "enum E { ét = 5 };\n#define RLIMIT_RSS ét\n#if 0\n#ifdef ét\n#endif\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "trigraph-spliced-skipped-ifdef",
            &["-std=c++14"],
            "enum E { __R = 5 };\n#define RLIMIT_RSS __R\n#if 0\n#ifdef __??/\nR\n#endif\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "expanded-defined-live-if",
            &[],
            "enum { __R = 5 };\n#define RLIMIT_RSS __R\n#define CHK(x) defined(x)\n#define ARG __R\n#if CHK(ARG)\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "expanded-defined-uneval-elif",
            &[],
            "enum { __R = 5 };\n#define RLIMIT_RSS __R\n#define CHK(x) defined(x)\n#define ARG __R\n#if 1\n#elif CHK(ARG)\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "expanded-defined-skipped-group",
            &[],
            "enum { __R = 5 };\n#define RLIMIT_RSS __R\n#define CHK(x) defined(x)\n#define ARG __R\n#if 0\n#if CHK(ARG)\n#endif\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "expanded-defined-paste-arg",
            &[],
            "enum { __R = 5 };\n#define RLIMIT_RSS __R\n#define CHK(x) defined(x)\n#define CAT(a, b) a##b\n#if CHK(CAT(__, R))\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "expanded-defined-skipped-paste-arg",
            &[],
            "enum { __R = 5 };\n#define RLIMIT_RSS __R\n#define CHK(x) defined(x)\n#define CAT(a, b) a##b\n#if 0\n#if CHK(CAT(__, R))\n#endif\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "pasted-defined-skipped-group",
            &[],
            "enum { __R = 5 };\n#define RLIMIT_RSS __R\n#define CAT(a, b) a##b\n#define ARG __R\n#if 0\n#if CAT(def, ined)(ARG)\n#endif\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "expanded-value-if-target",
            &[],
            "enum E { __R = 5 };\n#define RLIMIT_RSS __R\n#define X __R\n#if X\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "expanded-value-eq-zero-target",
            &[],
            "enum E { __R = 5 };\n#define RLIMIT_RSS __R\n#define X __R\n#if X == 0\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "expanded-value-func-arg-target",
            &[],
            "enum E { __R = 5 };\n#define RLIMIT_RSS __R\n#define V(x) (x + 1)\n#define ARG __R\n#if V(ARG)\n#endif\n",
            unknown_alias.clone(),
        ),
        (
            "live-macro-tests-target",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#define CHK defined(__RLIMIT_RSS)\n",
            unknown_alias.clone(),
        ),
        (
            "skipped-macro-tests-target",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#if 0\n#define CHK defined(__RLIMIT_RSS)\n#endif\n",
            unknown_alias.clone(),
        ),
        ("undeclared-ident", &[], "#define RLIMIT_RSS NOT_AN_ENUMERATOR\n", unknown_alias.clone()),
        (
            "scoped-enum-class",
            &[],
            "enum class E { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n",
            unknown_alias.clone(),
        ),
        (
            "enum-after-define",
            &[],
            "#define RLIMIT_RSS __RLIMIT_RSS\nenum { __RLIMIT_RSS = 5 };\n",
            unknown_alias.clone(),
        ),
        (
            "different-file",
            &[],
            "#include \"enum_only.h\"\n#include \"alias_only.h\"\n",
            unknown_alias.clone(),
        ),
        (
            "conditional-not-enclosing-define",
            &[],
            "#if 1\nenum { __RLIMIT_RSS = 5 };\n#endif\n#define RLIMIT_RSS __RLIMIT_RSS\n",
            unknown_alias.clone(),
        ),
        (
            "function-like-alias",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS(x) __RLIMIT_RSS\n",
            unknown_alias.clone(),
        ),
        (
            "call-shaped-alias",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS()\n",
            unknown_alias.clone(),
        ),
        (
            "cmdline-define",
            &["-DRLIMIT_RSS=__RLIMIT_RSS"],
            "enum { __RLIMIT_RSS = 5 };\n",
            unknown_alias.clone(),
        ),
        (
            "macro-expanded-enumerator",
            &[],
            "#define MK(x) enum { x = 5 };\nMK(__RLIMIT_RSS)\n#define RLIMIT_RSS __RLIMIT_RSS\n",
            unknown_alias.clone(),
        ),
        (
            "function-local-enum",
            &[],
            "void f() { enum { __RLIMIT_RSS = 5 }; }\n#define RLIMIT_RSS __RLIMIT_RSS\n",
            unknown_alias.clone(),
        ),
        (
            "class-member-enum",
            &[],
            "struct S { enum { __RLIMIT_RSS = 5 }; };\n#define RLIMIT_RSS __RLIMIT_RSS\n",
            unknown_alias.clone(),
        ),
        (
            "skipped-self-define",
            &[],
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#if 0\n#define RLIMIT_RSS 5\n#endif\n",
            ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
        ),
    ];

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (label, flags, src, expected) in unknown_cases {
            with_front_end(dir.as_ref(), compat, flags, src, PpRecordScope::Full, |u| {
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, "RLIMIT_RSS"),
                    *expected,
                    "{label} {compat} A6 off"
                );
                let ev =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "RLIMIT_RSS", &a6_on);
                assert_eq!(ev.verdict, *expected, "{label} {compat} A6 on");
                assert_eq!(ev.assumptions, PlacementAssumptions::NONE, "{label} {compat}");
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{label} {compat}");
            });
        }

        // Live non-neutral macro target and scope-changing keyword bodies must report `NonNeutral`.
        for (label, src, expected_reason) in [
            (
                "live-non-neutral-macro-target",
                "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#define __RLIMIT_RSS namespace bad {\n",
                NonNeutralMacroReason::ScopeKeyword,
            ),
            (
                "scope-keyword-namespace",
                "#define RLIMIT_RSS namespace\n",
                NonNeutralMacroReason::ScopeKeyword,
            ),
            (
                "scope-keyword-extern",
                "#define RLIMIT_RSS extern\n",
                NonNeutralMacroReason::ScopeKeyword,
            ),
            (
                "unbalanced-struct-brace",
                "#define RLIMIT_RSS struct {\n",
                NonNeutralMacroReason::UnbalancedBracesOrRuleB,
            ),
        ] {
            with_front_end(dir.as_ref(), compat, &[], src, PpRecordScope::Full, |u| {
                for verdict in [
                    external_macro_neutrality(u.ast, u.sm, u.pp, "RLIMIT_RSS"),
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "RLIMIT_RSS", &a6_on)
                        .verdict,
                ] {
                    match verdict {
                        ExternalMacroNeutrality::NonNeutral(prov) => {
                            assert_eq!(prov.reason, expected_reason, "{label} {compat}");
                        }
                        other => panic!("{label} {compat}: expected NonNeutral, got {other:?}"),
                    }
                }
            });
        }

        // Existing transitive closure: when the target is itself a live neutral macro,
        // the alias closes to `HeadNeutral`.
        let live_neutral_target =
            "enum { __RLIMIT_RSS = 5 };\n#define RLIMIT_RSS __RLIMIT_RSS\n#define __RLIMIT_RSS 5\n";
        with_front_end(dir.as_ref(), compat, &[], live_neutral_target, PpRecordScope::Full, |u| {
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "RLIMIT_RSS"),
                ExternalMacroNeutrality::HeadNeutral,
                "{compat} live neutral macro target"
            );
        });
    }
}

/// WP-5318: Real hosted glibc `<sys/resource.h>` (`#define RLIMIT_RSS __RLIMIT_RSS`,
/// an unscoped `[dcl.enum]` enumerator alias tested in `[cpp.cond]`) agrees
/// across A5+A6 placement and `external_macro_neutrality_with_options`.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[test]
fn wp5318_glibc_rlimit_rss_neutrality_and_placement() {
    let dir = scratch::scratch("wp5318-glibc-rlimit-rss");
    let source = "\
#include <sys/resource.h>
static void set_rss_limit() {
  struct rlimit r = {};
#ifdef RLIMIT_RSS
  getrlimit(RLIMIT_RSS, &r);
  setrlimit(RLIMIT_RSS, &r);
#endif
}
namespace legacy {
int move();
int stay();
}
";
    let cut = before(source, "int stay();");
    let a6_on = PlacementOptions::with_a6();
    let discover = PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow =
        PlacementOptions::with_a5_allowlist(["RLIMIT_RSS"]).with_a6_observed_configurations(true);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &[], source, PpRecordScope::Full, |u| {
            let found = u.at_opts(cut, &discover).unwrap();
            assert_eq!(found.placement.opening, u.ns("legacy"), "{compat}");
            assert_eq!(
                found.assumed_external_macros,
                AssumedExternalMacros::Known(["RLIMIT_RSS".to_owned()].into()),
                "{compat}"
            );
            assert_eq!(found.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
            assert_eq!(u.at_opts(cut, &allow), Ok(found), "{compat}");

            let on_ev =
                external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "RLIMIT_RSS", &a6_on);
            assert_eq!(on_ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            if on_ev.assumptions.contains(PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS) {
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, "RLIMIT_RSS"),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::NeverEnteredHeader),
                    "{compat} A6 off must stay Unknown(NeverEnteredHeader) when skipped includes exist"
                );
            }
        });
    }
}

#[path = "placement/wp5334.rs"]
mod wp5334;

const WP5324_NOINLINE: &str = "\
#if __has_attribute(noinline)
#define LLVM_ATTRIBUTE_NOINLINE __attribute__((noinline))
#elif defined(_MSC_VER)
#define LLVM_ATTRIBUTE_NOINLINE __declspec(noinline)
#else
#define LLVM_ATTRIBUTE_NOINLINE
#endif
LLVM_ATTRIBUTE_NOINLINE inline int uninlined() { return 1; }
";

const WP5324_ATTR_WRAPPER: &str = "\
#ifdef __has_attribute
#define HAVE_ATTR(x) __has_attribute(x)
#else
#define HAVE_ATTR(x) 0
#endif
#if HAVE_ATTR(noinline)
#define OTHER_NOINLINE __attribute__((noinline))
#else
#define OTHER_NOINLINE
#endif
OTHER_NOINLINE void other();
";

/// WP-5324: General non-name-forming attribute annotations (`noinline`,
/// `malloc`/`restrict`, stacked attributes, direct `#if __has_attribute` and
/// wrapped `__has_attribute`) close cleanly under A5+A6 with exact external
/// macro sets and inactive-arm receipts across placement and neutrality.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5324_noinline_declspec_direct_and_wrapped_a5_a6() {
    let dir = scratch::scratch("wp5324-noinline");
    let a6_on = PlacementOptions::with_a6();
    let discover_only = PlacementOptions::with_a5_discover_all();
    let discover_a6 = discover_only.clone().with_a6_observed_configurations(true);
    let allow_noinline_only = PlacementOptions::with_a5_allowlist(["noinline"]);
    let allow_noinline_a6 = allow_noinline_only.clone().with_a6_observed_configurations(true);
    let empty_allow_a6 =
        PlacementOptions::with_a5_allowlist([] as [&str; 0]).with_a6_observed_configurations(true);

    // 1. Direct `#if __has_attribute(noinline)` + wrapped `HAVE_ATTR(noinline)`
    //    (including stacked attributes and `#define LLVM_DUMP_METHOD`).
    let header = format!(
        "{WP5324_NOINLINE}\
#define LLVM_DUMP_METHOD LLVM_ATTRIBUTE_NOINLINE
[[noreturn]] LLVM_ATTRIBUTE_NOINLINE void fatal();
#ifdef __GNUC__
#define LLVM_ATTRIBUTE_RETURNS_NOALIAS __attribute__((__malloc__))
#elif defined(_MSC_VER)
#define LLVM_ATTRIBUTE_RETURNS_NOALIAS __declspec(restrict)
#else
#define LLVM_ATTRIBUTE_RETURNS_NOALIAS
#endif
LLVM_ATTRIBUTE_RETURNS_NOALIAS LLVM_ATTRIBUTE_NOINLINE void *alloc_slow();
{WP5324_ATTR_WRAPPER}"
    );
    std::fs::write(dir.join("dep.h"), &header).unwrap();
    let main_src = "#include \"dep.h\"\nnamespace legacy {\nint moved();\n}\n";
    let cut = before(main_src, "int moved()");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], main_src, PpRecordScope::Full, |u| {
            assert!(u.at(cut).is_err(), "{compat} strict must refuse open noinline");
            assert!(u.at_opts(cut, &a6_on).is_err(), "{compat} A6 alone must refuse open noinline");
            assert!(
                u.at_opts(cut, &allow_noinline_only).is_err(),
                "{compat} A5 allowlist without A6 must refuse skipped __declspec(noinline)"
            );
            assert!(
                u.at_opts(cut, &empty_allow_a6).is_err(),
                "{compat} empty allowlist with A6 must refuse open noinline"
            );
            assert_eq!(
                u.at_opts(cut, &discover_only).unwrap().assumed_external_macros,
                AssumedExternalMacros::Unknown,
                "{compat} A5 discovery without A6 must stay Unknown"
            );

            let found = u.at_opts(cut, &discover_a6).unwrap();
            assert_eq!(found.placement.opening, u.ns("legacy"), "{compat}");
            assert_eq!(
                found.assumed_external_macros,
                AssumedExternalMacros::Known(["noinline".to_owned()].into()),
                "{compat}"
            );
            assert_eq!(u.at_opts(cut, &allow_noinline_a6), Ok(found.clone()), "{compat}");

            let dep_file = u.sm.file_name(u.file("dep.h")).to_owned();
            let elif_str = "#elif defined(_MSC_VER)";
            let else_str = "#else";
            let expected_arms = [
                WaivedArmTarget::ConditionalArm {
                    file: dep_file.clone(),
                    chain_id: 0,
                    arm_index: 1,
                    byte_range: wp5296_directive_range(&header, elif_str),
                    condition_text: elif_str.to_owned(),
                },
                WaivedArmTarget::ConditionalArm {
                    file: dep_file,
                    chain_id: 0,
                    arm_index: 2,
                    byte_range: wp5296_directive_range(&header, else_str),
                    condition_text: else_str.to_owned(),
                },
            ];
            let expected_set = AssumedObservedArms::Known(expected_arms.into());
            assert_eq!(found.assumed_observed_arms, expected_set, "{compat}");

            // Per-command neutrality agrees with placement.
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "noinline"),
                ExternalMacroNeutrality::HeadNeutral,
                "{compat} noinline A6 off"
            );
            assert_eq!(
                external_macro_neutrality(u.ast, u.sm, u.pp, "LLVM_ATTRIBUTE_NOINLINE"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                "{compat} LLVM_ATTRIBUTE_NOINLINE A6 off"
            );
            let ev_noinline = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "LLVM_ATTRIBUTE_NOINLINE",
                &a6_on,
            );
            assert_eq!(ev_noinline.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            assert_eq!(ev_noinline.assumed_observed_arms, expected_set, "{compat}");

            // `OTHER_NOINLINE` only has an empty skipped `#else` fallback, so
            // the skipped-definition check closes it directly without A6 credit.
            let ev_other =
                external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "OTHER_NOINLINE", &a6_on);
            assert_eq!(ev_other.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            assert_eq!(ev_other.assumed_observed_arms, AssumedObservedArms::None, "{compat}");

            let ev_noalias = external_macro_neutrality_with_options(
                u.ast,
                u.sm,
                u.pp,
                "LLVM_ATTRIBUTE_RETURNS_NOALIAS",
                &a6_on,
            );
            assert_eq!(ev_noalias.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
            assert_eq!(ev_noalias.assumed_observed_arms.known().unwrap().len(), 2, "{compat}");
        });
    }

    // 2. Wrapped `#if HAVE_ATTR(noinline)` directly guarding an open
    //    `#ifndef MY_NOINLINE` annotation with skipped `__declspec(noinline)`.
    let wrapped_open = "\
#ifdef __has_attribute
#define HAVE_ATTR(x) __has_attribute(x)
#else
#define HAVE_ATTR(x) 0
#endif
#ifndef MY_NOINLINE
#if HAVE_ATTR(noinline)
#define MY_NOINLINE __attribute__((noinline))
#elif defined(_MSC_VER)
#define MY_NOINLINE __declspec(noinline)
#else
#define MY_NOINLINE
#endif
#endif
MY_NOINLINE inline int helper() { return 2; }
namespace legacy {
int moved();
}
";
    let wcut = before(wrapped_open, "int moved()");
    let allow_both_a6 = PlacementOptions::with_a5_allowlist(["MY_NOINLINE", "noinline"])
        .with_a6_observed_configurations(true);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            wrapped_open,
            PpRecordScope::Full,
            |u| {
                assert!(u.at_opts(wcut, &allow_noinline_a6).is_err(), "{compat}");
                let found = u.at_opts(wcut, &discover_a6).unwrap();
                assert_eq!(
                    found.assumed_external_macros,
                    AssumedExternalMacros::Known(
                        ["MY_NOINLINE".to_owned(), "noinline".to_owned()].into()
                    ),
                    "{compat}"
                );
                assert_eq!(found.assumed_observed_arms.known().unwrap().len(), 3, "{compat}");
                assert_eq!(u.at_opts(wcut, &allow_both_a6), Ok(found), "{compat}");

                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "MY_NOINLINE",
                    &a6_on,
                );
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
                assert_eq!(ev.assumed_observed_arms.known().unwrap().len(), 3, "{compat}");
            },
        );
    }
}

/// WP-5324: C17 translation unit (`-x c -std=c17`) route for attribute
/// annotation placement and per-command neutrality.
#[test]
fn wp5324_attribute_annotation_c17_route() {
    let dir = scratch::scratch("wp5324-c17");
    let src = "\
#if __has_attribute(noinline)
#define C_NOINLINE __attribute__((noinline))
#elif defined(_MSC_VER)
#define C_NOINLINE __declspec(noinline)
#else
#define C_NOINLINE
#endif
#ifdef __has_attribute
#define HAVE_ATTR(x) __has_attribute(x)
#else
#define HAVE_ATTR(x) 0
#endif
#if HAVE_ATTR(noinline)
#define C_OTHER_NOINLINE __attribute__((noinline))
#else
#define C_OTHER_NOINLINE
#endif
C_NOINLINE static int uninlined(void) { return 1; }
C_OTHER_NOINLINE void other(void);
int moved(void);
";
    let path = dir.join("unit.c");
    std::fs::write(&path, src).unwrap();
    let cut = u32::try_from(before(src, "int moved(void);")).unwrap();
    let a6_on = PlacementOptions::with_a6();
    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow_a6 =
        PlacementOptions::with_a5_allowlist(["noinline"]).with_a6_observed_configurations(true);
    let allow_only = PlacementOptions::with_a5_allowlist(["noinline"]);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let mut opts = kiln_driver::front_end::FrontEndOptions::default();
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        opts.decl_extents = true;
        let args = vec![
            "-x".into(),
            "c".into(),
            "-std=c17".into(),
            compat.into(),
            "-fsyntax-only".into(),
            path.to_str().unwrap().to_owned(),
        ];
        let res = kiln_driver::front_end::run_front_end("kiln", &args, opts, |fe| {
            let main = fe.main_file.unwrap();
            let pp = fe.pp.record().unwrap();
            assert!(
                placement_admissible_with_options(fe.ast, fe.sm, pp, main, cut, &a6_on).is_err(),
                "{compat} C17 A6 alone must refuse open noinline"
            );
            assert!(
                placement_admissible_with_options(fe.ast, fe.sm, pp, main, cut, &allow_only)
                    .is_err(),
                "{compat} C17 A5 allowlist without A6 must refuse"
            );
            let found =
                placement_admissible_with_options(fe.ast, fe.sm, pp, main, cut, &discover_a6)
                    .unwrap();
            assert_eq!(
                found.assumed_external_macros,
                AssumedExternalMacros::Known(["noinline".to_owned()].into()),
                "{compat} C17"
            );
            assert_eq!(found.assumed_observed_arms.known().unwrap().len(), 2, "{compat} C17");
            assert_eq!(
                placement_admissible_with_options(fe.ast, fe.sm, pp, main, cut, &allow_a6),
                Ok(found.clone()),
                "{compat} C17 replay"
            );

            assert_eq!(
                external_macro_neutrality(fe.ast, fe.sm, pp, "noinline"),
                ExternalMacroNeutrality::HeadNeutral,
                "{compat} C17 noinline"
            );
            assert_eq!(
                external_macro_neutrality(fe.ast, fe.sm, pp, "C_NOINLINE"),
                ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                "{compat} C17 C_NOINLINE A6 off"
            );
            let ev =
                external_macro_neutrality_with_options(fe.ast, fe.sm, pp, "C_NOINLINE", &a6_on);
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat} C17 A6 on");
            assert_eq!(ev.assumed_observed_arms, found.assumed_observed_arms, "{compat} C17 arms");
        })
        .unwrap();
        assert_eq!(res.errors + res.driver_errors, 0, "{compat} C17 parse errors");
        assert!(res.value.is_some(), "{compat} C17 callback");
    }
}

/// WP-5324: Fail-closed twins for general attribute annotations:
/// name-forming/disallowed skipped bodies, macro `__declspec` arguments,
/// `#undef` in arms, skipped redefinitions of wrapped `__has_attribute`, and
/// multiply-included `LiveConflict` headers.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5324_attribute_annotation_fail_closed_twins() {
    let dir = scratch::scratch("wp5324-fail-closed");
    let a6_on = PlacementOptions::with_a6();
    let allow_noinline_a6 =
        PlacementOptions::with_a5_allowlist(["noinline"]).with_a6_observed_configurations(true);
    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let empty_allow_a6 =
        PlacementOptions::with_a5_allowlist([] as [&str; 0]).with_a6_observed_configurations(true);

    let base =
        format!("{WP5324_NOINLINE}{WP5324_ATTR_WRAPPER}namespace legacy {{ int moved(); }}\n");
    let mut refused_variants: Vec<(&str, String)> = Vec::new();
    for (label, body) in [
        ("scope-namespace", "namespace x {"),
        ("unbalanced-rbrace", "}"),
        ("scope-extern", "extern \"C\" {"),
        ("struct-head", "struct S {"),
        ("declspec-alias", "__declspec(alias)"),
        ("declspec-property", "__declspec(property(get=g))"),
        ("declspec-paste", "__declspec(no##inline)"),
        ("paste", "A ## B"),
        ("bare-ident", "OPENX"),
        ("forceinline-ident", "__forceinline"),
    ] {
        refused_variants.push((label, base.replace("__declspec(noinline)", body)));
    }
    // Additional disallowed arm alongside `__declspec(noinline)` poisons the
    // annotation proof in both neutrality and allowlist placement.
    for (label, body) in [
        ("decl-tokens", "int extra;"),
        ("trailing-specifier", "__declspec(noinline) static"),
        ("gnu-alias", "__attribute__((alias(\"f\")))"),
    ] {
        refused_variants.push((
            label,
            base.replace(
                "#elif defined(_MSC_VER)\n#define LLVM_ATTRIBUTE_NOINLINE __declspec(noinline)",
                &format!(
                    "#elif defined(ALT_BAD)\n#define LLVM_ATTRIBUTE_NOINLINE {body}\n#elif defined(_MSC_VER)\n#define LLVM_ATTRIBUTE_NOINLINE __declspec(noinline)"
                ),
            ),
        ));
    }
    for (label, extra) in [
        ("live-macro-arg", "#ifdef noinline\n#endif\n#define noinline 1\n"),
        ("live-non-neutral-arg", "#ifdef noinline\n#endif\n#define noinline namespace bad {\n"),
        ("skipped-macro-arg", "#ifdef noinline\n#endif\n#if 0\n#define noinline foo\n#endif\n"),
        ("live-declspec-macro", "#define __declspec(x)\n"),
        ("skipped-declspec-macro", "#if 0\n#define __declspec(x)\n#endif\n"),
        ("ifdef-declspec", "#ifdef __declspec\n#endif\n"),
        ("defined-declspec", "#define CHK defined(__declspec)\n"),
        ("defined-noinline", "#define CHK defined(noinline)\n"),
        ("live-undef-self", "#undef LLVM_ATTRIBUTE_NOINLINE\n"),
    ] {
        refused_variants.push((label, format!("{base}{extra}")));
    }
    refused_variants.push((
        "macro-arg-in-declspec",
        format!(
            "#define ATTR_ARG noinline\n{}",
            base.replace("__declspec(noinline)", "__declspec(ATTR_ARG)")
        ),
    ));

    // Under Binding Closure Rule 1, skipped `#undef` in a fixed non-live arm
    // receipts that arm instead of refusing.
    let receipted_undef_variants = [
        (
            "skipped-undef-self",
            format!("{base}#if 0\n#undef LLVM_ATTRIBUTE_NOINLINE\n#endif\n"),
            3,
            "#if 0",
            true,
        ),
        (
            "skipped-undef-arg",
            format!("{base}#if 0\n#undef noinline\n#endif\n"),
            3,
            "#if 0",
            false,
        ),
        (
            "arm-with-undef",
            base.replace(
                "#define LLVM_ATTRIBUTE_NOINLINE __declspec(noinline)",
                "#undef LLVM_ATTRIBUTE_NOINLINE\n#define LLVM_ATTRIBUTE_NOINLINE __declspec(noinline)",
            ),
            2,
            "#elif defined(_MSC_VER)",
            true,
        ),
    ];

    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for (label, src, expected_arms, expected_cond, expect_placement_ok) in
            &receipted_undef_variants
        {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{label} {compat}: {ev:?}"
                );
                let arms = ev.assumed_observed_arms.known().unwrap();
                assert_eq!(arms.len(), *expected_arms, "{label} {compat}: {arms:?}");
                assert!(
                    arms.iter().any(|a| matches!(
                        a,
                        WaivedArmTarget::ConditionalArm { condition_text, .. }
                            if condition_text == expected_cond
                    )),
                    "{label} {compat}: missing {expected_cond} in {arms:?}"
                );
                if *expect_placement_ok {
                    assert!(
                        u.at_opts(before(src, "int moved()"), &allow_noinline_a6).is_ok(),
                        "{label} {compat} allowlist placement must certify with receipt"
                    );
                }
            });
        }
        for (label, src) in &refused_variants {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_ne!(
                    ev.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{label} {compat} neutrality must refuse: {ev:?}"
                );
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{label} {compat}");
                assert!(
                    u.at_opts(before(src, "int moved()"), &allow_noinline_a6).is_err(),
                    "{label} {compat} allowlist placement must refuse"
                );
            });
        }

        // Wrapped `__has_attribute` redefined in a skipped arm must NOT silently
        // exempt `noinline`, and a `defined(x)` redefinition must refuse even
        // under `DiscoverAll + A6`.
        let pure_wrapper = format!(
            "{WP5324_NOINLINE}\
#define PURE_ATTR(x) __has_attribute(x)
#if PURE_ATTR(noinline)
#define PURE_NOINLINE __attribute__((noinline))
#else
#define PURE_NOINLINE
#endif
PURE_NOINLINE void pure_fn();
namespace legacy {{ int moved(); }}
"
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            &pure_wrapper,
            PpRecordScope::Full,
            |u| {
                assert!(
                    u.at_opts(before(&pure_wrapper, "int moved()"), &empty_allow_a6).is_ok(),
                    "{compat} pure wrapper exempts noinline"
                );
            },
        );
        let redefined_wrapper = pure_wrapper.replace(
            "#define PURE_ATTR(x) __has_attribute(x)",
            "#define PURE_ATTR(x) __has_attribute(x)\n#if 0\n#define PURE_ATTR(x) 1\n#endif",
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            &redefined_wrapper,
            PpRecordScope::Full,
            |u| {
                assert!(
                    u.at_opts(before(&redefined_wrapper, "int moved()"), &empty_allow_a6).is_err(),
                    "{compat} skipped redef of wrapper must force noinline open"
                );
                assert_eq!(
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "PURE_ATTR", &a6_on)
                        .verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{compat} redefined wrapper neutrality must stay Unknown(SkippedDefine)"
                );
            },
        );
        let defined_in_wrapper = pure_wrapper.replace(
            "#define PURE_ATTR(x) __has_attribute(x)",
            "#define PURE_ATTR(x) __has_attribute(x)\n#if 0\n#define PURE_ATTR(x) defined(x)\n#endif",
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            &defined_in_wrapper,
            PpRecordScope::Full,
            |u| {
                assert!(
                    u.at_opts(before(&defined_in_wrapper, "int moved()"), &discover_a6).is_err(),
                    "{compat} defined(x) in skipped wrapper arm must refuse unconditionally"
                );
            },
        );

        // Multiply-included header where the skipped `__declspec(noinline)` arm
        // is live in another inclusion instance (`LiveConflict`) must fail closed.
        std::fs::write(
            dir.join("multi_noinline.h"),
            "#if ALT_MS\n#define MULTI_NOINLINE __declspec(noinline)\n#else\n#define MULTI_NOINLINE __attribute__((noinline))\n#endif\n",
        )
        .unwrap();
        let multi_src = "\
#define ALT_MS 0
#include \"multi_noinline.h\"
#undef ALT_MS
#define ALT_MS 1
#include \"multi_noinline.h\"
namespace legacy { int moved(); }
";
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            multi_src,
            PpRecordScope::Full,
            |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "MULTI_NOINLINE",
                    &a6_on,
                );
                assert!(
                    matches!(ev.verdict, ExternalMacroNeutrality::Unknown(_)),
                    "{compat} LiveConflict header must fail closed: {ev:?}"
                );
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
            },
        );
    }
}

/// WP-5324: A general attribute defining chain with no `#else` must charge its
/// implicit `#else` arm AND any skipped fallback of selector helper macros
/// (such as wrapped `__has_attribute`), and refuse bare declarator-slot uses.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5324_no_else_and_wrapper_fallback_receipts() {
    let dir = scratch::scratch("wp5324-no-else");
    let a6_on = PlacementOptions::with_a6();
    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow_noinline_a6 =
        PlacementOptions::with_a5_allowlist(["noinline"]).with_a6_observed_configurations(true);

    // 1. Direct `#if __has_attribute(noinline)` with NO `#else` (open `#ifndef MY_NOINLINE`):
    //    must receipt both `#elif defined(_MSC_VER)` and `implicit #else`.
    let direct_no_else = "\
#ifndef MY_NOINLINE
#if __has_attribute(noinline)
#define MY_NOINLINE __attribute__((noinline))
#elif defined(_MSC_VER)
#define MY_NOINLINE __declspec(noinline)
#endif
#endif
MY_NOINLINE void direct_fn();
namespace legacy {
int moved();
}
";
    let dcut = before(direct_no_else, "int moved()");
    let allow_my_a6 =
        PlacementOptions::with_a5_allowlist(["MY_NOINLINE"]).with_a6_observed_configurations(true);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            direct_no_else,
            PpRecordScope::Full,
            |u| {
                let main_file = u.sm.file_name(u.main).to_owned();
                let elif_line = "#elif defined(_MSC_VER)";
                let endif_line = "#endif";
                let expected = AssumedObservedArms::Known(
                    [
                        WaivedArmTarget::ConditionalArm {
                            file: main_file.clone(),
                            chain_id: 1,
                            arm_index: 1,
                            byte_range: wp5296_directive_range(direct_no_else, elif_line),
                            condition_text: elif_line.to_owned(),
                        },
                        WaivedArmTarget::ConditionalArm {
                            file: main_file,
                            chain_id: 1,
                            arm_index: 2,
                            byte_range: wp5296_directive_range(direct_no_else, endif_line),
                            condition_text: "implicit #else".to_owned(),
                        },
                    ]
                    .into(),
                );
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "MY_NOINLINE",
                    &a6_on,
                );
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
                assert_eq!(ev.assumed_observed_arms, expected, "{compat}");

                let found = u.at_opts(dcut, &discover_a6).unwrap();
                assert_eq!(
                    found.assumed_external_macros,
                    AssumedExternalMacros::Known(["MY_NOINLINE".to_owned()].into()),
                    "{compat}"
                );
                assert_eq!(found.assumed_observed_arms, expected, "{compat}");
                assert_eq!(u.at_opts(dcut, &allow_my_a6), Ok(found), "{compat}");
            },
        );
    }

    // 2. Wrapped `HAVE_ATTR(noinline)` with NO `#else`: must receipt all three
    //    arms (`HAVE_ATTR`'s `#else`, `#elif defined(_MSC_VER)`, and `implicit #else`).
    let wrapped_no_else = "\
#ifdef __has_attribute
#define HAVE_ATTR(x) __has_attribute(x)
#else
#define HAVE_ATTR(x) 0
#endif
#if HAVE_ATTR(noinline)
#define MY_NOINLINE __attribute__((noinline))
#elif defined(_MSC_VER)
#define MY_NOINLINE __declspec(noinline)
#endif
MY_NOINLINE void wrapped_fn();
namespace legacy {
int moved();
}
";
    let wcut = before(wrapped_no_else, "int moved()");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            wrapped_no_else,
            PpRecordScope::Full,
            |u| {
                let main_file = u.sm.file_name(u.main).to_owned();
                let else_line = "#else";
                let elif_line = "#elif defined(_MSC_VER)";
                let second_endif = wrapped_no_else.rfind("#endif").unwrap();
                let expected = AssumedObservedArms::Known(
                    [
                        WaivedArmTarget::ConditionalArm {
                            file: main_file.clone(),
                            chain_id: 0,
                            arm_index: 1,
                            byte_range: wp5296_directive_range(wrapped_no_else, else_line),
                            condition_text: else_line.to_owned(),
                        },
                        WaivedArmTarget::ConditionalArm {
                            file: main_file.clone(),
                            chain_id: 1,
                            arm_index: 1,
                            byte_range: wp5296_directive_range(wrapped_no_else, elif_line),
                            condition_text: elif_line.to_owned(),
                        },
                        WaivedArmTarget::ConditionalArm {
                            file: main_file,
                            chain_id: 1,
                            arm_index: 2,
                            byte_range: (
                                u32::try_from(second_endif).unwrap(),
                                u32::try_from(second_endif + "#endif".len()).unwrap(),
                            ),
                            condition_text: "implicit #else".to_owned(),
                        },
                    ]
                    .into(),
                );
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "MY_NOINLINE",
                    &a6_on,
                );
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
                assert_eq!(ev.assumed_observed_arms, expected, "{compat}");

                let found = u.at_opts(wcut, &discover_a6).unwrap();
                assert_eq!(
                    found.assumed_external_macros,
                    AssumedExternalMacros::Known(["noinline".to_owned()].into()),
                    "{compat}"
                );
                assert_eq!(found.assumed_observed_arms, expected, "{compat}");
                assert_eq!(u.at_opts(wcut, &allow_noinline_a6), Ok(found), "{compat}");
            },
        );
    }

    // 3. Live spelling `int MY_NOINLINE;` on a closed no-`#else` chain expands
    //    to `int __attribute__((noinline));` at a recorded file-level expansion
    //    outside any macro argument (Rule L) and charges all three non-live
    //    arms (helper `#else`, `#elif`, and `implicit #else`).
    let bare_decl_slot =
        wrapped_no_else.replace("MY_NOINLINE void wrapped_fn();", "int MY_NOINLINE;");
    let bcut = before(&bare_decl_slot, "int moved()");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            &bare_decl_slot,
            PpRecordScope::Full,
            |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "MY_NOINLINE",
                    &a6_on,
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{compat} recorded live expansion must certify under Rule L: {ev:?}"
                );
                assert_eq!(ev.assumed_observed_arms.known().unwrap().len(), 3, "{compat}");
                // `int __attribute__((noinline));` declares no AST node, so the
                // R4 gap before `namespace legacy` still sees the unstable macro
                // mention (`R4H3GapMacro`), while the A5/A6 mention hazard itself
                // is waived.
                let report = placement_hazards(
                    u.ast,
                    u.sm,
                    u.pp,
                    u.main,
                    u32::try_from(bcut).unwrap(),
                    &allow_noinline_a6,
                );
                assert!(u.at_opts(bcut, &allow_noinline_a6).is_err(), "{compat}");
                assert!(
                    report.hazards.iter().any(|h| {
                        h.rule == PlacementHazardRule::R4H3GapMacro && h.waived_by.is_empty()
                    }),
                    "{compat} expected blocking R4H3GapMacro: {report}"
                );
            },
        );
    }
}

/// WP-5324: General attribute route must validate use positions across entered
/// files: refuse macro-argument / paste / stringify / expression uses while
/// admitting legitimate declaration, class-head, member, post-declarator, and
/// parameter-list attribute positions.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5324_general_attribute_positions_and_paste_operand_refusal() {
    let dir = scratch::scratch("wp5324-positions");
    let a6_on = PlacementOptions::with_a6();
    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow_noinline_a6 =
        PlacementOptions::with_a5_allowlist(["noinline"]).with_a6_observed_configurations(true);

    // 1. Paste-argument attack twin: `CAT(x, LLVM_ATTRIBUTE_NOINLINE)` expands
    //    to `x__attribute__((noinline))` vs `x__declspec(noinline)` and can
    //    open `namespace evil {` on the skipped platform.
    let paste_attack = "\
#define CAT_(a, b) a##b
#define CAT(a, b) CAT_(a, b)
#if __has_attribute(noinline)
#define LLVM_ATTRIBUTE_NOINLINE __attribute__((noinline))
#elif defined(_MSC_VER)
#define LLVM_ATTRIBUTE_NOINLINE __declspec(noinline)
#else
#define LLVM_ATTRIBUTE_NOINLINE
#endif
#define x__attribute__(y) int formed_live;
#define x__declspec(y) namespace evil { int formed_ms; }
CAT(x, LLVM_ATTRIBUTE_NOINLINE)
namespace legacy { int moved(); }
";
    for (label, src) in [
        ("paste-via-CAT", paste_attack.to_owned()),
        (
            "direct-paste-arg",
            format!(
                "{WP5324_NOINLINE}#define CAT_(a, b) a##b\n#if 0\nCAT_(x, LLVM_ATTRIBUTE_NOINLINE)\n#endif\nnamespace legacy {{ int moved(); }}\n"
            ),
        ),
        (
            "stringify-arg",
            format!(
                "{WP5324_NOINLINE}#define STR_(a) #a\n#define STR(a) STR_(a)\nconst char *s = STR(LLVM_ATTRIBUTE_NOINLINE);\nnamespace legacy {{ int moved(); }}\n"
            ),
        ),
        (
            "wrapper-paste-arg",
            format!(
                "#define CAT_(a, b) a##b\n#define CAT(a, b) CAT_(a, b)\n\
                 #define x__attribute__(y) int formed_live;\n\
                 {WP5324_NOINLINE}#define WRAP LLVM_ATTRIBUTE_NOINLINE\n\
                 CAT(x, WRAP)\nnamespace legacy {{ int moved(); }}\n"
            ),
        ),
        (
            "func-wrapper-paste",
            format!(
                "{WP5324_NOINLINE}#define BADW(a) a##LLVM_ATTRIBUTE_NOINLINE\nnamespace legacy {{ int moved(); }}\n"
            ),
        ),
        (
            "paste-formed-live",
            format!(
                "{WP5324_NOINLINE}#define MAKE(a, b) a##b\nMAKE(LLVM_ATTRIBUTE_, NOINLINE) void pasted_fn();\nnamespace legacy {{ int moved(); }}\n"
            ),
        ),
        (
            "paste-formed-skipped",
            format!(
                "{WP5324_NOINLINE}#define MAKE(a, b) a##b\n#if 0\nMAKE(LLVM_ATTRIBUTE_, NOINLINE) void skipped_pasted();\n#endif\nnamespace legacy {{ int moved(); }}\n"
            ),
        ),
        (
            "split-macro-arg-open",
            format!(
                "#define CAT_(a, b) a##b\n#define CAT(a, b) CAT_(a, b)\n\
                 #define x__attribute__(y) int formed_live;\n\
                 #define OPEN_CAT CAT(\n\
                 {WP5324_NOINLINE}OPEN_CAT x, LLVM_ATTRIBUTE_NOINLINE)\n\
                 namespace legacy {{ int moved(); }}\n"
            ),
        ),
        (
            "directive-unclosed-alt-arm",
            format!(
                "{WP5324_NOINLINE}#if 1\nint before_ok;\n#else\nint before_open =\n#endif\nLLVM_ATTRIBUTE_NOINLINE void after_dir();\nnamespace legacy {{ int moved(); }}\n"
            ),
        ),
    ] {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], &src, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{label} {compat} must refuse: {ev:?}"
                );
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{label} {compat}");
            });
        }
    }

    // Skipped-arm mentions outside any macro-headed or open-headed parenthesis
    // group certify under Rule S (`sink` is neither a macro name nor open).
    for (label, src) in [
        (
            "skipped-non-macro-call",
            format!(
                "{WP5324_NOINLINE}void sink(int, int);\n#if 0\nvoid g() {{ sink(1, LLVM_ATTRIBUTE_NOINLINE); }}\n#endif\nnamespace legacy {{ int moved(); }}\n"
            ),
        ),
        (
            "skipped-initializer-expr",
            format!(
                "{WP5324_NOINLINE}#if 0\nint v = LLVM_ATTRIBUTE_NOINLINE;\n#endif\nnamespace legacy {{ int moved(); }}\n"
            ),
        ),
    ] {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], &src, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{label} {compat} must certify under Rule S: {ev:?}"
                );
                assert_eq!(ev.assumed_observed_arms.known().unwrap().len(), 2, "{label} {compat}");
            });
        }
    }

    // 2. Positive general attribute positions: decl-specifier, after `static`,
    //    post-declarator function and variable, class-head, member, `friend`,
    //    parameter list, and through an object-like combiner macro.
    let positive_positions = "\
#ifndef GEN_NOINLINE
#if __has_attribute(noinline)
#define GEN_NOINLINE __attribute__((noinline))
#elif defined(_MSC_VER)
#define GEN_NOINLINE __declspec(noinline)
#else
#define GEN_NOINLINE
#endif
#endif
#ifndef GEN_UNUSED
#if __has_attribute(unused)
#define GEN_UNUSED __attribute__((unused))
#elif defined(_MSC_VER)
#define GEN_UNUSED __declspec(deprecated)
#else
#define GEN_UNUSED
#endif
#endif
#define DUMP_NOINLINE GEN_NOINLINE GEN_UNUSED
GEN_NOINLINE void prefix_fn();
static GEN_NOINLINE void static_fn() {}
void post_fn() GEN_NOINLINE;
DUMP_NOINLINE void dump_fn();
class GEN_UNUSED Box {
public:
  GEN_NOINLINE void mem_prefix();
  static GEN_NOINLINE int mem_static() { return 0; }
  void mem_post() const GEN_NOINLINE {}
  friend GEN_NOINLINE void friend_fn();
};
void param_fn(GEN_UNUSED int a, int b GEN_UNUSED);
int var_post GEN_UNUSED = 1;
namespace legacy {
int moved();
}
";
    let pcut = before(positive_positions, "int moved()");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            positive_positions,
            PpRecordScope::Full,
            |u| {
                let ev_noinline = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "GEN_NOINLINE",
                    &a6_on,
                );
                assert_eq!(ev_noinline.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
                // `DUMP_NOINLINE` expands to `GEN_NOINLINE GEN_UNUSED`, so
                // binding closure `N` charges 2 non-live arms on the queried
                // macro plus 3 on the sibling (its `#elif`/`#else` and its
                // outer `#ifndef` implicit `#else` = 5 arms total).
                assert_eq!(ev_noinline.assumed_observed_arms.known().unwrap().len(), 5, "{compat}");

                let ev_unused =
                    external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "GEN_UNUSED", &a6_on);
                assert_eq!(ev_unused.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
                assert_eq!(ev_unused.assumed_observed_arms.known().unwrap().len(), 5, "{compat}");

                let found = u.at_opts(pcut, &discover_a6).unwrap();
                assert_eq!(
                    found.assumed_external_macros,
                    AssumedExternalMacros::Known(
                        ["GEN_NOINLINE".to_owned(), "GEN_UNUSED".to_owned()].into()
                    ),
                    "{compat}"
                );
                let allow_both =
                    PlacementOptions::with_a5_allowlist(["GEN_NOINLINE", "GEN_UNUSED"])
                        .with_a6_observed_configurations(true);
                assert_eq!(u.at_opts(pcut, &allow_both), Ok(found), "{compat}");
                assert!(u.at_opts(pcut, &allow_noinline_a6).is_err(), "{compat}");
            },
        );
    }
}

/// WP-5324: Selector helper implicit-arm receipts, pasted wrapper invocations
/// in skipped arms, and discarded macro-argument spellings that bypass live
/// expansion.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5324_helper_implicit_arm_pasted_wrapper_and_discarded_arg_twins() {
    let dir = scratch::scratch("wp5324-helper-wrapper-discarded");
    let a6_on = PlacementOptions::with_a6();
    let discover_a6 =
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true);
    let allow_noinline_a6 =
        PlacementOptions::with_a5_allowlist(["noinline"]).with_a6_observed_configurations(true);

    // 1. Selector helper with no `#else` arm: the proof must charge chain 0's
    //    `implicit #else` alongside the annotation chain's `#elif` and `#else`
    //    (3 waived arms total).
    let helper_dep = "\
#ifdef __has_attribute
#define HAVE_ATTR(x) __has_attribute(x)
#endif
#if HAVE_ATTR(noinline)
#define MY_NOINLINE __attribute__((noinline))
#elif defined(_MSC_VER)
#define MY_NOINLINE __declspec(noinline)
#else
#define MY_NOINLINE
#endif
MY_NOINLINE void f();
";
    std::fs::write(dir.join("dep.h"), helper_dep).unwrap();
    let helper_main = "#include \"dep.h\"\nnamespace legacy { int moved(); }\n";
    let hcut = before(helper_main, "int moved()");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            helper_main,
            PpRecordScope::Full,
            |u| {
                let dep_file = u.sm.file_name(u.file("dep.h")).to_owned();
                let first_endif = helper_dep.find("#endif").unwrap();
                let elif_line = "#elif defined(_MSC_VER)";
                let else_line = "#else";
                let expected = AssumedObservedArms::Known(
                    [
                        WaivedArmTarget::ConditionalArm {
                            file: dep_file.clone(),
                            chain_id: 0,
                            arm_index: 1,
                            byte_range: (
                                u32::try_from(first_endif).unwrap(),
                                u32::try_from(first_endif + "#endif".len()).unwrap(),
                            ),
                            condition_text: "implicit #else".to_owned(),
                        },
                        WaivedArmTarget::ConditionalArm {
                            file: dep_file.clone(),
                            chain_id: 1,
                            arm_index: 1,
                            byte_range: wp5296_directive_range(helper_dep, elif_line),
                            condition_text: elif_line.to_owned(),
                        },
                        WaivedArmTarget::ConditionalArm {
                            file: dep_file,
                            chain_id: 1,
                            arm_index: 2,
                            byte_range: wp5296_directive_range(helper_dep, else_line),
                            condition_text: else_line.to_owned(),
                        },
                    ]
                    .into(),
                );
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, "MY_NOINLINE"),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{compat} A6 off must stay Unknown(SkippedDefine)"
                );
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "MY_NOINLINE",
                    &a6_on,
                );
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}");
                assert_eq!(ev.assumed_observed_arms, expected, "{compat}");

                let found = u.at_opts(hcut, &discover_a6).unwrap();
                assert_eq!(
                    found.assumed_external_macros,
                    AssumedExternalMacros::Known(["noinline".to_owned()].into()),
                    "{compat}"
                );
                assert_eq!(found.assumed_observed_arms, expected, "{compat}");
                assert_eq!(u.at_opts(hcut, &allow_noinline_a6), Ok(found), "{compat}");
            },
        );
    }

    let noinline_chain = "\
#if __has_attribute(noinline)
#define LLVM_ATTRIBUTE_NOINLINE __attribute__((noinline))
#elif defined(_MSC_VER)
#define LLVM_ATTRIBUTE_NOINLINE __declspec(noinline)
#else
#define LLVM_ATTRIBUTE_NOINLINE
#endif
";

    // 2. Pasted wrapper invocation in a skipped arm must refuse fail-closed.
    // 3. Discarded macro-argument spellings that look syntactically like a
    //    declaration prefix must refuse because no live expansion occurred.
    let refused_cases = [
        (
            "pasted-wrapper-in-skipped-arm",
            format!(
                "{noinline_chain}\
#define WRAP LLVM_ATTRIBUTE_NOINLINE
#define MAKE(a,b) a##b
WRAP void g();
#if 0
MAKE(WR, AP) void f();
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "discarded-arg-begin-semi",
            format!(
                "{noinline_chain}\
#define IGNORE(...)
#define BEGIN IGNORE(
BEGIN ; LLVM_ATTRIBUTE_NOINLINE int x; )
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "discarded-arg-static-macro",
            format!(
                "{noinline_chain}\
#define IGNORE(...)
#define static IGNORE(
static LLVM_ATTRIBUTE_NOINLINE int y[1]);
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "discarded-arg-direct-call",
            format!(
                "{noinline_chain}\
#define IGNORE(x)
IGNORE(LLVM_ATTRIBUTE_NOINLINE int z)
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "live-spelling-before-define",
            format!(
                "typedef int LLVM_ATTRIBUTE_NOINLINE;\n\
{noinline_chain}\
LLVM_ATTRIBUTE_NOINLINE void f();
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "wrapper-spelling-before-define",
            format!(
                "typedef int WRAP;\n\
{noinline_chain}\
#define WRAP LLVM_ATTRIBUTE_NOINLINE
WRAP void g();
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "unused-paste-wrapper",
            format!(
                "{noinline_chain}\
#define WRAP LLVM_ATTRIBUTE_NOINLINE ## x
LLVM_ATTRIBUTE_NOINLINE void f();
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "unused-func-like-wrapper",
            format!(
                "{noinline_chain}\
#define WRAPF(x) LLVM_ATTRIBUTE_NOINLINE
LLVM_ATTRIBUTE_NOINLINE void f();
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "skipped-nested-macro-parens",
            format!(
                "{noinline_chain}\
#define KEEP(x) x
#if 0
KEEP(void g(LLVM_ATTRIBUTE_NOINLINE int x);)
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "skipped-drop-macro-parens",
            format!(
                "{noinline_chain}\
#define DROP(x)
#if 0
int DROP(LLVM_ATTRIBUTE_NOINLINE int x);
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "skipped-open-ident-parens",
            format!(
                "{noinline_chain}\
#ifdef OPEN_HEAD
#endif
#if 0
OPEN_HEAD(LLVM_ATTRIBUTE_NOINLINE int x);
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
    ];

    for (label, src) in refused_cases {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], &src, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{label} {compat} must refuse: {ev:?}"
                );
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{label} {compat}");
            });
        }
    }

    // 4. Positive Rule L uses (direct-init declarator, lambda-local static,
    //    range-for variable) and a single-definition macro under a skipped
    //    legacy `__attribute__(x)` shim (charging both the shim's `#if 0` arm
    //    and the macro's `implicit #else` arm).
    let extra_positive = "\
#if __has_attribute(unused)
#define ATTR_UNUSED __attribute__((unused))
#elif defined(_MSC_VER)
#define ATTR_UNUSED __declspec(noinline)
#else
#define ATTR_UNUSED
#endif
int v ATTR_UNUSED (3);
int zz = (0, []{ ATTR_UNUSED static int q = 0; return q; }());
void loop_fn() {
  int a[2] = {1, 2};
  for (ATTR_UNUSED int item : a) {
    (void)item;
  }
}
namespace legacy { int moved(); }
";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            extra_positive,
            PpRecordScope::Full,
            |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "ATTR_UNUSED",
                    &a6_on,
                );
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {ev:?}");
                assert_eq!(ev.assumed_observed_arms.known().unwrap().len(), 2, "{compat}");
            },
        );
    }

    let shim_src = "\
#if 0
#define __attribute__(x)
#endif
#if __has_attribute(noinline)
#define SOLO __attribute__((noinline))
#endif
SOLO void f();
namespace legacy { int moved(); }
";
    let scut = before(shim_src, "int moved()");
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(dir.as_ref(), compat, &["-std=c++17"], shim_src, PpRecordScope::Full, |u| {
            let main_file = u.sm.file_name(u.main).to_owned();
            let second_endif = shim_src.rfind("#endif").unwrap();
            let expected = AssumedObservedArms::Known(
                [
                    WaivedArmTarget::ConditionalArm {
                        file: main_file.clone(),
                        chain_id: 0,
                        arm_index: 0,
                        byte_range: wp5296_directive_range(shim_src, "#if 0"),
                        condition_text: "#if 0".to_owned(),
                    },
                    WaivedArmTarget::ConditionalArm {
                        file: main_file,
                        chain_id: 1,
                        arm_index: 1,
                        byte_range: (
                            u32::try_from(second_endif).unwrap(),
                            u32::try_from(second_endif + "#endif".len()).unwrap(),
                        ),
                        condition_text: "implicit #else".to_owned(),
                    },
                ]
                .into(),
            );
            let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "SOLO", &a6_on);
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {ev:?}");
            assert_eq!(ev.assumed_observed_arms, expected, "{compat}");

            assert!(u.at_opts(scut, &discover_a6).is_ok(), "{compat}");
        });
    }
}

/// WP-5324: General-attribute binding closure (Rules 1, 2, 3) and Rule S
/// parenthesis-head inheritance and conditional-join invariants at compat 19
/// and 22 (C++17 and C17).
#[test]
#[allow(clippy::too_many_lines)]
fn wp5324_binding_closure_and_rule_s_audit_twins() {
    let dir = scratch::scratch("wp5324-binding-closure-rule-s");
    let a6_on = PlacementOptions::with_a6();
    let noinline_chain = "\
#if __has_attribute(noinline)
#define LLVM_ATTRIBUTE_NOINLINE __attribute__((noinline))
#elif defined(_MSC_VER)
#define LLVM_ATTRIBUTE_NOINLINE __declspec(noinline)
#else
#define LLVM_ATTRIBUTE_NOINLINE
#endif
";
    let assert_has_arm = |arms: &AssumedObservedArms, file_suffix: &str, cond: &str, ctx: &str| {
        let set =
            arms.known().unwrap_or_else(|| panic!("{ctx}: expected Known arms, got {arms:?}"));
        assert!(
            set.iter().any(|t| matches!(
                t,
                WaivedArmTarget::ConditionalArm { file, condition_text, .. }
                    if file.ends_with(file_suffix) && condition_text == cond
            )),
            "{ctx}: missing ({file_suffix}, {cond:?}) in {set:?}"
        );
    };

    // --- 1. Rule 1: Skipped push/pop forms (receipted when in a fixed non-live
    //        arm; refused when live or from a live replacement list). ---

    // 1a. Skipped `#pragma push_macro`/`pop_macro` around chain in `dep.h` -> receipts both `#ifdef FOO`.
    let dep_pragma = format!(
        "\
#ifdef FOO
#pragma push_macro(\"LLVM_ATTRIBUTE_NOINLINE\")
#endif
{noinline_chain}#ifdef FOO
#pragma pop_macro(\"LLVM_ATTRIBUTE_NOINLINE\")
#endif
int LLVM_ATTRIBUTE_NOINLINE;
"
    );
    std::fs::write(dir.join("dep_pragma.h"), &dep_pragma).unwrap();
    let main_pragma = "#include \"dep_pragma.h\"\nnamespace legacy { int moved(); }\n";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            main_pragma,
            PpRecordScope::Full,
            |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {ev:?}");
                assert_eq!(ev.assumed_observed_arms.known().unwrap().len(), 4, "{compat}: {ev:?}");
                assert_has_arm(&ev.assumed_observed_arms, "dep_pragma.h", "#ifdef FOO", compat);
            },
        );
    }

    // 1b. Wrapper skipped `#pragma push_macro("W")`, skipped `_Pragma("push_macro(\"M\")")`,
    //     skipped `#define PUSHM _Pragma(...)` inside `#ifdef FOO`, non-literal
    //     `#pragma push_macro(NAME)`, spliced `push_\<nl>macro`, and digraph `%:pragma pop_macro`:
    //     all receipt `#ifdef FOO` (3 arms total: `#elif`, `#else`, and `#ifdef FOO`).
    let receipted_foo_cases: [(&str, String); 6] = [
        (
            "wrapper-skipped-push-macro",
            format!(
                "\
{noinline_chain}#define W LLVM_ATTRIBUTE_NOINLINE
#ifdef FOO
#pragma push_macro(\"W\")
#endif
W void g();
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "skipped-u-pragma-running",
            format!(
                "\
{noinline_chain}#ifdef FOO
_Pragma(\"push_macro(\\\"LLVM_ATTRIBUTE_NOINLINE\\\")\")
#endif
int LLVM_ATTRIBUTE_NOINLINE;
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "skipped-define-pushm-inside-foo",
            format!(
                "\
{noinline_chain}#ifdef FOO
#define PUSHM _Pragma(\"push_macro(\\\"LLVM_ATTRIBUTE_NOINLINE\\\")\")
PUSHM
#endif
int LLVM_ATTRIBUTE_NOINLINE;
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "skipped-non-literal-pragma-operand",
            format!(
                "\
#define NAME \"LLVM_ATTRIBUTE_NOINLINE\"
{noinline_chain}#ifdef FOO
#pragma push_macro(NAME)
#endif
int LLVM_ATTRIBUTE_NOINLINE;
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "skipped-spliced-push-macro",
            format!(
                "\
{noinline_chain}#ifdef FOO
#pragma push_\\
macro(\"LLVM_ATTRIBUTE_NOINLINE\")
#endif
int LLVM_ATTRIBUTE_NOINLINE;
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "skipped-digraph-pop-macro",
            format!(
                "\
{noinline_chain}#ifdef FOO
%:pragma pop_macro(\"LLVM_ATTRIBUTE_NOINLINE\")
#endif
int LLVM_ATTRIBUTE_NOINLINE;
namespace legacy {{ int moved(); }}
"
            ),
        ),
    ];
    for (label, src) in &receipted_foo_cases {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{label} {compat}: {ev:?}"
                );
                assert_eq!(
                    ev.assumed_observed_arms.known().unwrap().len(),
                    3,
                    "{label} {compat}: {ev:?}"
                );
                assert_has_arm(&ev.assumed_observed_arms, "unit.cpp", "#ifdef FOO", label);
            });
        }
    }

    // 1c. `-include` prefix file: live push refuses (Rule 2); skipped push receipts
    //     both the `-include` `#ifdef FOO` arm and `dep.h`'s `#ifdef FOO` arm (Rule 1).
    let inc_live = dir.join("pre_live.h");
    std::fs::write(&inc_live, "#pragma push_macro(\"LLVM_ATTRIBUTE_NOINLINE\")\n").unwrap();
    let inc_skip = dir.join("pre_skip.h");
    std::fs::write(
        &inc_skip,
        "#ifdef FOO\n#pragma push_macro(\"LLVM_ATTRIBUTE_NOINLINE\")\n#endif\n",
    )
    .unwrap();
    let dep_pop = format!(
        "{noinline_chain}#ifdef FOO\n#pragma pop_macro(\"LLVM_ATTRIBUTE_NOINLINE\")\n#endif\nint LLVM_ATTRIBUTE_NOINLINE;\n"
    );
    std::fs::write(dir.join("dep_pop.h"), &dep_pop).unwrap();
    let main_pop = "#include \"dep_pop.h\"\nnamespace legacy { int moved(); }\n";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-include", inc_live.to_str().unwrap()],
            main_pop,
            PpRecordScope::Full,
            |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{compat} live -include push must refuse: {ev:?}"
                );
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
            },
        );
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", "-include", inc_skip.to_str().unwrap()],
            main_pop,
            PpRecordScope::Full,
            |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {ev:?}");
                assert_eq!(ev.assumed_observed_arms.known().unwrap().len(), 4, "{compat}: {ev:?}");
                assert_has_arm(&ev.assumed_observed_arms, "pre_skip.h", "#ifdef FOO", compat);
                assert_has_arm(&ev.assumed_observed_arms, "dep_pop.h", "#ifdef FOO", compat);
            },
        );
    }

    // 1d. C17 (`-x c`) skipped push/pop twin (receipts both `#ifdef FOO` arms).
    let c17_src = format!(
        "\
#ifdef FOO
#pragma push_macro(\"LLVM_ATTRIBUTE_NOINLINE\")
#endif
{noinline_chain}#ifdef FOO
#pragma pop_macro(\"LLVM_ATTRIBUTE_NOINLINE\")
#endif
int LLVM_ATTRIBUTE_NOINLINE;
int moved(void);
"
    );
    let c17_path = dir.join("c17_push_pop.c");
    std::fs::write(&c17_path, &c17_src).unwrap();
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let mut opts = kiln_driver::front_end::FrontEndOptions::default();
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        opts.decl_extents = true;
        let args = vec![
            "-x".into(),
            "c".into(),
            "-std=c17".into(),
            compat.into(),
            "-fsyntax-only".into(),
            c17_path.to_str().unwrap().to_owned(),
        ];
        let res = kiln_driver::front_end::run_front_end("kiln", &args, opts, |fe| {
            let pp = fe.pp.record().unwrap();
            let ev = external_macro_neutrality_with_options(
                fe.ast,
                fe.sm,
                pp,
                "LLVM_ATTRIBUTE_NOINLINE",
                &a6_on,
            );
            assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "C17 {compat}: {ev:?}");
            assert_eq!(ev.assumed_observed_arms.known().unwrap().len(), 4, "C17 {compat}: {ev:?}");
            assert_has_arm(&ev.assumed_observed_arms, "c17_push_pop.c", "#ifdef FOO", compat);
        });
        assert!(res.is_ok(), "C17 {compat} failed: {res:?}");
    }

    // --- 2. Rule 3: Skipped use before live definition receipts `#ifdef FOO`
    //        (for both `M` and wrapper `W`); skipped use after definition does not. ---
    let dep_clean = format!("#ifndef DEP_CLEAN_H\n#define DEP_CLEAN_H\n{noinline_chain}#endif\n");
    std::fs::write(dir.join("dep_clean.h"), &dep_clean).unwrap();
    for (label, src, expect_arms) in [
        (
            "skipped-use-M-before-def",
            "#ifdef FOO\nint LLVM_ATTRIBUTE_NOINLINE;\n#endif\n#include \"dep_clean.h\"\nLLVM_ATTRIBUTE_NOINLINE void f();\nnamespace legacy { int moved(); }\n",
            3usize,
        ),
        (
            "skipped-use-W-before-def",
            "#ifdef FOO\nint W;\n#endif\n#include \"dep_clean.h\"\n#define W LLVM_ATTRIBUTE_NOINLINE\nW void f();\nnamespace legacy { int moved(); }\n",
            3usize,
        ),
        (
            "control-if0-use-before-def",
            "#if 0\nint LLVM_ATTRIBUTE_NOINLINE;\n#endif\n#include \"dep_clean.h\"\nLLVM_ATTRIBUTE_NOINLINE void f();\nnamespace legacy { int moved(); }\n",
            3usize,
        ),
        (
            "control-skipped-use-after-def-unreceipted",
            "#include \"dep_clean.h\"\n#ifdef UNRELATED\nint LLVM_ATTRIBUTE_NOINLINE;\n#endif\nLLVM_ATTRIBUTE_NOINLINE void f();\nnamespace legacy { int moved(); }\n",
            2usize,
        ),
    ] {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{label} {compat}: {ev:?}"
                );
                assert_eq!(
                    ev.assumed_observed_arms.known().unwrap().len(),
                    expect_arms,
                    "{label} {compat}: {ev:?}"
                );
            });
        }
    }

    // --- 3. Rule 2: Defining path & strict include-guard exemption (direct,
    //        `mid.h`, non-exempt `DEP_H`/`MID_H` guards, kill-switch `#ifndef SKIP_DEP`,
    //        and wrapper defining chains/paths). ---
    std::fs::write(
        dir.join("mid_clean.h"),
        "#ifndef MID_CLEAN_H\n#define MID_CLEAN_H 1\n#include \"dep_clean.h\"\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("dep_killswitch.h"),
        format!("#ifndef SKIP_DEP\n{noinline_chain}#endif\n"),
    )
    .unwrap();
    std::fs::write(dir.join("w_def.h"), "#define W LLVM_ATTRIBUTE_NOINLINE\n").unwrap();

    let path_cases: [(&str, String, &str, &str, usize); 8] = [
        (
            "ifndef-no-dep-direct",
            "#ifndef NO_DEP\n#include \"dep_clean.h\"\n#endif\nint LLVM_ATTRIBUTE_NOINLINE;\nnamespace legacy { int moved(); }\n".to_owned(),
            "unit.cpp",
            "implicit #else",
            3,
        ),
        (
            "ifndef-no-dep-via-mid",
            "#ifndef NO_DEP\n#include \"mid_clean.h\"\n#endif\nint LLVM_ATTRIBUTE_NOINLINE;\nnamespace legacy { int moved(); }\n".to_owned(),
            "unit.cpp",
            "implicit #else",
            3,
        ),
        (
            "dep-h-guard-tainted-by-skipped-def",
            "#ifdef FOO\n#define DEP_CLEAN_H\n#endif\n#include \"dep_clean.h\"\nint LLVM_ATTRIBUTE_NOINLINE;\nnamespace legacy { int moved(); }\n".to_owned(),
            "dep_clean.h",
            "implicit #else",
            3,
        ),
        (
            "mid-h-guard-tainted-by-skipped-def",
            "#ifdef FOO\n#define MID_CLEAN_H 1\n#endif\n#include \"mid_clean.h\"\nint LLVM_ATTRIBUTE_NOINLINE;\nnamespace legacy { int moved(); }\n".to_owned(),
            "mid_clean.h",
            "implicit #else",
            3,
        ),
        (
            "killswitch-ifndef-skip-dep",
            "#include \"dep_killswitch.h\"\nint LLVM_ATTRIBUTE_NOINLINE;\nnamespace legacy { int moved(); }\n".to_owned(),
            "dep_killswitch.h",
            "implicit #else",
            3,
        ),
        (
            "wrapper-ifndef-bar",
            format!("{noinline_chain}#ifndef BAR\n#define W LLVM_ATTRIBUTE_NOINLINE\n#endif\nint W;\nnamespace legacy {{ int moved(); }}\n"),
            "unit.cpp",
            "implicit #else",
            3,
        ),
        (
            "wrapper-if-bar-elif-1",
            format!("{noinline_chain}#if defined(BAR)\n#elif 1\n#define W LLVM_ATTRIBUTE_NOINLINE\n#endif\nint W;\nnamespace legacy {{ int moved(); }}\n"),
            "unit.cpp",
            "#if defined(BAR)",
            4,
        ),
        (
            "wrapper-ifndef-no-w-header",
            format!("{noinline_chain}#ifndef NO_W\n#include \"w_def.h\"\n#endif\nint W;\nnamespace legacy {{ int moved(); }}\n"),
            "unit.cpp",
            "implicit #else",
            3,
        ),
    ];
    for (label, src, file_suffix, cond_text, expect_arms) in &path_cases {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{label} {compat}: {ev:?}"
                );
                assert_eq!(
                    ev.assumed_observed_arms.known().unwrap().len(),
                    *expect_arms,
                    "{label} {compat}: {ev:?}"
                );
                assert_has_arm(&ev.assumed_observed_arms, file_suffix, cond_text, label);
            });
        }
    }

    // --- 4. Refused twins (Rule 1 live replacement-list `_Pragma`, Rule 2 live
    //        wrapper `#undef`, Rule S `APPLY()(M)` & slot-diff `#endif`, plus
    //        remaining guard-killing twins). ---
    let refused_cases: [(&str, String); 13] = [
        (
            "live-define-pushm-invoked-in-skipped",
            format!(
                "\
#define PUSHM _Pragma(\"push_macro(\\\"LLVM_ATTRIBUTE_NOINLINE\\\")\")
{noinline_chain}#ifdef FOO
PUSHM
#endif
int LLVM_ATTRIBUTE_NOINLINE;
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "live-define-pragma-wrapper-skipped-arg",
            format!(
                "\
#define PRAGMA(x) _Pragma(#x)
{noinline_chain}#ifdef FOO
PRAGMA(push_macro(\"LLVM_ATTRIBUTE_NOINLINE\"))
#endif
int LLVM_ATTRIBUTE_NOINLINE;
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "wrapper-live-undef",
            format!(
                "\
{noinline_chain}#define W LLVM_ATTRIBUTE_NOINLINE
W void g();
#undef W
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "rule-s-apply-chained-parens",
            format!(
                "\
{noinline_chain}#define F(x) int x##_v;
#define APPLY() F
#ifdef FOO
APPLY()(LLVM_ATTRIBUTE_NOINLINE)
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "rule-s-endif-slot-diff-same-depth",
            format!(
                "\
{noinline_chain}#define F(x) sizeof(#x)
#ifdef OUTER
int y = F(
#ifdef FOO
1) + (
#endif
3 + LLVM_ATTRIBUTE_NOINLINE 2);
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "eod-paren-head-unknown",
            format!(
                "\
{noinline_chain}#define ID(x) x
#ifdef FOO
ID
#ifdef BAR
#endif
(LLVM_ATTRIBUTE_NOINLINE int x;)
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "skipped-func-like-wrapper",
            format!(
                "\
{noinline_chain}#ifdef FOO
#define W(x) LLVM_ATTRIBUTE_NOINLINE
#endif
LLVM_ATTRIBUTE_NOINLINE void f();
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "wrapper-define-parens-nonzero",
            format!(
                "\
{noinline_chain}#define W (LLVM_ATTRIBUTE_NOINLINE)
LLVM_ATTRIBUTE_NOINLINE void f();
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "skipped-state-changed-head",
            format!(
                "\
{noinline_chain}#undef H
#if 0
H(LLVM_ATTRIBUTE_NOINLINE int x;)
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "endif-fills-new-heads-unknown",
            format!(
                "\
{noinline_chain}#define CAT(a, b) a##b
#ifdef FOO
#ifdef BAR
CAT(a,
#else
f(
#endif
1, LLVM_ATTRIBUTE_NOINLINE);
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "opener-snapshots-outer-paren-heads",
            format!(
                "\
{noinline_chain}#define CAT(a, b) a##b
#ifdef FOO
CAT(a,
#ifdef BAR
1
#else
LLVM_ATTRIBUTE_NOINLINE int x;
#endif
)
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "wrapper-in-skipped-if-directive",
            format!(
                "\
{noinline_chain}#define W LLVM_ATTRIBUTE_NOINLINE
W void g();
#if 0
#if defined(W)
#endif
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "endif-diff-from-incoming-head",
            format!(
                "\
{noinline_chain}#if 0
void g() {{
  foo(
#if 0
  ); bar(
#else
  ); bar(
#endif
  1, LLVM_ATTRIBUTE_NOINLINE);
}}
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
    ];
    for (label, src) in &refused_cases {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{label} {compat} must refuse: {ev:?}"
                );
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{label} {compat}");
            });
        }
    }

    // --- 5. Positive controls:
    //        (a) `_MSC_VER` arm with `push_macro` / `#undef` / `pop_macro` stays
    //            answerable (receipts `#elif defined(_MSC_VER)` and `#else`, 2 arms).
    //        (b) Unrelated skipped `#pragma push_macro("UNRELATED")` stays unreceipted (2 arms).
    //        (c) `#else` restores `paren_heads` (`HeadNeutral`, 2 arms).
    //        (d) Unconditional `#define SOLO` under skipped `__attribute__(x)` shim (1 arm).
    //        (e) Single open `#ifndef SOLO_OPEN` certifies placement with A5 only (A6 off). ---
    let positive_2_arms = [
        (
            "msc-ver-arm-push-undef-pop",
            "\
#if __has_attribute(noinline)
#define LLVM_ATTRIBUTE_NOINLINE __attribute__((noinline))
#elif defined(_MSC_VER)
#pragma push_macro(\"LLVM_ATTRIBUTE_NOINLINE\")
#undef LLVM_ATTRIBUTE_NOINLINE
#define LLVM_ATTRIBUTE_NOINLINE __declspec(noinline)
#pragma pop_macro(\"LLVM_ATTRIBUTE_NOINLINE\")
#else
#define LLVM_ATTRIBUTE_NOINLINE
#endif
LLVM_ATTRIBUTE_NOINLINE void f();
namespace legacy { int moved(); }
"
            .to_owned(),
        ),
        (
            "unrelated-skipped-push-pop",
            format!(
                "\
#ifdef FOO
#pragma push_macro(\"UNRELATED\")
#endif
{noinline_chain}#ifdef FOO
#pragma pop_macro(\"UNRELATED\")
#endif
LLVM_ATTRIBUTE_NOINLINE void f();
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "else-restores-paren-heads",
            format!(
                "\
{noinline_chain}#define CAT(a, b) a##b
#ifdef FOO
#ifdef BAR
CAT(a,
#else
LLVM_ATTRIBUTE_NOINLINE int y; (
#endif
)
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
    ];
    for (label, src) in &positive_2_arms {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "{label} {compat} must certify: {ev:?}"
                );
                assert_eq!(
                    ev.assumed_observed_arms.known().unwrap().len(),
                    2,
                    "{label} {compat}: {ev:?}"
                );
            });
        }
    }

    let uncond_shim = "\
#if 0
#define __attribute__(x)
#endif
#define SOLO __attribute__((noinline))
SOLO void f();
namespace legacy { int moved(); }
";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            uncond_shim,
            PpRecordScope::Full,
            |u| {
                let main_file = u.sm.file_name(u.main).to_owned();
                let expected = AssumedObservedArms::Known(
                    [WaivedArmTarget::ConditionalArm {
                        file: main_file,
                        chain_id: 0,
                        arm_index: 0,
                        byte_range: wp5296_directive_range(uncond_shim, "#if 0"),
                        condition_text: "#if 0".to_owned(),
                    }]
                    .into(),
                );
                let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "SOLO", &a6_on);
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {ev:?}");
                assert_eq!(ev.assumed_observed_arms, expected, "{compat}");
            },
        );
    }

    let solo_open = "\
#ifndef SOLO_OPEN
#define SOLO_OPEN __attribute__((noinline))
#endif
SOLO_OPEN void f();
namespace legacy { int moved(); }
";
    let ocut = before(solo_open, "int moved()");
    let allow_solo_only = PlacementOptions::with_a5_allowlist(["SOLO_OPEN"]);
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            solo_open,
            PpRecordScope::Full,
            |u| {
                let found = u.at_opts(ocut, &allow_solo_only).unwrap();
                assert_eq!(
                    found.assumed_external_macros,
                    AssumedExternalMacros::Known(["SOLO_OPEN".to_owned()].into()),
                    "{compat}"
                );
                assert_eq!(found.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
            },
        );
    }
}

/// WP-5324: Coarse fail-closed transitive `_Pragma`/`__pragma` wrapper closure,
/// unconditional skipped `#define` pragma receipting (including paste-formed
/// invocations), strict include-guard non-exemption twins, wrapper earliest-def
/// ordering, solo `__declspec` placement without A6, and Rule S `#else`/`#endif`
/// parenthesis-head diffing.
#[test]
#[allow(clippy::too_many_lines)]
fn wp5324_pragma_wrapper_closure_and_guard_twins() {
    let dir = scratch::scratch("wp5324-pragma-wrappers");
    let a6_on = PlacementOptions::with_a6();
    let noinline_chain = "\
#if __has_attribute(noinline)
#define LLVM_ATTRIBUTE_NOINLINE __attribute__((noinline))
#elif defined(_MSC_VER)
#define LLVM_ATTRIBUTE_NOINLINE __declspec(noinline)
#else
#define LLVM_ATTRIBUTE_NOINLINE
#endif
";
    let assert_has_arm = |arms: &AssumedObservedArms, file_suffix: &str, cond: &str, msg: &str| {
        let set =
            arms.known().unwrap_or_else(|| panic!("{msg}: expected Known arms, got {arms:?}"));
        assert!(
            set.iter().any(|a| matches!(
                a,
                WaivedArmTarget::ConditionalArm { file, condition_text, .. }
                    if file.ends_with(file_suffix) && condition_text == cond
            )),
            "{msg}: missing ({file_suffix}, {cond}) in {set:?}"
        );
    };

    // 1. Coarse fail-closed transitive pragma wrappers (5 refused cases).
    let wrapper_defs = "\
#define STR(x) #x
#define XSTR(x) STR(x)
#define PRAG(x) _Pragma(XSTR(x))
#define CATP(a, b) a##b
";
    let pragma_wrapper_refused = [
        (
            "direct-wrapper-paste",
            format!(
                "\
{wrapper_defs}#ifdef FOO
PRAG(CATP(push, _macro)(\"LLVM_ATTRIBUTE_NOINLINE\"))
#endif
{noinline_chain}#ifdef FOO
PRAG(CATP(pop, _macro)(\"LLVM_ATTRIBUTE_NOINLINE\"))
#endif
int LLVM_ATTRIBUTE_NOINLINE;
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "indirect-wrapper-paste",
            format!(
                "\
{wrapper_defs}#define DO(x) PRAG(x)
#ifdef FOO
DO(CATP(push, _macro)(\"LLVM_ATTRIBUTE_NOINLINE\"))
#endif
{noinline_chain}#ifdef FOO
DO(CATP(pop, _macro)(\"LLVM_ATTRIBUTE_NOINLINE\"))
#endif
int LLVM_ATTRIBUTE_NOINLINE;
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "direct-hashhash-and-two-level-wrapper",
            format!(
                "\
{wrapper_defs}#define DO(x) PRAG(x)
#define DO2(x) DO(x)
#ifdef FOO
DO2(push##_macro(\"LLVM_ATTRIBUTE_NOINLINE\"))
#endif
{noinline_chain}int LLVM_ATTRIBUTE_NOINLINE;
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "wrapper-paste-targeting-attr-wrapper",
            format!(
                "\
{wrapper_defs}{noinline_chain}#define W LLVM_ATTRIBUTE_NOINLINE
#ifdef FOO
PRAG(CATP(push, _macro)(\"W\"))
#endif
#ifdef FOO
PRAG(CATP(pop, _macro)(\"W\"))
#endif
int W;
namespace legacy {{ int moved(); }}
"
            ),
        ),
    ];
    for (label, src) in &pragma_wrapper_refused {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert!(
                    matches!(ev.verdict, ExternalMacroNeutrality::Unknown(_)),
                    "{label} {compat} must refuse: {ev:?}"
                );
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{label} {compat}");
            });
        }
    }

    // Case 4: pragma wrapper + paste push in `-include` prefix file, pop in `dep.h`.
    let pre_wrap = dir.join("pre_wrap.h");
    std::fs::write(
        &pre_wrap,
        format!(
            "{wrapper_defs}#ifdef FOO\nPRAG(CATP(push, _macro)(\"LLVM_ATTRIBUTE_NOINLINE\"))\n#endif\n"
        ),
    )
    .unwrap();
    let dep_wrap = dir.join("dep_wrap.h");
    std::fs::write(
        &dep_wrap,
        format!(
            "{noinline_chain}#ifdef FOO\nPRAG(CATP(pop, _macro)(\"LLVM_ATTRIBUTE_NOINLINE\"))\n#endif\nint LLVM_ATTRIBUTE_NOINLINE;\n"
        ),
    )
    .unwrap();
    let main_wrap = "#include \"dep_wrap.h\"\nnamespace legacy { int moved(); }\n";
    let pre_wrap_s = pre_wrap.to_str().unwrap().to_owned();
    let inc_dir_flag = format!("-I{}", dir.display());
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", &inc_dir_flag, "-include", &pre_wrap_s],
            main_wrap,
            PpRecordScope::Full,
            |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert!(
                    matches!(ev.verdict, ExternalMacroNeutrality::Unknown(_)),
                    "prefix-wrapper-paste {compat} must refuse: {ev:?}"
                );
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{compat}");
            },
        );
    }

    // 2. Unconditional skipped `#define` pragma receipting even when invoked via paste.
    let paste_ref_src = format!(
        "\
#define CATP(a, b) a##b
#ifdef FOO
#define PUSHM _Pragma(\"push_macro(\\\"LLVM_ATTRIBUTE_NOINLINE\\\")\")
#define POPM _Pragma(\"pop_macro(\\\"LLVM_ATTRIBUTE_NOINLINE\\\")\")
#endif
enum {{ CATP(PU, SHM) }};
{noinline_chain}enum {{ CATP(PO, PM) }};
int LLVM_ATTRIBUTE_NOINLINE;
namespace legacy {{ int moved(); }}
"
    );
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            &paste_ref_src,
            PpRecordScope::Full,
            |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::HeadNeutral,
                    "paste-ref {compat}: {ev:?}"
                );
                assert_eq!(
                    ev.assumed_observed_arms.known().unwrap().len(),
                    3,
                    "paste-ref {compat}: {ev:?}"
                );
                assert_has_arm(&ev.assumed_observed_arms, "unit.cpp", "#ifdef FOO", "paste-ref");
            },
        );
    }

    // 3. Harmless static `_Pragma`/`__pragma` macros (Compiler.h & cdefs.h shape) stay clean.
    let harmless_pragmas = format!(
        "\
#define DIAG_PUSH _Pragma(\"GCC diagnostic push\")
#define DIAG_POP _Pragma(\"GCC diagnostic pop\")
#ifdef _MSC_VER
#define PACKED(d) __pragma(pack(push, 1)) d __pragma(pack(pop))
#endif
#define WARN1(msg) _Pragma(#msg)
#define WARN(msg) WARN1(GCC warning msg)
#define OLD_SIG(s) WARN(\"deprecated\") (s)
{noinline_chain}LLVM_ATTRIBUTE_NOINLINE void f();
namespace legacy {{ int moved(); }}
"
    );
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            &harmless_pragmas,
            PpRecordScope::Full,
            |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {ev:?}");
                assert_eq!(ev.assumed_observed_arms.known().unwrap().len(), 2, "{compat}: {ev:?}");
            },
        );
    }

    // 4. Single-definition `SOLO` with skipped push/pop requires A6 with both `#ifdef FOO` arms.
    let solo_push_pop = "\
#ifdef FOO
#pragma push_macro(\"SOLO\")
#endif
#define SOLO __attribute__((noinline))
#ifdef FOO
#pragma pop_macro(\"SOLO\")
#endif
int SOLO;
namespace legacy { int moved(); }
";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            solo_push_pop,
            PpRecordScope::Full,
            |u| {
                assert_eq!(
                    external_macro_neutrality(u.ast, u.sm, u.pp, "SOLO"),
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::PushPopMacro),
                    "solo-push-pop A6 off {compat}"
                );
                let ev = external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "SOLO", &a6_on);
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {ev:?}");
                assert_eq!(
                    ev.assumed_observed_arms.known().unwrap().len(),
                    2,
                    "solo-push-pop must receipt both FOO arms {compat}: {ev:?}"
                );
            },
        );
    }

    // 5. Wrapper earliest-def ordering: skipped use AFTER live `#define W` needs no extra arm.
    let wrapper_after_def = format!(
        "\
{noinline_chain}#define W LLVM_ATTRIBUTE_NOINLINE
#ifdef UNRELATED
W void f();
#endif
W void g();
namespace legacy {{ int moved(); }}
"
    );
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17"],
            &wrapper_after_def,
            PpRecordScope::Full,
            |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {ev:?}");
                assert_eq!(
                    ev.assumed_observed_arms.known().unwrap().len(),
                    2,
                    "wrapper-after-def must not charge UNRELATED {compat}: {ev:?}"
                );
            },
        );
    }

    // 7. Strict include-guard non-exemption twins (4 live conditions -> guard implicit #else charged).
    let guarded_dep = format!("#ifndef DEP_H\n#define DEP_H\n{noinline_chain}#endif\n");
    std::fs::write(dir.join("guard_dep.h"), &guarded_dep).unwrap();
    let guard_tainted_cases = [
        (
            "guard-skipped-undef",
            "#include \"guard_dep.h\"\n#ifdef FOO\n#undef DEP_H\n#endif\nLLVM_ATTRIBUTE_NOINLINE void f();\nnamespace legacy { int moved(); }\n",
        ),
        (
            "guard-skipped-push-macro",
            "#include \"guard_dep.h\"\n#ifdef FOO\n#pragma push_macro(\"DEP_H\")\n#endif\nLLVM_ATTRIBUTE_NOINLINE void f();\nnamespace legacy { int moved(); }\n",
        ),
        (
            "guard-live-undef",
            "#include \"guard_dep.h\"\n#undef DEP_H\nLLVM_ATTRIBUTE_NOINLINE void f();\nnamespace legacy { int moved(); }\n",
        ),
    ];
    for (label, main_src) in &guard_tainted_cases {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(
                dir.as_ref(),
                compat,
                &["-std=c++17", &inc_dir_flag],
                main_src,
                PpRecordScope::Full,
                |u| {
                    let ev = external_macro_neutrality_with_options(
                        u.ast,
                        u.sm,
                        u.pp,
                        "LLVM_ATTRIBUTE_NOINLINE",
                        &a6_on,
                    );
                    assert_eq!(
                        ev.verdict,
                        ExternalMacroNeutrality::HeadNeutral,
                        "{label} {compat}: {ev:?}"
                    );
                    assert_eq!(
                        ev.assumed_observed_arms.known().unwrap().len(),
                        3,
                        "{label} {compat}: {ev:?}"
                    );
                    assert_has_arm(
                        &ev.assumed_observed_arms,
                        "guard_dep.h",
                        "implicit #else",
                        label,
                    );
                },
            );
        }
    }
    // Sub-header defining the guard macro (`def_base != guard_base`): guard is NOT exempt.
    std::fs::write(dir.join("set_sub_guard.h"), "#define SUB_GUARD_H\n").unwrap();
    std::fs::write(
        dir.join("sub_guard_dep.h"),
        format!("#ifndef SUB_GUARD_H\n#include \"set_sub_guard.h\"\n{noinline_chain}#endif\n"),
    )
    .unwrap();
    let sub_guard_main = "#include \"sub_guard_dep.h\"\nLLVM_ATTRIBUTE_NOINLINE void f();\nnamespace legacy { int moved(); }\n";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        with_front_end(
            dir.as_ref(),
            compat,
            &["-std=c++17", &inc_dir_flag],
            sub_guard_main,
            PpRecordScope::Full,
            |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{compat}: {ev:?}");
                assert_eq!(
                    ev.assumed_observed_arms.known().unwrap().len(),
                    3,
                    "sub-header guard must charge implicit #else {compat}: {ev:?}"
                );
                assert_has_arm(
                    &ev.assumed_observed_arms,
                    "sub_guard_dep.h",
                    "implicit #else",
                    "sub-header-guard",
                );
            },
        );
    }

    // 8. Rule S opener snapshot and `#else` / `#endif` head-diff twins.
    let rule_s_refused = [
        (
            "opener-snapshot-macro-head",
            format!(
                "\
{noinline_chain}#define F(a, b) b##_v;
#ifdef FOO
F(1,
#ifdef BAR
2
#else
int LLVM_ATTRIBUTE_NOINLINE
#endif
)
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "arm0-changes-head-before-else",
            format!(
                "\
{noinline_chain}#if 0
void g() {{
  foo(
#ifdef BAR
  ); bar(
#else
  0
#endif
  , LLVM_ATTRIBUTE_NOINLINE);
}}
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
        (
            "arm1-changes-head-before-endif",
            format!(
                "\
{noinline_chain}#if 0
void g() {{
  foo(
#ifdef BAR
  0
#else
  ); bar(
#endif
  , LLVM_ATTRIBUTE_NOINLINE);
}}
#endif
namespace legacy {{ int moved(); }}
"
            ),
        ),
    ];
    for (label, src) in &rule_s_refused {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            with_front_end(dir.as_ref(), compat, &["-std=c++17"], src, PpRecordScope::Full, |u| {
                let ev = external_macro_neutrality_with_options(
                    u.ast,
                    u.sm,
                    u.pp,
                    "LLVM_ATTRIBUTE_NOINLINE",
                    &a6_on,
                );
                assert_eq!(
                    ev.verdict,
                    ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine),
                    "{label} {compat} must refuse: {ev:?}"
                );
                assert_eq!(ev.assumed_observed_arms, AssumedObservedArms::None, "{label} {compat}");
            });
        }
    }
}
