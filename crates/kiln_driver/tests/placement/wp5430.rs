//! WP-5430: an X-macro table bracketed by its includer (reduced from LLVM's
//! demangler X-macro). The table tests its leaf with `#ifndef NODE`, so
//! `NODE` is open, and each includer writes `#define NODE(...)` right before
//! `#include "nodes.def"`, whose last line is `#undef NODE`. A `-D NODE` of
//! another configuration is replaced by that `#define` before any mention, so
//! the mentions are closed without an A5 name. Each twin breaks one condition
//! of that shape and keeps the refusal.

use std::collections::BTreeSet;

use kiln_driver::{AssumedExternalMacros, AssumedPasteProducts};

use super::{
    PlacementAssumptions, PlacementHazardRule, PlacementOptions, PpRecordScope, R, before,
    placement_hazards, scratch,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

const UNIT: &str = "#include \"dem.h\"
namespace mason {
struct Later;
}
";

/// The table: `#ifndef NODE` with an `#error` default, two entries and the
/// closing `#undef`. `{region}` is extra text after the entries.
fn nodes_def(test: &str, region: &str, undef: bool) -> String {
    let undef = if undef { "#undef NODE\n" } else { "" };
    format!("{test}\nNODE(NodeArrayNode)\nNODE(DotSuffix)\n{region}{undef}")
}

const TEST: &str = "#ifndef NODE
#error Define NODE to handle nodes
#endif";

fn table() -> String {
    nodes_def(TEST, "", true)
}

/// The includer with a plain leaf: two brackets, `{early}` before the first
/// and `{late}` after the last, both inside `namespace mason`.
fn plain_header(pre: &str, early: &str, leaf: &str, late: &str) -> String {
    format!(
        "#ifndef DEM_H
#define DEM_H
{pre}namespace mason {{
{early}enum class Kind : unsigned char {{
#define NODE(X) {leaf}
#include \"nodes.def\"
}};
struct NodeArrayNode {{}};
struct DotSuffix {{}};
template <typename NodeT> struct NodeKind;
#define NODE(X) \\
  template <> struct NodeKind<X> {{ \\
    static constexpr Kind kind = Kind::X; \\
  }};
#include \"nodes.def\"
{late}struct Parser;
}}
#endif
"
    )
}

fn plain() -> String {
    plain_header("", "", "X,", "")
}

/// The includer as LLVM writes it: the enumerator leaf pastes `K##NodeKind`,
/// and the visitor and the kind trait paste `K##X`.
const PASTE_H: &str = "#ifndef DEM_H
#define DEM_H
namespace mason {
class Node {
public:
  enum Kind : unsigned char {
#define NODE(NodeKind) K##NodeKind,
#include \"nodes.def\"
  };
  Kind K;
  template <typename Fn> void visit(Fn F) const;
};
struct NodeArrayNode : Node {};
struct DotSuffix : Node {};
template <typename Fn> void Node::visit(Fn F) const {
  switch (K) {
#define NODE(X) \\
  case K##X: \\
    return F(static_cast<const X *>(this));
#include \"nodes.def\"
  }
}
template <typename NodeT> struct NodeKind;
#define NODE(X) \\
  template <> struct NodeKind<X> { \\
    static constexpr Node::Kind Kind = Node::K##X; \\
    static constexpr const char *name() { return #X; } \\
  };
#include \"nodes.def\"
struct Parser;
}
#endif
";

/// What one policy said at the cut: admitted, or the first blocking rule,
/// reason and opener (`file:line`).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Seen {
    Ok { assumptions: PlacementAssumptions, a5: AssumedExternalMacros, a7: AssumedPasteProducts },
    Refused { rule: PlacementHazardRule, reason: String, opener: String },
}

/// The reason's variant name; the chain is pinned by the opener.
fn reason_name(reason: &R) -> String {
    let debug = format!("{reason:?}");
    debug.split([' ', '{', '(']).next().unwrap_or_default().to_owned()
}

fn allow(names: &[&str]) -> PlacementOptions {
    PlacementOptions::with_a5_allowlist(names.iter().copied())
}

fn run(
    name: &str,
    unit: &str,
    files: &[(&str, &str)],
    extra: &[&str],
    opts: &PlacementOptions,
    inspect: impl Fn(&str, &Seen, &super::Unit<'_>) + Sync,
) {
    for compat in COMPATS {
        let dir = scratch::scratch(name);
        for (path, text) in files {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        std::fs::write(dir.join("unit.cpp"), unit).unwrap();
        let mut fe_opts = kiln_driver::front_end::FrontEndOptions::default();
        fe_opts.working_directory = Some(dir.clone());
        fe_opts.pp_record = true;
        fe_opts.pp_record_scope = PpRecordScope::Full;
        fe_opts.pp_record_resolve_skipped = true;
        fe_opts.decl_extents = true;
        let mut argv: Vec<String> = vec![
            "-std=c++17".into(),
            compat.into(),
            "-I".into(),
            dir.to_string_lossy().into_owned(),
            "-fsyntax-only".into(),
        ];
        argv.extend(extra.iter().map(|s| (*s).to_owned()));
        argv.push("unit.cpp".into());
        let ctx = format!("{name} {compat}");
        let res = kiln_driver::front_end::run_front_end("kiln++", &argv, fe_opts, |fe| {
            super::wp6968::front(fe);
            let main = fe.main_file.unwrap();
            let pp = fe.pp.record().unwrap();
            let u = super::Unit { ast: fe.ast, sm: fe.sm, pp, main };
            let at = u32::try_from(before(unit, "struct Later;")).unwrap();
            let report = placement_hazards(u.ast, u.sm, u.pp, u.main, at, opts);
            let seen = match &report.verdict {
                Ok(ev) => Seen::Ok {
                    assumptions: ev.assumptions,
                    a5: ev.assumed_external_macros.clone(),
                    a7: ev.assumed_paste_products.clone(),
                },
                Err(reason) => {
                    let h = report.blocking_hazards().next().expect("a blocking hazard");
                    let opener = h.chain_opener.as_ref().map_or_else(String::new, |s| {
                        let file = s.file.rsplit('/').next().unwrap_or(&s.file);
                        format!("{file}:{}", s.line)
                    });
                    Seen::Refused { rule: h.rule, reason: reason_name(reason), opener }
                }
            };
            inspect(&ctx, &seen, &u);
        })
        .unwrap();
        assert_eq!(res.errors, 0, "{ctx}: errors");
        assert_eq!(res.driver_errors, 0, "{ctx}: driver errors");
        assert!(res.value.is_some(), "{ctx}: callback did not run");
    }
}

fn seen_of(name: &str, files: &[(&str, &str)], extra: &[&str], opts: &PlacementOptions) -> Seen {
    seen_in(name, UNIT, files, extra, opts)
}

fn seen_in(
    name: &str,
    unit: &str,
    files: &[(&str, &str)],
    extra: &[&str],
    opts: &PlacementOptions,
) -> Seen {
    let out = std::sync::Mutex::new(Vec::new());
    run(name, unit, files, extra, opts, |_, seen, _| out.lock().unwrap().push(seen.clone()));
    let out = out.into_inner().unwrap();
    assert_eq!(out[0], out[1], "{name}: the compat modes disagree");
    out[0].clone()
}

fn admitted() -> Seen {
    Seen::Ok {
        assumptions: PlacementAssumptions::NONE,
        a5: AssumedExternalMacros::None,
        a7: AssumedPasteProducts::None,
    }
}

fn refused(rule: PlacementHazardRule, reason: &str, opener: &str) -> Seen {
    Seen::Refused { rule, reason: reason.to_owned(), opener: opener.to_owned() }
}

/// The plain includer and table with `more` files, under the allowlist of
/// `names`.
fn twin(
    name: &str,
    header: &str,
    def: &str,
    more: &[(&str, &str)],
    extra: &[&str],
    names: &[&str],
) -> Seen {
    let mut files = vec![("dem.h", header), ("nodes.def", def)];
    files.extend_from_slice(more);
    seen_of(name, &files, extra, &allow(names))
}

/// The `#ifndef NODE` default arm, refused when `NODE` stays open.
fn arm_refused(rule: PlacementHazardRule) -> Seen {
    refused(rule, "ConditionalArmChangesScope", "nodes.def:1")
}

#[test]
fn wp5430_plain_table_admitted_under_allowlist() {
    let (h, t) = (plain(), table());
    assert_eq!(twin("wp5430-plain", &h, &t, &[], &[], &[]), admitted());
    let off = seen_of(
        "wp5430-plain-off",
        &[("dem.h", &h), ("nodes.def", &t)],
        &[],
        &PlacementOptions::default(),
    );
    assert_eq!(off, admitted());
}

/// The table as the demangler writes it: the leaves paste `K##X`, which
/// needs A7, and nothing needs an A5 name.
#[test]
fn wp5430_paste_table_admitted_with_a7() {
    let files = [("dem.h", PASTE_H), ("nodes.def", &table())];
    assert_eq!(
        seen_of("wp5430-paste", &files, &[], &allow(&[])),
        refused(PlacementHazardRule::R2UnstableMacro, "UnknownText", "nodes.def:4"),
    );
    let products: BTreeSet<String> =
        ["KDotSuffix", "KNodeArrayNode"].into_iter().map(str::to_owned).collect();
    assert_eq!(
        seen_of("wp5430-paste-a7", &files, &[], &allow(&[]).with_a7_discover_all()),
        Seen::Ok {
            assumptions: PlacementAssumptions::A7_PASTE_PRODUCTS,
            a5: AssumedExternalMacros::None,
            a7: AssumedPasteProducts::Known(products),
        },
    );
}

/// T1: a `-D NODE` that changes a mention outside every bracket.
#[test]
fn wp5430_t1_cmdline_definition_reaches_outside_mention() {
    let h = plain_header("", "int NODE(First);\n", "X,", "");
    assert_eq!(
        twin("wp5430-t1", &h, &table(), &[], &["-DNODE(x)=x##_cmd"], &[]),
        arm_refused(PlacementHazardRule::R2UnstableMacro),
    );
}

/// T2: a mention before the first bracket.
#[test]
fn wp5430_t2_mention_before_definition() {
    let h = plain_header("", "int First = 0;\nint NODE(First);\n", "X,", "");
    assert_eq!(
        twin("wp5430-t2", &h, &table(), &[], &[], &[]),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// T3: a mention after the last `#undef`.
#[test]
fn wp5430_t3_mention_after_undef() {
    let h = plain_header("", "", "X,", "int Last = 0;\nint NODE(Last);\n");
    assert_eq!(
        twin("wp5430-t3", &h, &table(), &[], &[], &[]),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// T4: the table's default arm defines a scope-changing `NODE`, and a third
/// inclusion outside any bracket runs it.
#[test]
fn wp5430_t4_live_default_arm() {
    let h = plain_header("", "", "X,", "#include \"nodes.def\"\n}\nnamespace mason {\n");
    let t = nodes_def("#ifndef NODE\n#define NODE(x) } namespace q {\n#endif", "", true);
    assert_eq!(
        twin("wp5430-t4", &h, &t, &[], &[], &[]),
        arm_refused(PlacementHazardRule::R2UnstableMacro),
    );
}

/// T5: a paste product another configuration defines as a scope change.
#[test]
fn wp5430_t5_paste_product_defined_elsewhere() {
    let h = PASTE_H.replacen(
        "namespace mason {",
        "#ifdef ALT\n#define KDotSuffix } namespace other {\n#endif\nnamespace mason {",
        1,
    );
    assert_eq!(
        seen_of(
            "wp5430-t5",
            &[("dem.h", &h), ("nodes.def", &table())],
            &[],
            &allow(&["ALT"]).with_a7_discover_all(),
        ),
        refused(PlacementHazardRule::R2UnstableMacro, "UnknownText", "nodes.def:5"),
    );
}

/// T6: the table includes another table that mentions `NODE`.
#[test]
fn wp5430_t6_nested_table() {
    let h = plain_header("", "struct Sub {};\n", "X,", "");
    let t = nodes_def(TEST, "#include \"sub.def\"\n", true);
    assert_eq!(
        twin("wp5430-t6", &h, &t, &[("sub.def", "NODE(Sub)\n")], &[], &[]),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// T6 without a mention: any `#include` inside the bracket breaks it.
#[test]
fn wp5430_t6_include_inside_bracket() {
    let t = nodes_def(TEST, "#include \"empty.h\"\n", true);
    assert_eq!(
        twin("wp5430-t6-empty", &plain(), &t, &[("empty.h", "\n")], &[], &[]),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// T7: a `-D` of a name the leaf's body uses.
#[test]
fn wp5430_t7_cmdline_name_in_leaf_body() {
    let h = plain_header("", "", "X SEP", "");
    assert_eq!(
        twin("wp5430-t7", &h, &table(), &[], &["-DSEP=,"], &[]),
        refused(PlacementHazardRule::A5ExternalMacro, "UnknownText", "nodes.def:4"),
    );
}

/// A macro body naming `NODE` expands it outside every bracket.
#[test]
fn wp5430_wrapper_macro_mentions_node() {
    let h = plain_header(
        "#define USE_NODE(x) NODE(x)\n",
        "int First = 0;\nint USE_NODE(First);\n",
        "X,",
        "",
    );
    assert_eq!(
        twin("wp5430-wrapper", &h, &table(), &[], &[], &[]),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// A header this run skipped mentions `NODE`.
#[test]
fn wp5430_skipped_header_mentions_node() {
    let h = plain_header("", "#ifdef ALT\n#include \"alt.h\"\n#endif\n", "X,", "");
    assert_eq!(
        twin("wp5430-skipped", &h, &table(), &[("alt.h", "int NODE(Alt);\n")], &[], &["ALT"]),
        refused(PlacementHazardRule::A5ExternalMacro, "ConditionalArmChangesScope", "dem.h:4"),
    );
}

/// A `#define NODE` that no `#include` follows.
#[test]
fn wp5430_define_without_include() {
    let h = plain_header("", "", "X,", "#define NODE(x) x\n");
    assert_eq!(
        twin("wp5430-stray", &h, &table(), &[], &[], &[]),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// The table is named by a macro, which another configuration can change.
#[test]
fn wp5430_macro_named_include() {
    let h = plain_header("#define NODES_FILE \"nodes.def\"\n", "", "X,", "").replacen(
        "#include \"nodes.def\"",
        "#include NODES_FILE",
        1,
    );
    assert_eq!(
        twin("wp5430-named", &h, &table(), &[], &[], &[]),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// Another conditional inside the bracket.
#[test]
fn wp5430_other_conditional_inside_bracket() {
    let t = nodes_def(TEST, "#if 1\n#endif\n", true);
    assert_eq!(
        twin("wp5430-cond", &plain(), &t, &[], &[], &[]),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// The `#ifndef NODE` chain has an `#else` that holds the table.
#[test]
fn wp5430_ifndef_with_else() {
    let t = "#ifndef NODE\n#error Define NODE\n#else\nNODE(NodeArrayNode)\nNODE(DotSuffix)\n#undef NODE\n#endif\n";
    assert_eq!(
        twin("wp5430-else", &plain(), t, &[], &[], &[]),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// The test is `#if !defined(NODE)`, not `#ifndef NODE`.
#[test]
fn wp5430_test_not_plain_ifndef() {
    let t = nodes_def("#if !defined(NODE)\n#error Define NODE\n#endif", "", true);
    assert_eq!(
        twin("wp5430-if", &plain(), &t, &[], &[], &[]),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// A non-inert directive inside the bracket.
#[test]
fn wp5430_non_inert_directive_inside_bracket() {
    let t = nodes_def(TEST, "#ident \"x\"\n", true);
    assert_eq!(
        twin("wp5430-ident", &plain(), &t, &[], &[], &[]),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// A bracket the table never closes.
#[test]
fn wp5430_bracket_never_closed() {
    let h = plain_header("", "", "X,", "#define NODE(X) int X;\n#include \"open.def\"\n");
    assert_eq!(
        twin("wp5430-open", &h, &table(), &[("open.def", "NODE(OpenLast)\n")], &[], &[]),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// An `#undef NODE` outside every bracket.
#[test]
fn wp5430_undef_outside_bracket() {
    let h = plain_header("", "", "X,", "#undef NODE\n");
    assert_eq!(
        twin("wp5430-undef", &h, &table(), &[], &[], &[]),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// A test of `NODE` outside every bracket picks the separator the leaf
/// uses: a `-D NODE` turns the enumerator commas into `;`.
#[test]
fn wp5430_test_outside_bracket_selects_body() {
    let h =
        plain_header("", "#ifdef NODE\n#define SEP ;\n#else\n#define SEP ,\n#endif\n", "X SEP", "");
    assert_eq!(
        twin("wp5430-sep", &h, &table(), &[], &[], &[]),
        refused(PlacementHazardRule::A5ExternalMacro, "ConditionalArmChangesScope", "dem.h:4"),
    );
}

/// A test of `NODE` outside every bracket whose arm a `-D NODE` makes live.
#[test]
fn wp5430_test_outside_bracket() {
    let h = plain_header("", "#ifdef NODE\nint node_defined;\n#endif\n", "X,", "");
    assert_eq!(
        twin("wp5430-test", &h, &table(), &[], &[], &[]),
        refused(PlacementHazardRule::A5ExternalMacro, "ConditionalArmChangesScope", "dem.h:4"),
    );
}

/// The includer wraps a bracket in its own `#ifndef NODE`.
#[test]
fn wp5430_bracket_under_outside_test() {
    let h = plain().replacen(
        "#define NODE(X) X,\n#include \"nodes.def\"\n",
        "#ifndef NODE\n#define NODE(X) X,\n#include \"nodes.def\"\n#endif\n",
        1,
    );
    assert_eq!(
        twin("wp5430-wrapped", &h, &table(), &[], &[], &[]),
        refused(PlacementHazardRule::A5ExternalMacro, "ConditionalArmChangesScope", "dem.h:5"),
    );
}

/// A table that never tests `NODE` keeps its old verdict: the rule is for
/// open names only, and this one needs the head-neutral R2 assumption.
#[test]
fn wp5430_untested_table_unchanged() {
    assert_eq!(
        twin("wp5430-untested", &plain(), &nodes_def("", "", true), &[], &[], &[]),
        Seen::Ok {
            assumptions: PlacementAssumptions::R2_HEAD_NEUTRAL_MACRO,
            a5: AssumedExternalMacros::None,
            a7: AssumedPasteProducts::None,
        },
    );
}

/// A bare `push_macro` makes every name unstable, brackets included.
#[test]
fn wp5430_all_unstable() {
    let h = plain_header("", "int push_macro;\n", "X,", "");
    assert_eq!(
        twin("wp5430-unstable", &h, &table(), &[], &[], &[]),
        arm_refused(PlacementHazardRule::R2UnstableMacro),
    );
}

/// The table is entered by `#import`, not `#include`.
#[test]
fn wp5430_import_not_include() {
    let h = plain().replacen("#include \"nodes.def\"", "#import \"nodes.def\"", 1).replacen(
        "#include \"nodes.def\"",
        "#include \"nodes2.def\"",
        1,
    );
    let t = table();
    assert_eq!(
        twin("wp5430-import", &h, &t, &[("nodes2.def", &t)], &[], &[]),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// A platform header defines and uses `NODE`.
#[test]
fn wp5430_platform_definition() {
    let h = plain_header("#include <plat.h>\n", "", "X,", "");
    assert_eq!(
        twin(
            "wp5430-platform",
            &h,
            &table(),
            &[("sys/plat.h", "#define NODE(x) x\nint NODE(Sys);\n")],
            &["-isystem", "sys"],
            &[],
        ),
        arm_refused(PlacementHazardRule::A5ExternalMacro),
    );
}

/// The default arm of the table defines `NODE`: it is dead in every `C'`
/// that reaches it through a bracket, so the table is still admitted.
#[test]
fn wp5430_default_define_in_dead_arm_admitted() {
    let t = nodes_def("#ifndef NODE\n#define NODE(x)\n#endif", "", true);
    assert_eq!(twin("wp5430-default", &plain(), &t, &[], &[], &[]), admitted());
}

/// A scope-changing default `#define NODE` with only bracketed includes
/// keeps its refusal.
#[test]
fn wp5430_scope_changing_default_define_refused() {
    let t = nodes_def("#ifndef NODE\n#define NODE(x) } namespace q {\n#endif", "", true);
    assert_eq!(
        twin("wp5430-default-scope", &plain(), &t, &[], &[], &[]),
        arm_refused(PlacementHazardRule::R2UnstableMacro),
    );
}

const OPERAND_TABLE: &str = "#ifndef NODE
#error Define NODE
#endif
NODE(A)
NODE(B)
#undef NODE
";

const OPERAND_UNIT: &str = "namespace mason {
#include NODE(x)
enum class Kind {
#define NODE(X) X,
#include \"nodes.def\"
};
struct Later;
}
";

/// A computed `#include` names `NODE` before the first bracket: a `-D NODE`
/// picks the header (`-DNODE(x)="evil.h"` puts the cut in `::other` with
/// clang and GCC), so `NODE` stays open.
#[test]
fn wp5430_include_operand_names_node() {
    let files = [
        ("nodes.def", OPERAND_TABLE),
        ("inc.h", "struct Inc;\n"),
        ("evil.h", "} namespace other {\n"),
    ];
    for opts in [PlacementOptions::default(), allow(&[]), allow(&[]).with_a7_discover_all()] {
        assert_eq!(
            seen_in("wp5430-operand", OPERAND_UNIT, &files, &["-DNODE(x)=\"inc.h\""], &opts),
            refused(
                PlacementHazardRule::R1InactiveBranch,
                "ConditionalArmChangesScope",
                "nodes.def:1"
            ),
        );
    }
}

/// A header this run skipped names `NODE` in an `#include` operand. Before
/// the cut, the skipped computed include refuses by itself.
#[test]
fn wp5430_skipped_header_include_operand() {
    let h = plain_header("", "#ifdef ALT\n#include \"alt.h\"\n#endif\n", "X,", "");
    assert_eq!(
        twin(
            "wp5430-skipped-operand",
            &h,
            &table(),
            &[("alt.h", "#include NODE(x)\n")],
            &[],
            &["ALT"],
        ),
        refused(PlacementHazardRule::R1SkippedInclude, "ConditionalArmChangesScope", "dem.h:4"),
    );
}

/// A header this run skipped after the cut names `NODE` in an `#include`
/// operand: the skipped include is no hazard there, and `NODE` still stays
/// open (WP-5314 item 2).
#[test]
fn wp5430_skipped_header_include_operand_after_cut() {
    let unit = "#include \"dem.h\"
namespace mason {
struct Later;
}
#ifdef ALT
#include \"alt.h\"
#endif
";
    let files =
        [("dem.h", plain()), ("nodes.def", table()), ("alt.h", "#include NODE(x)\n".to_owned())];
    let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (*a, b.as_str())).collect();
    assert_eq!(
        seen_in("wp5430-skipped-operand-late", unit, &files, &[], &allow(&["ALT"])),
        arm_refused(PlacementHazardRule::R2UnstableMacro),
    );
}
