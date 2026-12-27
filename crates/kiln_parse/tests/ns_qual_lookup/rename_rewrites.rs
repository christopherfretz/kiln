//! WP-4534 step 2: namespace rename token rewrite set (`rename_rewrites`) and
//! token-source rewrite hook (`ParseOptions::ns_token_rewrites`, spec/ast.md
//! §4.3.1, spec/parse.md §2.7).

use super::*;
use kiln_ast::dump::{DumpOptions, dump_to_string};
use kiln_ast::ns_lookup::{NsTokenAction, NsTokenRewrites, rename_rewrites};
use kiln_parse::{ConstexprLimits, continue_preprocessed, new_sema, parse_prefix, parse_tu};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;
use std::collections::HashSet;

struct ParsedRun {
    ast: Ast,
    sm: SourceManager,
    i: Arc<Interner>,
    errors: Vec<String>,
    tokens: Option<kiln_parse::TokenTable>,
}

fn run_parse(
    src: &str,
    arch: Arch,
    reflection: bool,
    token_table: bool,
    rewrites: Option<Arc<NsTokenRewrites>>,
) -> ParsedRun {
    let i = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(arch);
    let opts = ParseOptions {
        written_refs: true,
        decl_extents: true,
        reflection,
        token_table,
        ns_token_rewrites: rewrites,
        ..Default::default()
    };
    let tu = parse_tu(&sm, &i, file, &engine, target, &opts, ConstexprLimits::default());
    let errors =
        sink.take().iter().filter(|d| d.level == Level::Error).map(|d| d.message.clone()).collect();
    drop(engine);
    ParsedRun { ast: tu.ast, sm, i, errors, tokens: tu.token_table }
}

fn find_ns(ast: &Ast, i: &Interner, p: &str) -> DeclId {
    let mut cur = ast.tu;
    for c in p.split("::") {
        cur = if c.is_empty() {
            ast.members(cur)
                .find(|&m| {
                    let d = ast.decls.get(m);
                    d.kind() == DeclKind::Namespace && d.name().is_empty()
                })
                .expect("unnamed namespace")
        } else {
            ast.lookup_local(cur, DeclName::ident(i.intern(c)))
                .iter()
                .find(|&d| ast.decls.get(d).kind() == DeclKind::Namespace)
                .unwrap_or_else(|| panic!("namespace {c} in {p}"))
        };
    }
    ast.first(cur)
}

fn assert_rewrite_equals_edit(
    label: &str,
    src: &str,
    edited: &str,
    renames: &[(&str, &[&str])],
    arch: Arch,
    reflection: bool,
) {
    let orig = run_parse(src, arch, reflection, false, None);
    assert!(orig.errors.is_empty(), "{label}: original source had errors: {:?}", orig.errors);
    let owned_paths: Vec<Vec<Symbol>> =
        renames.iter().map(|(_, path)| path.iter().map(|s| orig.i.intern(s)).collect()).collect();
    let entries: Vec<(DeclId, &[Symbol])> = renames
        .iter()
        .zip(&owned_paths)
        .map(|((ns, _), path)| (find_ns(&orig.ast, &orig.i, ns), path.as_slice()))
        .collect();
    let cf = NsCounterfactual { rename_ns: &entries, ..Default::default() };
    let rewrites = rename_rewrites(&orig.ast, &orig.sm, &cf)
        .unwrap_or_else(|e| panic!("{label}: rename_rewrites failed: {e:?}"));

    let rewritten = run_parse(src, arch, reflection, false, Some(Arc::new(rewrites)));
    let textual = run_parse(edited, arch, reflection, false, None);

    let rewritten_dump = dump_to_string(&rewritten.ast, &DumpOptions::default());
    let textual_dump = dump_to_string(&textual.ast, &DumpOptions::default());
    assert_eq!(
        rewritten_dump, textual_dump,
        "{label}: rewritten AST dump differed from textual edit"
    );
    assert_eq!(
        rewritten.errors, textual.errors,
        "{label}: rewritten diagnostics differed from textual edit"
    );
}

// --- 1. Every layout test from `rename.rs`: rewritten run == textual edit ---

#[test]
#[allow(clippy::too_many_lines, reason = "covers every layout fixture from rename.rs")]
fn layout_tests_rewritten_ast_dump_equals_textual_edit() {
    // 1. merges_descendants_and_preserves_positioned_lookup_order
    assert_rewrite_equals_edit(
        "merges_descendants",
        "long select(long);
         namespace mason { int select(int); }
         namespace mason::yaml {
           long choose(long);
           int duplicate(int);
           int x = 1;
           auto earlier = choose(0);
         }
         namespace llvm::yaml {
           int choose(int);
           long duplicate(int);
           int x = 2;
           auto inner = choose(0);
           auto parent = select(0);
         }
         auto outer = ::mason::yaml::choose(0);
         namespace client {
           using namespace ::mason::yaml;
           auto nominated = choose(0);
         }
         auto stale = ::llvm::yaml::choose(0);",
        "long select(long);
         namespace mason { int select(int); }
         namespace mason::yaml {
           long choose(long);
           int duplicate(int);
           int x = 1;
           auto earlier = choose(0);
         }
         namespace mason::yaml {
           int choose(int);
           long duplicate(int);
           int x = 2;
           auto inner = choose(0);
           auto parent = select(0);
         }
         auto outer = ::mason::yaml::choose(0);
         namespace client {
           using namespace ::mason::yaml;
           auto nominated = choose(0);
         }
         auto stale = ::mason::yaml::choose(0);",
        &[("llvm", &["mason"])],
        Arch::X86_64,
        false,
    );

    // 2. assert_original_cross_kind_fixture_refused
    assert_rewrite_equals_edit(
        "original_cross_kind",
        "long select(long);
         namespace mason { int select(int); }
         namespace mason::yaml {
           long choose(long);
           int duplicate(int);
           int x = 1;
           namespace CrossKind {}
           auto earlier = choose(0);
         }
         namespace llvm::yaml {
           int choose(int);
           long duplicate(int);
           int x = 2;
           struct CrossKind {};
           auto inner = choose(0);
           auto parent = select(0);
         }",
        "long select(long);
         namespace mason { int select(int); }
         namespace mason::yaml {
           long choose(long);
           int duplicate(int);
           int x = 1;
           namespace CrossKind {}
           auto earlier = choose(0);
         }
         namespace mason::yaml {
           int choose(int);
           long duplicate(int);
           int x = 2;
           struct CrossKind {};
           auto inner = choose(0);
           auto parent = select(0);
         }",
        &[("llvm", &["mason"])],
        Arch::X86_64,
        false,
    );

    // 3. rejects_namespace_vs_non_namespace_conflicts_symmetrically (all 4)
    for (label, src, edited) in [
        (
            "existing-ns-vs-moved-var",
            "namespace mason::yaml { int y; }
             namespace llvm { int yaml; }",
            "namespace mason::yaml { int y; }
             namespace mason { int yaml; }",
        ),
        (
            "moved-ns-vs-existing-var",
            "namespace mason { int yaml; }
             namespace llvm::yaml { int y; }",
            "namespace mason { int yaml; }
             namespace mason::yaml { int y; }",
        ),
        (
            "existing-nested-ns-vs-moved-struct",
            "namespace mason::yaml { namespace CrossKind {} }
             namespace llvm::yaml { struct CrossKind {}; }",
            "namespace mason::yaml { namespace CrossKind {} }
             namespace mason::yaml { struct CrossKind {}; }",
        ),
        (
            "moved-nested-ns-vs-existing-struct",
            "namespace mason::yaml { struct CrossKind {}; }
             namespace llvm::yaml { namespace CrossKind {} }",
            "namespace mason::yaml { struct CrossKind {}; }
             namespace mason::yaml { namespace CrossKind {} }",
        ),
    ] {
        assert_rewrite_equals_edit(
            label,
            src,
            edited,
            &[("llvm", &["mason"])],
            Arch::X86_64,
            false,
        );
    }

    // 4. wraps_all_openings_in_place_without_pp1
    assert_rewrite_equals_edit(
        "wraps_all_openings",
        "#define ADD(n) int n;
         namespace std { int unrelated; }
         namespace llvm { namespace yaml { ADD(first) } }
         namespace llvm { namespace yaml { ADD(second) } }",
        "#define ADD(n) int n;
         namespace std { int unrelated; }
         namespace outer::mason::llvm { namespace yaml { ADD(first) } }
         namespace outer::mason::llvm { namespace yaml { ADD(second) } }",
        &[("llvm", &["outer", "mason", "llvm"])],
        Arch::AArch64,
        false,
    );

    // 5. composes_with_explicit_creation_and_a_descendant_rehome (rename-only)
    assert_rewrite_equals_edit(
        "composes_rename_only",
        "namespace llvm { namespace yaml { int x; } namespace kept {} }\n",
        "namespace mason { namespace yaml { int x; } namespace kept {} }\n",
        &[("llvm", &["mason"])],
        Arch::X86_64,
        false,
    );

    // 6. composition_still_checks_namespace_layout_names
    assert_rewrite_equals_edit(
        "layout_name_conflict",
        "namespace llvm {} int mason; namespace old {}",
        "namespace mason {} int mason; namespace old {}",
        &[("llvm", &["mason"])],
        Arch::X86_64,
        false,
    );

    // 7. wraps_at_the_original_opening_before_an_existing_parent
    assert_rewrite_equals_edit(
        "wraps_before_existing_parent",
        "namespace llvm { struct Type {}; int value; }
         int probe;
         namespace mason { int later; }",
        "namespace mason::llvm { struct Type {}; int value; }
         int probe;
         namespace mason { int later; }",
        &[("llvm", &["mason", "llvm"])],
        Arch::X86_64,
        false,
    );

    // 8. in_place_wrap_keeps_a_partial_macro_invocation_in_its_body
    assert_rewrite_equals_edit(
        "partial_macro_in_body",
        "#define BODY int value; } int sibling;\n
         namespace llvm { namespace yaml { BODY }",
        "#define BODY int value; } int sibling;\n
         namespace mason::llvm { namespace yaml { BODY }",
        &[("llvm", &["mason", "llvm"])],
        Arch::X86_64,
        false,
    );

    // 9. merged_scope_keeps_rooted_directives_and_hides_same_scope_tags
    assert_rewrite_equals_edit(
        "merged_scope_rooted_directives",
        "namespace shared { int reachable; }
         namespace mason { struct Name {}; }
         namespace llvm { int Name; using namespace ::shared; }
         int probe;",
        "namespace shared { int reachable; }
         namespace mason { struct Name {}; }
         namespace mason { int Name; using namespace ::shared; }
         int probe;",
        &[("llvm", &["mason"])],
        Arch::X86_64,
        false,
    );

    // 10. nested_rename_keeps_its_lexical_parent
    assert_rewrite_equals_edit(
        "nested_rename",
        "namespace llvm::yaml { int member; } namespace other {}",
        "namespace llvm::leaf { int member; } namespace other {}",
        &[("llvm::yaml", &["llvm", "leaf"])],
        Arch::X86_64,
        false,
    );

    // 11. inline_opening_must_precede_plain_wrappers_and_reopenings
    for (label, src, edited, target) in [
        (
            "inline_before_wrap",
            "inline namespace mason {} namespace llvm { int x; }",
            "inline namespace mason {} namespace mason::llvm { int x; }",
            &["mason", "llvm"][..],
        ),
        (
            "inline_after_wrap",
            "namespace llvm { int x; } inline namespace mason {}",
            "namespace mason::llvm { int x; } inline namespace mason {}",
            &["mason", "llvm"][..],
        ),
        (
            "inline_after_merge",
            "namespace llvm { int x; } inline namespace mason {}",
            "namespace mason { int x; } inline namespace mason {}",
            &["mason"][..],
        ),
        (
            "inline_before_merge",
            "inline namespace mason {} namespace llvm { int x; }",
            "inline namespace mason {} namespace mason { int x; }",
            &["mason"][..],
        ),
    ] {
        assert_rewrite_equals_edit(label, src, edited, &[("llvm", target)], Arch::X86_64, false);
    }

    // 12. wraps_nested_openings_below_their_original_lexical_parent
    assert_rewrite_equals_edit(
        "wraps_nested_below_parent",
        "namespace llvm {
           namespace yaml { int early; }
           namespace mason { namespace yaml { int existing; } }
         }
         namespace llvm::yaml { int later; }",
        "namespace llvm {
           namespace mason::yaml { int early; }
           namespace mason { namespace yaml { int existing; } }
         }
         namespace llvm::mason::yaml { int later; }",
        &[("llvm::yaml", &["llvm", "mason", "yaml"])],
        Arch::X86_64,
        false,
    );

    // 13. warm_path_lookup_ignores_unrelated_namespace_children fixture
    assert_rewrite_equals_edit(
        "warm_path_fixture",
        "namespace llvm::yaml { int a; } namespace mason::yaml { int b; } namespace unrelated_0 {}",
        "namespace mason::yaml { int a; } namespace mason::yaml { int b; } namespace unrelated_0 {}",
        &[("llvm", &["mason"])],
        Arch::X86_64,
        false,
    );
}

// --- 2. Raw `Loc` identity of macro-expansion tokens across two runs ---

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "multi-run raw Loc identity comparison across macro forms"
)]
fn raw_loc_identity_of_macro_expansion_tokens_matches_across_two_runs() {
    let src = "\
#define DECL_VAR(n, v) int n = v;
#define USE_LLVM() llvm::a
#define QUAL(ns) ns::a
#define INNER llvm
#define OUTER INNER
#define ID(x) x
#define GET() llvm
namespace llvm {
  DECL_VAR(a, 1)
}
namespace other {
  DECL_VAR(a, 2)
}
int r1 = USE_LLVM();
int r2 = QUAL(llvm);
int r3 = QUAL(other);
int r4 = OUTER::a;
int r5 = ID(GET())::a;
";
    let edited_rename = "\
#define DECL_VAR(n, v) int n = v;
#define USE_LLVM() mason::a
#define QUAL(ns) ns::a
#define INNER mason
#define OUTER INNER
#define ID(x) x
#define GET() mason
namespace mason {
  DECL_VAR(a, 1)
}
namespace other {
  DECL_VAR(a, 2)
}
int r1 = USE_LLVM();
int r2 = QUAL(mason);
int r3 = QUAL(other);
int r4 = OUTER::a;
int r5 = ID(GET())::a;
";
    let edited_wrap = "\
#define DECL_VAR(n, v) int n = v;
#define USE_LLVM() outer::llvm::a
#define QUAL(ns) ns::a
#define INNER outer::llvm
#define OUTER INNER
#define ID(x) x
#define GET() outer::llvm
namespace outer::llvm {
  DECL_VAR(a, 1)
}
namespace other {
  DECL_VAR(a, 2)
}
int r1 = USE_LLVM();
int r2 = QUAL(outer::llvm);
int r3 = QUAL(other);
int r4 = OUTER::a;
int r5 = ID(GET())::a;
";

    let run1 = run_parse(src, Arch::X86_64, false, true, None);
    assert!(run1.errors.is_empty(), "{:?}", run1.errors);
    let llvm = find_ns(&run1.ast, &run1.i, "llvm");

    // Collect every macro-origin written-ref Loc in run 1.
    let macro_ref_locs_1: Vec<u32> = run1
        .ast
        .written_refs
        .iter()
        .filter(|(_, r)| r.range.lo.is_macro())
        .map(|(_, r)| r.range.lo.to_raw())
        .collect();
    assert!(macro_ref_locs_1.len() >= 8, "expected macro ref locs: {macro_ref_locs_1:?}");

    // Collect the raw Loc of macro-expanded `DECL_VAR(a, 1)` inside `llvm`.
    let a_decl_1 = run1
        .ast
        .lookup_local(llvm, DeclName::ident(run1.i.intern("a")))
        .iter()
        .next()
        .expect("llvm::a");
    let a_loc_1 = run1.ast.decls.get(a_decl_1).loc();
    assert!(a_loc_1.is_macro(), "DECL_VAR(a, 1) should have a macro Loc");

    // Collect all macro token raw Locs from run 1's TokenTable.
    let tt1 = run1.tokens.as_ref().expect("token table");
    let macro_tok_locs_1: std::collections::BTreeSet<u32> =
        tt1.rows().iter().filter(|r| r.loc().is_macro()).map(|r| r.loc().to_raw()).collect();
    assert!(!macro_tok_locs_1.is_empty());

    for (label, target, edited) in [
        ("pure-rename", &["mason"][..], edited_rename),
        ("wrap", &["outer", "llvm"][..], edited_wrap),
    ] {
        let syms: Vec<Symbol> = target.iter().map(|s| run1.i.intern(s)).collect();
        let edits = [(llvm, syms.as_slice())];
        let cf = NsCounterfactual { rename_ns: &edits, ..Default::default() };
        let rewrites = rename_rewrites(&run1.ast, &run1.sm, &cf).expect(label);

        // Fresh SourceManager + Interner in run 2!
        let run2 = run_parse(src, Arch::X86_64, false, true, Some(Arc::new(rewrites)));
        assert!(run2.errors.is_empty(), "{label}: {:?}", run2.errors);

        // 1. AST dump matches textual edit.
        let textual = run_parse(edited, Arch::X86_64, false, false, None);
        assert_eq!(
            dump_to_string(&run2.ast, &DumpOptions::default()),
            dump_to_string(&textual.ast, &DumpOptions::default()),
            "{label}: AST dump mismatch"
        );

        // 2. Macro-expanded `a` inside the renamed namespace keeps identical raw Loc.
        let target_path = target.join("::");
        let renamed_ns = find_ns(&run2.ast, &run2.i, &target_path);
        let a_decl_2 = run2
            .ast
            .lookup_local(renamed_ns, DeclName::ident(run2.i.intern("a")))
            .iter()
            .next()
            .expect("renamed a");
        assert_eq!(
            run2.ast.decls.get(a_decl_2).loc().to_raw(),
            a_loc_1.to_raw(),
            "{label}: macro-expanded Decl Loc drifted"
        );

        // 3. Every macro-origin token Loc from run 1 exists with the EXACT same
        // raw Loc in run 2 (including rewritten macro tokens!).
        let tt2 = run2.tokens.as_ref().expect("token table 2");
        let macro_tok_locs_2: std::collections::BTreeSet<u32> =
            tt2.rows().iter().filter(|r| r.loc().is_macro()).map(|r| r.loc().to_raw()).collect();
        assert_eq!(
            macro_tok_locs_1, macro_tok_locs_2,
            "{label}: macro token raw Loc sets differed across runs"
        );

        // 4. Every macro-origin written-ref Loc from run 1 is still present in run 2.
        let macro_ref_locs_2: std::collections::BTreeSet<u32> = run2
            .ast
            .written_refs
            .iter()
            .filter(|(_, r)| r.range.lo.is_macro())
            .map(|(_, r)| r.range.lo.to_raw())
            .collect();
        for raw in &macro_ref_locs_1 {
            assert!(
                macro_ref_locs_2.contains(raw),
                "{label}: macro written-ref raw Loc {raw} missing in run 2"
            );
        }
    }
}

// --- 3. Every opening & reference kind (C++ standard sections) ---

/// `[namespace.def.general]/1`, `/3`, `/7`: single, reopened, C++17 nested,
/// C++20 inline, nested inline, attributed, and multiple simultaneous roots.
#[test]
fn openings_single_reopened_nested_inline_and_attributed() {
    // Wrapping an `inline namespace` and its plain reopening ([namespace.def.general]/3).
    // In `int x = a + llvm::b;`, `a` was unqualified so after wrapping `llvm`
    // under `mason`, unqualified `a` fails to resolve identically in both runs.
    assert_rewrite_equals_edit(
        "wrap_inline_and_reopen",
        "inline namespace llvm { int a = 1; }
         namespace llvm { int b = 2; }
         int x = a + llvm::b;",
        "namespace mason::inline llvm { int a = 1; }
         namespace mason::llvm { int b = 2; }
         int x = a + mason::llvm::b;",
        &[("llvm", &["mason", "llvm"])],
        Arch::X86_64,
        false,
    );
    // Note: in `int x = a + llvm::b;` above, `a` was unqualified so after
    // wrapping `llvm` under `mason`, unqualified `a` fails to resolve unless
    // qualified — verify BOTH rewritten and textual fail identically!
    assert_rewrite_equals_edit(
        "wrap_inline_qualified_ref",
        "inline namespace llvm { int a = 1; }
         namespace llvm { int b = 2; }
         int x = llvm::a + llvm::b;",
        "namespace mason::inline llvm { int a = 1; }
         namespace mason::llvm { int b = 2; }
         int x = mason::llvm::a + mason::llvm::b;",
        &[("llvm", &["mason", "llvm"])],
        Arch::X86_64,
        false,
    );

    // Wrapping a nested `namespace a::inline b` ([namespace.def.general]/1).
    assert_rewrite_equals_edit(
        "wrap_nested_inline",
        "namespace a::inline b { int v = 1; }
         int x = a::b::v;",
        "namespace a::wrap::inline b { int v = 1; }
         int x = a::wrap::b::v;",
        &[("a::b", &["a", "wrap", "b"])],
        Arch::X86_64,
        false,
    );

    // Pure rename and wrap of attributed namespace openings ([namespace.def.general]/1).
    assert_rewrite_equals_edit(
        "rename_attributed_opening",
        "namespace [[deprecated]] llvm { int v = 1; }
         int x = llvm::v;",
        "namespace [[deprecated]] mason { int v = 1; }
         int x = mason::v;",
        &[("llvm", &["mason"])],
        Arch::X86_64,
        false,
    );
    assert_rewrite_equals_edit(
        "wrap_attributed_opening",
        "namespace [[deprecated]] llvm { int v = 1; }
         int x = llvm::v;",
        "namespace outer::mason { namespace [[deprecated]] llvm { int v = 1; } }
         int x = outer::mason::llvm::v;",
        &[("llvm", &["outer", "mason", "llvm"])],
        Arch::X86_64,
        false,
    );
    assert_rewrite_equals_edit(
        "wrap_and_rename_attributed_opening",
        "namespace [[deprecated]] llvm { int v = 1; }
         int x = llvm::v;",
        "namespace outer { namespace [[deprecated]] mason { int v = 1; } }
         int x = outer::mason::v;",
        &[("llvm", &["outer", "mason"])],
        Arch::X86_64,
        false,
    );

    // Multiple simultaneous non-overlapping roots.
    assert_rewrite_equals_edit(
        "multiple_roots",
        "namespace alpha { int a = 1; }
         namespace beta { int b = 2; }
         int s = alpha::a + beta::b;",
        "namespace one { int a = 1; }
         namespace wrap::two { int b = 2; }
         int s = one::a + wrap::two::b;",
        &[("alpha", &["one"]), ("beta", &["wrap", "two"])],
        Arch::X86_64,
        false,
    );
}

/// Covers every non-reflection C++ reference form: qualified/unqualified refs,
/// namespace aliases (`[namespace.alias]`), using-directives (`[namespace.udir]`),
/// using-declarations (`[namespace.udecl]`, `[enum.udecl]`), out-of-line defs
/// (`[dcl.meaning]`), friends (`[class.friend]`), explicit specializations &
/// instantiations (`[temp.expl.spec]`, `[temp.explicit]`), base specifiers &
/// mem-initializers (`[class.derived]`, `[class.base.init]`).
#[test]
fn references_cover_all_cpp_forms_for_rename_and_wrap() {
    let src = "\
namespace llvm {
  int val = 1;
  extern int out_var;
  void fn();
  struct Base { int k; Base(int v) : k(v) {} };
  struct Fwd;
  enum class Color { Red, Blue };
  template <class T> struct Box { static constexpr int tag = 1; };
  template <class T> int tf(T x) { return static_cast<int>(x); }
  namespace sub { int inner = 4; }
}
// Out-of-line definitions ([dcl.meaning]/1)
int llvm::out_var = 2;
void llvm::fn() {}
struct llvm::Fwd { int f; };

// Explicit specialization & instantiation ([temp.expl.spec], [temp.explicit])
template <> struct llvm::Box<int> { static constexpr int tag = 9; };
template struct llvm::Box<long>;
template <> int llvm::tf<int>(int x) { return x + 1; }
template int llvm::tf<long>(long);

// Namespace aliases ([namespace.alias]): alias target renamed, alias name kept
namespace L = llvm;
namespace L2 = L;
namespace LS = ::llvm::sub;
int via_alias = L::val + L2::val + LS::inner;

// Using-directives ([namespace.udir])
namespace udir_root {
  using namespace llvm;
  int v = val;
}
namespace udir_sub {
  using namespace ::llvm::sub;
  int v = inner;
}
namespace udir_alias {
  using namespace L;
  int v = val;
}

// Using-declarations ([namespace.udecl], [enum.udecl])
namespace udecl_user {
  using llvm::val;
  using ::llvm::Base;
  using enum llvm::Color;
  int v = val;
  llvm::Color c = Red;
}

// Friends, base specifiers, mem-initializers ([class.friend], [class.derived], [class.base.init])
struct Derived : llvm::Base {
  Derived() : llvm::Base(llvm::val) {}
  friend void llvm::fn();
  friend struct llvm::Fwd;
  template <class T> friend struct llvm::Box;
};

int check_all = ::llvm::Box<int>::tag + llvm::tf(3) + llvm::sub::inner;
";

    let edited_rename = src.replace("llvm", "mason");
    assert_rewrite_equals_edit(
        "all_refs_pure_rename",
        src,
        &edited_rename,
        &[("llvm", &["mason"])],
        Arch::X86_64,
        false,
    );

    let edited_wrap = src.replace("llvm", "outer::mason::llvm");
    assert_rewrite_equals_edit(
        "all_refs_wrap",
        src,
        &edited_wrap,
        &[("llvm", &["outer", "mason", "llvm"])],
        Arch::X86_64,
        false,
    );

    // Unqualified reference to a nested root reached through `using namespace`.
    assert_rewrite_equals_edit(
        "nested_root_via_using_directive",
        "namespace a { namespace b { int x = 1; } }
         using namespace a;
         int v1 = b::x;
         int v2 = a::b::x;
         int v3 = ::a::b::x;",
        "namespace a { namespace wrap::b { int x = 1; } }
         using namespace a;
         int v1 = wrap::b::x;
         int v2 = a::wrap::b::x;
         int v3 = ::a::wrap::b::x;",
        &[("a::b", &["a", "wrap", "b"])],
        Arch::X86_64,
        false,
    );
}

/// C++26 `[expr.reflect]/1`, `/5`, `[basic.splice]`: `^^old`, `^^::old`,
/// `^^old::x`, `[:^^old:]::x`, `using namespace [:^^old:];`, alias `^^L`
/// preserved, and nested root `^^a::b`.
#[test]
fn references_cpp26_reflection_and_splices() {
    let src = "\
namespace llvm {
  constexpr int f(int n) { return n + 1; }
  constexpr int x = 42;
  namespace yaml { constexpr int y = 7; }
}
namespace L = llvm;
constexpr auto r1 = ^^llvm;
constexpr auto r2 = ^^::llvm;
constexpr auto r3 = ^^llvm::x;
constexpr auto r4 = ^^L;
static_assert([:^^llvm:]::f(2) == 3);
static_assert([:^^::llvm:]::x == 42);
static_assert([:r1:]::x == 42);
static_assert([:r4:]::x == 42);
namespace spliced_use {
  using namespace [:^^llvm:];
  constexpr int z = x;
}
";
    let edited_rename = src.replace("llvm", "mason");
    assert_rewrite_equals_edit(
        "reflection_pure_rename",
        src,
        &edited_rename,
        &[("llvm", &["mason"])],
        Arch::X86_64,
        true,
    );

    let edited_wrap = src.replace("llvm", "outer::llvm");
    assert_rewrite_equals_edit(
        "reflection_wrap",
        src,
        &edited_wrap,
        &[("llvm", &["outer", "llvm"])],
        Arch::X86_64,
        true,
    );

    // Nested root reflected directly as `^^llvm::yaml` and spliced.
    let nested_src = "\
namespace llvm::yaml { constexpr int y = 7; }
constexpr auto ry = ^^llvm::yaml;
static_assert([:^^llvm::yaml:]::y == 7);
static_assert([:ry:]::y == 7);
";
    let nested_edited = "\
namespace llvm::mason::yaml { constexpr int y = 7; }
constexpr auto ry = ^^llvm::mason::yaml;
static_assert([:^^llvm::mason::yaml:]::y == 7);
static_assert([:ry:]::y == 7);
";
    assert_rewrite_equals_edit(
        "reflection_nested_root_wrap",
        nested_src,
        nested_edited,
        &[("llvm::yaml", &["llvm", "mason", "yaml"])],
        Arch::X86_64,
        true,
    );

    // Reflection NTTP (`decltype(^^int) R`) materialized inside a template
    // instantiation (`g<r>()`, `g<^^llvm>()`, `h<^^llvm>()`) produces a
    // synthetic `CXXReflectExpr` with no written `^^ns` token of its own.
    let nttp_src = "\
namespace llvm { constexpr int v = 1; }
constexpr auto r = ^^llvm;
template <decltype(^^int) R> constexpr int g() { return [:R:]::v; }
template <decltype(^^int) R> constexpr auto h() { return R; }
constexpr int z1 = g<r>();
constexpr int z2 = g<^^llvm>();
constexpr auto r2 = h<^^llvm>();
static_assert(z1 == 1 && z2 == 1 && [:r2:]::v == 1);
";
    let nttp_rename = nttp_src.replace("llvm", "mason");
    assert_rewrite_equals_edit(
        "reflection_nttp_pure_rename",
        nttp_src,
        &nttp_rename,
        &[("llvm", &["mason"])],
        Arch::X86_64,
        true,
    );
    let nttp_wrap = nttp_src.replace("llvm", "outer::llvm");
    assert_rewrite_equals_edit(
        "reflection_nttp_wrap",
        nttp_src,
        &nttp_wrap,
        &[("llvm", &["outer", "llvm"])],
        Arch::X86_64,
        true,
    );
}

/// The entries of the `^^` operands (spec/ast.md §18.4.1, WP-5560) and the
/// search of the written `^^` expressions name the same tokens, and
/// `rename_rewrites` reads both: a site that one of them missed would
/// show here.
#[test]
fn reflection_operand_entries_and_the_expression_search_agree() {
    let src = "\
namespace llvm { constexpr int x = 42; namespace yaml { constexpr int y = 7; } }
namespace L = llvm;
constexpr auto r1 = ^^llvm; constexpr auto r2 = ^^::llvm; constexpr auto r3 = ^^llvm::x;
constexpr auto r4 = ^^L; constexpr auto r5 = ^^llvm::yaml; constexpr auto r6 = ^^ :: llvm :: yaml;
static_assert([:^^llvm:]::x == 42 && [:^^llvm::yaml:]::y == 7);
namespace spliced_use { using namespace [:^^llvm:]; constexpr int z = x; }
template <decltype(^^int) R> constexpr int g() { return [:R:]::x; }
template <class T> constexpr auto h() { return ^^llvm; }
constexpr int z1 = g<r1>() + g<^^llvm>(); constexpr auto z2 = h<int>();
";
    for (root, count) in [("llvm", 6), ("llvm::yaml", 3)] {
        let mut u = run_parse(src, Arch::X86_64, true, false, None);
        assert!(u.errors.is_empty(), "{:?}", u.errors);
        let ns = find_ns(&u.ast, &u.i, root);
        let entries: HashSet<Loc> = u
            .ast
            .written_refs
            .reflect_operands()
            .iter()
            .map(|&id| u.ast.written_refs.get(id))
            .filter(|r| r.entity.is_some_and(|d| u.ast.first(d) == ns))
            .map(|r| r.range.lo)
            .collect();
        let path: Vec<Symbol> = root.split("::").chain(["w"]).map(|s| u.i.intern(s)).collect();
        let renames = [(ns, path.as_slice())];
        let cf = NsCounterfactual { rename_ns: &renames, ..Default::default() };
        // Without a written reference only the openings and the search are
        // left.
        u.ast.written_refs = kiln_ast::written_refs::WrittenRefs::default();
        u.ast.written_refs.set_on(true);
        let openings: HashSet<Loc> = u.ast.decl_extents.iter().map(|(_, e)| e.name.lo).collect();
        let searched: HashSet<Loc> = rename_rewrites(&u.ast, &u.sm, &cf)
            .expect(root)
            .iter()
            .map(|(at, _)| at)
            .filter(|at| !openings.contains(at))
            .collect();
        assert_eq!(entries, searched, "{root}");
        assert_eq!(entries.len(), count, "{root}");
    }
}

#[test]
fn directive_scanner_comments_and_non_raw_string_prefixes() {
    // Multi-line block comment containing a line starting with `#` must not
    // cause a following reference on the closing line to be refused as a
    // directive.
    let comment_src = "namespace llvm { int v = 1; }\n/* c\n#x */ int a = llvm::v;\n";
    let comment_edited = "namespace mason { int v = 1; }\n/* c\n#x */ int a = mason::v;\n";
    assert_rewrite_equals_edit(
        "block_comment_hash_line",
        comment_src,
        comment_edited,
        &[("llvm", &["mason"])],
        Arch::X86_64,
        false,
    );

    // `$`, non-ASCII UTF-8, and UCN identifiers ending in `R` before `"(` must
    // not be misparsed as raw strings that hide a following `#pragma` directive.
    for (label, ident) in
        [("dollar_ident_R", "a$R"), ("utf8_ident_R", "\u{00e9}R"), ("ucn_ident_R", "\\u00e9R")]
    {
        let src = format!(
            "namespace llvm {{ constexpr int tag = 8; }}\n\
             #define {ident}\n\
             const char *k = {ident}\"(\";\n\
             #pragma clang attribute push(__attribute__((annotate(\"k\", llvm::tag))), apply_to = function)\n\
             void tagged_fn();\n\
             #pragma clang attribute pop\n\
             const char *z = \")\";\n"
        );
        let u = parse(&src);
        let target = [u.sym("mason")];
        let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &target)], ..Default::default() };
        assert!(
            matches!(
                rename_rewrites(&u.ast, &u.sm, &cf),
                Err(NsViewError::MacroOperatorOrDirective(_))
            ),
            "{label}: expected MacroOperatorOrDirective refusal"
        );
    }

    // Unicode whitespace (NBSP U+00A0, ideographic space U+3000) before `#pragma`
    // or before a raw string containing `/*` must agree with `kiln_lex` and refuse.
    for (label, src) in [
        (
            "nbsp_line_start",
            "namespace llvm { constexpr int tag = 8; }\n\
             \u{00a0}#pragma clang attribute push(__attribute__((annotate(\"k\", llvm::tag))), apply_to = function)\n\
             void tagged_fn();\n\
             #pragma clang attribute pop\n",
        ),
        (
            "ideographic_space_line_start",
            "namespace llvm { constexpr int tag = 8; }\n\
             \u{3000}#pragma clang attribute push(__attribute__((annotate(\"k\", llvm::tag))), apply_to = function)\n\
             void tagged_fn();\n\
             #pragma clang attribute pop\n",
        ),
        (
            "nbsp_before_raw_string",
            "namespace llvm { constexpr int tag = 8; }\n\
             const char *k =\u{00a0}R\"(a\"/*)\";\n\
             #pragma clang attribute push(__attribute__((annotate(\"k\", llvm::tag))), apply_to = function)\n\
             void tagged_fn();\n\
             #pragma clang attribute pop\n\
             /* */\n",
        ),
    ] {
        let u = parse(src);
        let target = [u.sym("mason")];
        let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &target)], ..Default::default() };
        assert!(
            matches!(
                rename_rewrites(&u.ast, &u.sm, &cf),
                Err(NsViewError::MacroOperatorOrDirective(_))
            ),
            "{label}: expected MacroOperatorOrDirective refusal"
        );
    }
}

// --- 4. Every §4.3 refusal rule ---

#[test]
fn refuses_macro_namespace_name_openings() {
    // §4.3 row 1: opening name from a macro.
    let u = parse("#define NAME llvm\nnamespace llvm {}\nnamespace NAME {}\n");
    let target = [u.sym("mason")];
    let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &target)], ..Default::default() };
    assert!(matches!(
        rename_rewrites(&u.ast, &u.sm, &cf),
        Err(NsViewError::MacroNamespaceName { at, .. }) if at.is_macro()
    ));

    // Macro `inline` keyword: pure rename succeeds, wrap refuses (needs to move `inline`).
    let inl_src = "#define INL inline\nINL namespace llvm { int x; }\nint v = llvm::x;";
    let inl_edited = "#define INL inline\nINL namespace mason { int x; }\nint v = mason::x;";
    assert_rewrite_equals_edit(
        "macro_inline_pure_rename_ok",
        inl_src,
        inl_edited,
        &[("llvm", &["mason"])],
        Arch::X86_64,
        false,
    );
    let u_inl = parse(inl_src);
    let wrap = [u_inl.sym("mason"), u_inl.sym("llvm")];
    let cf_wrap =
        NsCounterfactual { rename_ns: &[(u_inl.ns("llvm"), &wrap)], ..Default::default() };
    assert!(matches!(
        rename_rewrites(&u_inl.ast, &u_inl.sm, &cf_wrap),
        Err(NsViewError::MacroNamespaceName { at, .. }) if at.is_macro()
    ));
}

#[test]
fn refuses_shared_macro_body_token_when_other_expansion_not_in_r() {
    let cases = [
        (
            "shadowed-second-expansion",
            "#define F() llvm::x
             namespace llvm { int x = 1; }
             int a = F();
             namespace shadow {
               struct llvm { static constexpr int x = 2; };
               int b = F();
             }",
        ),
        (
            "declarator-second-expansion",
            "#define F() llvm
             namespace llvm { int x = 1; }
             int a = F()::x;
             void g() { int F() = 0; (void)llvm; }",
        ),
        (
            "directive-second-expansion",
            "#define F() llvm
             namespace llvm { int x = 1; }
             int a = F()::x;
             #if F() == 0
             int b = 2;
             #endif",
        ),
        (
            "redefined-macro-second-expansion",
            "#define F() llvm::x
             namespace llvm { int x = 1; }
             int a = F();
             namespace other { int x = 2; }
             #define llvm other
             int b = F();",
        ),
        (
            "double-substituted-arg-only-one-in-r",
            "#define MIXED(ns) ns::x + other::ns
             namespace llvm { int x = 1; }
             namespace other { int llvm = 2; }
             int a = MIXED(llvm);",
        ),
    ];

    for (label, src) in cases {
        let u = parse(src);
        let target = [u.sym("mason")];
        let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &target)], ..Default::default() };
        let res = rename_rewrites(&u.ast, &u.sm, &cf);
        assert!(
            matches!(res, Err(NsViewError::SharedMacroToken { .. })),
            "{label}: expected SharedMacroToken, got {res:?}"
        );
    }

    // Two distinct roots rewritten differently from one macro body token.
    let two_roots = parse(
        "#define M() a::v
         namespace a { int v = 1; }
         int x = M();
         namespace outer {
           namespace a { int v = 2; }
           int y = M();
         }",
    );
    let t1 = [two_roots.sym("p")];
    let t2 = [two_roots.sym("outer"), two_roots.sym("q")];
    let cf = NsCounterfactual {
        rename_ns: &[(two_roots.ns("a"), &t1), (two_roots.ns("outer::a"), &t2)],
        ..Default::default()
    };
    assert!(matches!(
        rename_rewrites(&two_roots.ast, &two_roots.sm, &cf),
        Err(NsViewError::SharedMacroToken { .. })
    ));
}

#[test]
fn allows_macro_body_when_all_expansions_in_r_and_macro_arg_pass_through() {
    let src = "\
#define USE() llvm::x
#define CALL(ns) ns::x
#define TWICE(ns) (ns::x + ns::y)
#define GET() llvm
#define ID(a) a
namespace llvm { int x = 1; int y = 2; }
namespace other { int x = 3; }
int a = USE();
int b = USE();
int c = CALL(llvm);
int d = CALL(other);
int e = TWICE(llvm);
int f = ID(GET())::x;
";
    let edited = "\
#define USE() mason::x
#define CALL(ns) ns::x
#define TWICE(ns) (ns::x + ns::y)
#define GET() mason
#define ID(a) a
namespace mason { int x = 1; int y = 2; }
namespace other { int x = 3; }
int a = USE();
int b = USE();
int c = CALL(mason);
int d = CALL(other);
int e = TWICE(mason);
int f = ID(GET())::x;
";
    assert_rewrite_equals_edit(
        "macro_positive_controls",
        src,
        edited,
        &[("llvm", &["mason"])],
        Arch::X86_64,
        false,
    );
}

#[test]
fn refuses_macro_hash_paste_and_directive_tokens() {
    let cases = [
        (
            "pasted-token-producing-root",
            "#define PASTE(a, b) a##b
             namespace llvm { int x = 1; }
             int v = PASTE(ll, vm)::x;",
        ),
        (
            "arg-also-stringized",
            "#define USE_STR(ns) int a = ns::x; const char *s = #ns;
             namespace llvm { int x = 1; }
             USE_STR(llvm)",
        ),
        (
            "arg-also-pasted",
            "#define USE_PASTE(ns) int ns##_v = ns::x;
             namespace llvm { int x = 1; }
             USE_PASTE(llvm)",
        ),
        (
            "nested-arg-stringized",
            "#define INNER(x) x::v
             #define OUTER(y) int a = INNER(y); const char *s = #y;
             namespace llvm { int v = 1; }
             OUTER(llvm)",
        ),
        (
            "variadic-va-opt-stringized",
            "#define V(...) int a = __VA_ARGS__::x; const char *s = #__VA_OPT__(__VA_ARGS__);
             namespace llvm { int x = 1; }
             V(llvm)",
        ),
        (
            "pragma-attribute-directive-token",
            "namespace llvm { constexpr int tag = 8; }
             #pragma clang attribute push(__attribute__((annotate(\"k\", llvm::tag))), apply_to = function)
             void tagged_fn();
             #pragma clang attribute pop",
        ),
    ];

    for (label, src) in cases {
        let u = parse(src);
        let target = [u.sym("mason")];
        let cf = NsCounterfactual { rename_ns: &[(u.ns("llvm"), &target)], ..Default::default() };
        let res = rename_rewrites(&u.ast, &u.sm, &cf);
        assert!(
            matches!(res, Err(NsViewError::MacroOperatorOrDirective(_))),
            "{label}: expected MacroOperatorOrDirective, got {res:?}"
        );
    }

    // Token spelled in `<built-in>` / `<command line>` predefines (`-D`).
    let i = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm
        .add_virtual("t.cpp", "namespace llvm { int x = 1; }\nint v = CLI_NS::x;\n".to_owned())
        .unwrap();
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let mut ppo = PpOptions::new(kiln_lex::Std::Cxx26);
    ppo.predefines = "#define CLI_NS llvm\n".to_owned();
    let mut pp = Preprocessor::new(&sm, &engine, &i, ppo);
    pp.enter_main_file(file);
    let opts = ParseOptions { written_refs: true, decl_extents: true, ..Default::default() };
    let (tu, _) = kiln_parse::parse_preprocessed(
        pp,
        Arc::clone(&i),
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    );
    assert!(sink.take().iter().all(|d| d.level != Level::Error));
    drop(engine);
    let llvm = find_ns(&tu.ast, &i, "llvm");
    let target = [i.intern("mason")];
    let cf = NsCounterfactual { rename_ns: &[(llvm, &target)], ..Default::default() };
    assert!(matches!(
        rename_rewrites(&tu.ast, &sm, &cf),
        Err(NsViewError::MacroOperatorOrDirective(_))
    ));
}

#[test]
fn refuses_composed_edits_std_unnamed_and_missing_tables() {
    let u = parse(
        "namespace std { int s; }
         namespace llvm { int x; }
         namespace { namespace inner { int y; } }
         namespace foo { namespace std { int ok = 1; } int z = std::ok; }",
    );
    let root = NsRef::Real(u.ast.tu);
    let llvm = u.ns("llvm");
    let std_ns = u.ns("std");
    let inner = u.ns("::inner");
    let x = u.decl("llvm", "x");
    let mason = [u.sym("mason")];
    let my_std = [u.sym("my_std")];
    let to_std = [u.sym("std")];
    let wrap_std = [u.sym("std"), u.sym("llvm")];
    let new_ns = [NewNs { parent: root, name: u.sym("added"), inline: false }];

    // Empty counterfactual -> empty rewrite set.
    assert_eq!(
        rename_rewrites(&u.ast, &u.sm, &NsCounterfactual::NONE),
        Ok(NsTokenRewrites::default())
    );

    // No-op rename (`llvm -> [llvm]`) -> empty rewrite set.
    let same = [u.sym("llvm")];
    let cf_same = NsCounterfactual { rename_ns: &[(llvm, &same)], ..Default::default() };
    assert_eq!(rename_rewrites(&u.ast, &u.sm, &cf_same), Ok(NsTokenRewrites::default()));

    // §4.3 row 5: composed with new_ns, rehome_ns, add, remove.
    for (label, cf) in [
        (
            "new_ns",
            NsCounterfactual {
                rename_ns: &[(llvm, &mason)],
                new_ns: &new_ns,
                ..Default::default()
            },
        ),
        (
            "rehome_ns",
            NsCounterfactual {
                rename_ns: &[(llvm, &mason)],
                rehome_ns: &[(u.ns("foo"), root)],
                ..Default::default()
            },
        ),
        (
            "add",
            NsCounterfactual {
                rename_ns: &[(llvm, &mason)],
                add: &[(NsRef::Real(u.ns("foo")), x)],
                ..Default::default()
            },
        ),
        (
            "remove",
            NsCounterfactual {
                rename_ns: &[(llvm, &mason)],
                remove: &[(NsRef::Real(llvm), x)],
                ..Default::default()
            },
        ),
    ] {
        assert_eq!(
            rename_rewrites(&u.ast, &u.sm, &cf),
            Err(NsViewError::RenameComposedWithEdit),
            "{label}"
        );
    }

    // §4.3 row 8: root `::std`, target `[std]`, wrap under `::std`, or root
    // inside unnamed namespace are layout errors (`InvalidRename`).
    for (label, decl, path) in [
        ("root-is-std", std_ns, my_std.as_slice()),
        ("target-is-std", llvm, to_std.as_slice()),
        ("wrap-under-std", llvm, wrap_std.as_slice()),
        ("inside-unnamed", inner, mason.as_slice()),
    ] {
        let cf = NsCounterfactual { rename_ns: &[(decl, path)], ..Default::default() };
        assert_eq!(
            rename_rewrites(&u.ast, &u.sm, &cf),
            Err(NsViewError::InvalidRename(decl)),
            "{label}: rename_rewrites"
        );
        assert_eq!(
            resolve_ns_path(&u.ast, &cf, root, path),
            Err(NsViewError::InvalidRename(decl)),
            "{label}: resolve_ns_path"
        );
    }

    // Non-top-level `foo::std` is NOT `::std` and renames cleanly.
    let bar = [u.sym("foo"), u.sym("bar")];
    let cf_foo_std =
        NsCounterfactual { rename_ns: &[(u.ns("foo::std"), &bar)], ..Default::default() };
    let rw = rename_rewrites(&u.ast, &u.sm, &cf_foo_std).expect("foo::std rename ok");
    assert_eq!(rw.len(), 2);
    assert!(rw.iter().all(|(_, a)| matches!(a, NsTokenAction::Replace { symbols, .. } if symbols.len() == 1 && symbols[0].as_ref() == "bar")));

    // Missing written_refs / decl_extents -> Unanswerable.
    let bare = parse_with("namespace llvm { int x; }", false);
    let t = [bare.sym("mason")];
    let cf_bare = NsCounterfactual { rename_ns: &[(bare.ns("llvm"), &t)], ..Default::default() };
    assert_eq!(
        rename_rewrites(&bare.ast, &bare.sm, &cf_bare),
        Err(NsViewError::Unanswerable(bare.ast.tu))
    );
}

/// §4.3 row 4: a rename root or merged destination declared in a restored PCH
/// snapshot prefix is refused (`ImportedOrPchNamespace`), while an unrelated
/// namespace in the PCH does not block renaming a consumer-only namespace.
#[test]
#[allow(clippy::too_many_lines, reason = "builds, restores, and probes a real PCH snapshot")]
fn refuses_pch_root_or_merged_destination() {
    let prefix_src = "\
namespace pch_root { int a = 1; }
namespace pch_dest { int b = 2; }
namespace pch_unrelated { int c = 3; }
";
    let consumer_src = "\
namespace pch_root { int a2 = 4; }
namespace local_src { int d = 5; }
int use_all = pch_root::a + pch_dest::b + local_src::d;
";

    let target = Target::for_arch(Arch::X86_64);
    let prefix_opts = ParseOptions { prefix: true, decl_extents: true, ..Default::default() };

    // 1. Produce PCH snapshot.
    let i_prod = Arc::new(Interner::new());
    let sm_prod = SourceManager::new();
    let f_prod = sm_prod.add_virtual("prefix.hpp", prefix_src.to_owned()).unwrap();
    let sink_prod = MemorySink::new();
    let diags_prod = DiagEngine::new(&sm_prod, &DiagOptions::default(), sink_prod.clone());
    let mut pp_prod =
        Preprocessor::new(&sm_prod, &diags_prod, &i_prod, PpOptions::new(prefix_opts.std));
    pp_prod.enter_main_file(f_prod);
    let mut prefix = parse_prefix(
        pp_prod,
        Arc::clone(&i_prod),
        &diags_prod,
        target.clone(),
        &prefix_opts,
        ConstexprLimits::default(),
    );
    assert!(prefix.ready.is_ok(), "{:?}", prefix.ready);
    assert!(sink_prod.take().iter().all(|d| d.level != Level::Error));

    prefix.pp.end_main_file().unwrap();
    let mut w = kiln_snap::Writer::new();
    w.put(&sm_prod);
    w.put(&i_prod);
    prefix.pp.snap_put(&mut w).unwrap();
    prefix.sema.snap_put(&mut w).unwrap();
    let snap_bytes = w.into_bytes();
    drop(prefix);
    drop(diags_prod);

    // 2. Restore PCH snapshot and continue with consumer source.
    let mut r = kiln_snap::Reader::new(&snap_bytes);
    let sm_cons: SourceManager = r.get().unwrap();
    let i_cons: Arc<Interner> = r.get().unwrap();
    let sink_cons = MemorySink::new();
    let diags_cons = DiagEngine::new(&sm_cons, &DiagOptions::default(), sink_cons.clone());
    let mut pp_cons =
        Preprocessor::new(&sm_cons, &diags_cons, &i_cons, PpOptions::new(prefix_opts.std));
    pp_cons.snap_restore(&mut r).unwrap();
    let consumer_opts =
        ParseOptions { written_refs: true, decl_extents: true, ..Default::default() };
    let mut sema_cons = new_sema(
        Arc::clone(&i_cons),
        &diags_cons,
        target.clone(),
        &consumer_opts,
        ConstexprLimits::default(),
    );
    sema_cons.snap_restore(&mut r).unwrap();
    r.finish().unwrap();
    let f_cons = sm_cons.add_virtual("main.cpp", consumer_src.to_owned()).unwrap();
    pp_cons.enter_main_file(f_cons);
    let (tu, _) = continue_preprocessed(sema_cons, pp_cons, &target, &consumer_opts);
    assert!(sink_cons.take().iter().all(|d| d.level != Level::Error));
    drop(diags_cons);

    // (a) Rename root declared in PCH -> ImportedOrPchNamespace.
    let pch_root = find_ns(&tu.ast, &i_cons, "pch_root");
    let fresh = [i_cons.intern("renamed_root")];
    let cf_root = NsCounterfactual { rename_ns: &[(pch_root, &fresh)], ..Default::default() };
    assert!(matches!(
        rename_rewrites(&tu.ast, &sm_cons, &cf_root),
        Err(NsViewError::ImportedOrPchNamespace(_))
    ));

    // (b) Consumer root merged into PCH destination -> ImportedOrPchNamespace.
    let local_src = find_ns(&tu.ast, &i_cons, "local_src");
    let to_pch_dest = [i_cons.intern("pch_dest")];
    let cf_dest =
        NsCounterfactual { rename_ns: &[(local_src, &to_pch_dest)], ..Default::default() };
    assert!(matches!(
        rename_rewrites(&tu.ast, &sm_cons, &cf_dest),
        Err(NsViewError::ImportedOrPchNamespace(_))
    ));

    // (c) Consumer root wrapped under PCH destination -> ImportedOrPchNamespace.
    let wrap_pch_dest = [i_cons.intern("pch_dest"), i_cons.intern("local_src")];
    let cf_wrap =
        NsCounterfactual { rename_ns: &[(local_src, &wrap_pch_dest)], ..Default::default() };
    assert!(matches!(
        rename_rewrites(&tu.ast, &sm_cons, &cf_wrap),
        Err(NsViewError::ImportedOrPchNamespace(_))
    ));

    // (d) Consumer root renamed to a fresh name (unrelated to PCH) -> Ok!
    let to_fresh = [i_cons.intern("local_renamed")];
    let cf_ok = NsCounterfactual { rename_ns: &[(local_src, &to_fresh)], ..Default::default() };
    let rw = rename_rewrites(&tu.ast, &sm_cons, &cf_ok).expect("consumer-only rename succeeds");
    assert_eq!(rw.len(), 2); // opening + `local_src::d`

    // (e) `parse_prefix` refuses to snapshot while `ns_token_rewrites` is set.
    let i_ref = Arc::new(Interner::new());
    let sm_ref = SourceManager::new();
    let f_ref = sm_ref.add_virtual("p.hpp", "namespace a { int x; }\n".to_owned()).unwrap();
    let diags_ref = DiagEngine::new(&sm_ref, &DiagOptions::default(), MemorySink::new());
    let mut pp_ref =
        Preprocessor::new(&sm_ref, &diags_ref, &i_ref, PpOptions::new(prefix_opts.std));
    pp_ref.enter_main_file(f_ref);
    let refused_opts =
        ParseOptions { prefix: true, ns_token_rewrites: Some(Arc::new(rw)), ..Default::default() };
    let refused = parse_prefix(
        pp_ref,
        Arc::clone(&i_ref),
        &diags_ref,
        target,
        &refused_opts,
        ConstexprLimits::default(),
    );
    assert!(refused.ready.is_err(), "parse_prefix must refuse when ns_token_rewrites is set");
}
