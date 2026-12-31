//! WP-5434: A7 receipts for pastes inside nested macro expansions (reduced
//! from real code, the gtest `TEST` -> `GTEST_TEST_` ->
//! `GTEST_TEST_CLASS_NAME_` chain). The outer macro forwards its parameter to
//! an inner macro that pastes it. The products depend on the arguments of
//! each call of the outer macro, so A7 evaluates the whole chain there. A
//! forwarded argument is macro-replaced before it reaches the paste
//! (`[cpp.subst]`), so the identifier written at the call joins the receipt
//! with the product. Each refusing twin breaks one condition and pins the
//! reason `paste_closure` gives. The controls pin answers that did not
//! change.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use kiln_driver::{
    AssumedExternalMacros, AssumedPasteProducts, PasteClosure, PasteProduct, PasteProductClass,
    PasteSiteKind, PasteUnclosed, paste_closure,
};

use super::{
    PlacementAssumptions, PlacementHazardRule, PlacementOptions, PpRecordScope, R, before,
    placement_hazards, scratch,
};

const COMPATS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

/// What one policy said at the cut: admitted with its receipts, or the first
/// blocking rule, reason and raising site (`file:line@lo-hi`).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Seen {
    Ok { assumptions: PlacementAssumptions, a5: AssumedExternalMacros, a7: AssumedPasteProducts },
    Refused { rule: PlacementHazardRule, reason: String, site: String },
}

fn reason_name(reason: &R) -> String {
    let debug = format!("{reason:?}");
    debug.split([' ', '{', '(']).next().unwrap_or_default().to_owned()
}

fn site_of(s: Option<&kiln_driver::PlacementSite>) -> String {
    s.map_or_else(String::new, |s| {
        let file = s.file.rsplit('/').next().unwrap_or(&s.file);
        format!("{file}:{}@{}-{}", s.line, s.byte_range.0, s.byte_range.1)
    })
}

fn write_files(dir: &std::path::Path, unit: &str, files: &[(&str, &str)]) {
    for (path, text) in files {
        std::fs::write(dir.join(path), text).unwrap();
    }
    std::fs::write(dir.join("edit.cpp"), unit).unwrap();
}

/// The answer at the cut before `int move() {` and the `paste_closure` of
/// each name in `names`, the same in both compat modes.
fn answer(
    name: &str,
    unit: &str,
    files: &[(&str, &str)],
    opts: &PlacementOptions,
    names: &[&str],
) -> (Seen, Vec<PasteClosure>) {
    let out = std::sync::Mutex::new(Vec::new());
    for compat in COMPATS {
        let dir = scratch::scratch(name);
        write_files(&dir, unit, files);
        let mut fe_opts = kiln_driver::front_end::FrontEndOptions::default();
        fe_opts.working_directory = Some(dir.clone());
        fe_opts.pp_record = true;
        fe_opts.pp_record_scope = PpRecordScope::Full;
        fe_opts.pp_record_resolve_skipped = true;
        fe_opts.decl_extents = true;
        let argv: Vec<String> = vec![
            "-std=c++17".into(),
            compat.into(),
            "-I".into(),
            dir.to_string_lossy().into_owned(),
            "-fsyntax-only".into(),
            "edit.cpp".into(),
        ];
        let ctx = format!("{name} {compat}");
        let res = kiln_driver::front_end::run_front_end("kiln++", &argv, fe_opts, |fe| {
            super::wp6968::front(fe);
            let main = fe.main_file.unwrap();
            let pp = fe.pp.record().unwrap();
            let at = u32::try_from(before(unit, "int move() {")).unwrap();
            let report = placement_hazards(fe.ast, fe.sm, pp, main, at, opts);
            let closures: Vec<_> =
                names.iter().map(|n| paste_closure(fe.ast, fe.sm, pp, n)).collect();
            let seen = match &report.verdict {
                Ok(ev) => Seen::Ok {
                    assumptions: ev.assumptions,
                    a5: ev.assumed_external_macros.clone(),
                    a7: ev.assumed_paste_products.clone(),
                },
                Err(reason) => {
                    let h = report.blocking_hazards().next().expect("a blocking hazard");
                    Seen::Refused {
                        rule: h.rule,
                        reason: reason_name(reason),
                        site: site_of(h.raising_site.as_ref()),
                    }
                }
            };
            out.lock().unwrap().push((seen, closures));
        })
        .unwrap();
        assert_eq!(res.errors, 0, "{ctx}: errors");
        assert_eq!(res.driver_errors, 0, "{ctx}: driver errors");
        assert!(res.value.is_some(), "{ctx}: callback did not run");
    }
    let out = out.into_inner().unwrap();
    assert_eq!(out[0], out[1], "{name}: the compat modes disagree");
    out[0].clone()
}

fn seen(name: &str, unit: &str, header: &str, opts: &PlacementOptions) -> Seen {
    answer(name, unit, &[("gtest.h", header)], opts, &[]).0
}

fn closure(name: &str, unit: &str, header: &str, macro_name: &str) -> PasteClosure {
    answer(name, unit, &[("gtest.h", header)], &a57(), &[macro_name]).1.remove(0)
}

/// Identifiers that `clang++-19 -E` forms and no input file spells: the
/// paste products of the unit. `None` when clang is not installed.
fn clang_formed(name: &str, unit: &str, files: &[(&str, &str)]) -> Option<BTreeSet<String>> {
    let dir = scratch::scratch(name);
    write_files(&dir, unit, files);
    let out = std::process::Command::new("clang++-19")
        .args(["-E", "-P", "-std=c++17", "-I"])
        .arg(&dir)
        .arg(dir.join("edit.cpp"))
        .output()
        .ok()?;
    assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
    let idents = |text: &str| -> BTreeSet<String> {
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|w| w.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_'))
            .map(str::to_owned)
            .collect()
    };
    let mut written = idents(unit);
    for (_, text) in files {
        written.extend(idents(text));
    }
    Some(idents(&String::from_utf8(out.stdout).unwrap()).difference(&written).cloned().collect())
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|&n| n.to_owned()).collect()
}

fn a57() -> PlacementOptions {
    PlacementOptions::with_a5_discover_all().with_a7_discover_all()
}

fn a7_only(names: &[&str]) -> Seen {
    Seen::Ok {
        assumptions: PlacementAssumptions::A7_PASTE_PRODUCTS,
        a5: AssumedExternalMacros::None,
        a7: AssumedPasteProducts::Known(set(names)),
    }
}

fn admitted() -> Seen {
    Seen::Ok {
        assumptions: PlacementAssumptions::NONE,
        a5: AssumedExternalMacros::None,
        a7: AssumedPasteProducts::None,
    }
}

fn refused(rule: PlacementHazardRule, reason: &str, site: &str) -> Seen {
    Seen::Refused { rule, reason: reason.to_owned(), site: site.to_owned() }
}

fn unknown_text(site: &str) -> Seen {
    refused(PlacementHazardRule::R2UnstableMacro, "UnknownText", site)
}

fn plain(spelling: &str) -> PasteProduct {
    PasteProduct { spelling: spelling.to_owned(), class: PasteProductClass::Plain }
}

/// A site's outcome: its products, or why it does not close.
type Outcome = Result<Vec<PasteProduct>, PasteUnclosed>;

/// The text sites of a closure: byte range and outcome.
fn text_sites(c: &PasteClosure) -> Vec<((u32, u32), Outcome)> {
    c.sites
        .iter()
        .filter(|s| s.kind == PasteSiteKind::Text)
        .map(|s| (s.byte_range, s.outcome.clone()))
        .collect()
}

/// The first site's outcome: the explicit A7 reason of a refusing twin.
fn first_outcome(c: &PasteClosure) -> Outcome {
    c.sites.first().expect("a site").outcome.clone()
}

const EDIT_TAIL: &str = "namespace legacy { int move() { return 1; } namespace { int stay() { return 2; } int other() { return 3; } } }
int main() { return legacy::move() + legacy::stay() + legacy::other() - 6; }
";

/// `edit.cpp`: the header, `pre`, then the namespace the cut is in.
fn edit(pre: &str) -> String {
    format!("#include \"gtest.h\"\n{pre}{EDIT_TAIL}")
}

fn guard(body: &str) -> String {
    format!("#ifndef NEST_GTEST_H\n#define NEST_GTEST_H\n{body}#endif\n")
}

/// The minimal repro: the outer macro forwards its parameter to the inner
/// macro, which pastes it.
const NESTED: &str = "#define NEST_CN(s) s##_Test\n#define NEST_TEST(s) int NEST_CN(s)\n";

fn repro() -> (String, String) {
    (edit("NEST_TEST(Paste);\n"), guard(NESTED))
}

/// The gtest chain, reduced: `TEST` forwards to `TEST_`, whose class body
/// calls `CLASS_NAME_` (a multi-step paste) four times, twice followed by
/// a parameter list.
const GTEST3: &str = "namespace nest {
struct Test {
  virtual ~Test() = default;
  virtual void TestBody() = 0;
};
}
#define NEST_STRINGIFY_(x) #x
#define NEST_CLASS_NAME_(a, b) a##_##b##_Test
#define NEST_TEST_(a, b, parent) \\
  class NEST_CLASS_NAME_(a, b) : public parent { \\
   public: \\
    NEST_CLASS_NAME_(a, b)() = default; \\
    NEST_CLASS_NAME_(a, b)(const NEST_CLASS_NAME_(a, b) &) = delete; \\
    static const char *name() { return NEST_STRINGIFY_(a) \".\" #b; } \\
    void TestBody() override; \\
  }; \\
  void NEST_CLASS_NAME_(a, b)::TestBody()
#define NEST_TEST(a, b) NEST_TEST_(a, b, ::nest::Test)
";

#[test]
fn wp5434_minimal_repro_admitted_with_receipt() {
    let (unit, h) = repro();
    // Before WP-5434 every policy refused here, A7 included.
    assert_eq!(
        seen("wp5434-repro-off", &unit, &h, &PlacementOptions::off()),
        unknown_text("edit.cpp:2@19-28")
    );
    let receipt = ["Paste", "Paste_Test"];
    assert_eq!(seen("wp5434-repro", &unit, &h, &a57()), a7_only(&receipt));
    assert_eq!(
        seen("wp5434-repro-a7", &unit, &h, &PlacementOptions::off().with_a7_discover_all()),
        a7_only(&receipt)
    );
    // Replay: the written argument is part of the obligation.
    let replay = PlacementOptions::off().with_a7_allowlist(receipt);
    assert_eq!(seen("wp5434-repro-replay", &unit, &h, &replay), a7_only(&receipt));
    let product_only = PlacementOptions::off().with_a7_allowlist(["Paste_Test"]);
    assert_eq!(
        seen("wp5434-repro-short", &unit, &h, &product_only),
        unknown_text("edit.cpp:2@19-28")
    );
    let c = closure("wp5434-repro-closure", &unit, &h, "NEST_TEST");
    assert!(c.regular);
    assert_eq!(text_sites(&c), vec![((19, 35), Ok(vec![plain("Paste_Test")]))]);
    assert_eq!(c.products, Some(set(&receipt)));
    // The inner macro's own site still depends on its caller.
    let inner = closure("wp5434-repro-inner", &unit, &h, "NEST_CN");
    assert_eq!(first_outcome(&inner), Err(PasteUnclosed::ArgumentForwarded));
    assert_eq!(inner.products, None);
    if let Some(formed) = clang_formed("wp5434-repro-clang", &unit, &[("gtest.h", &h)]) {
        assert_eq!(formed, set(&["Paste_Test"]));
    }
}

/// Both macros open (`#ifndef`): A5 names the outer and the inner macro,
/// A7 the argument and the product.
#[test]
fn wp5434_open_macros_are_both_named() {
    let h = guard(
        "#ifndef NEST_CN\n#define NEST_CN(s) s##_Test\n#endif\n\
         #ifndef NEST_TEST\n#define NEST_TEST(s) int NEST_CN(s)\n#endif\n",
    );
    let unit = edit("NEST_TEST(Paste);\n");
    assert_eq!(
        seen("wp5434-open", &unit, &h, &a57()),
        Seen::Ok {
            assumptions: PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL
                .union(PlacementAssumptions::A7_PASTE_PRODUCTS),
            a5: AssumedExternalMacros::Known(set(&["NEST_CN", "NEST_TEST"])),
            a7: AssumedPasteProducts::Known(set(&["Paste", "Paste_Test"])),
        }
    );
}

#[test]
fn wp5434_gtest_three_levels_with_class_body() {
    let h = guard(GTEST3);
    let unit = edit("NEST_TEST(Suite, Name) {}\n");
    assert_eq!(
        seen("wp5434-gtest-off", &unit, &h, &PlacementOptions::off()),
        unknown_text("edit.cpp:2@19-28")
    );
    let receipt = ["Name", "Suite", "Suite_Name_Test"];
    assert_eq!(seen("wp5434-gtest", &unit, &h, &a57()), a7_only(&receipt));
    let c = closure("wp5434-gtest-closure", &unit, &h, "NEST_TEST");
    assert_eq!(text_sites(&c), vec![((19, 41), Ok(vec![plain("Suite_Name_Test"); 5]))]);
    assert_eq!(c.products, Some(set(&receipt)));
    if let Some(formed) = clang_formed("wp5434-gtest-clang", &unit, &[("gtest.h", &h)]) {
        assert_eq!(formed, set(&["Suite_Name_Test"]));
    }
}

/// Three forwarding levels of one parameter.
#[test]
fn wp5434_inner_inner_paste() {
    let h = guard(
        "#define NEST_C(s) s##_Test\n#define NEST_B(s) NEST_C(s)\n#define NEST_A(s) int NEST_B(s)\n",
    );
    let unit = edit("NEST_A(Paste);\n");
    assert_eq!(seen("wp5434-deep", &unit, &h, &a57()), a7_only(&["Paste", "Paste_Test"]));
    // `NEST_B` has no text site; its one call forwards a parameter.
    let b = closure("wp5434-deep-b", &unit, &h, "NEST_B");
    assert_eq!(first_outcome(&b), Err(PasteUnclosed::ArgumentForwarded));
    assert_eq!(b.products, None);
    if let Some(formed) = clang_formed("wp5434-deep-clang", &unit, &[("gtest.h", &h)]) {
        assert_eq!(formed, set(&["Paste_Test"]));
    }
}

/// A forwarder called with a literal argument in a replacement list: the
/// literal is still macro-replaced before the inner paste.
#[test]
fn wp5434_literal_argument_in_replacement_list() {
    let h = guard(&format!("{NESTED}#define NEST_LIT NEST_TEST(Lit)\n"));
    let unit = edit("NEST_LIT;\n");
    assert_eq!(seen("wp5434-lit", &unit, &h, &a57()), a7_only(&["Lit", "Lit_Test"]));
    let c = closure("wp5434-lit-closure", &unit, &h, "NEST_TEST");
    assert_eq!(
        c.sites.iter().map(|s| (s.kind.clone(), s.outcome.clone())).collect::<Vec<_>>(),
        vec![(PasteSiteKind::Body { of: "NEST_LIT".to_owned() }, Ok(vec![plain("Lit_Test")]))]
    );
    assert_eq!(c.products, Some(set(&["Lit", "Lit_Test"])));
}

/// Nesting with a class body: refused before WP-5434 like the minimal
/// repro, now admitted by the same change.
#[test]
fn wp5434_nested_class_body() {
    let h = guard(
        "#define NEST_CN(s) s##_Test\n\
         #define NEST_TEST(s) class NEST_CN(s) { public: int v = 0; }\n",
    );
    let unit = edit("NEST_TEST(Paste);\n");
    assert_eq!(
        seen("wp5434-class-off", &unit, &h, &PlacementOptions::off()),
        unknown_text("edit.cpp:2@19-28")
    );
    assert_eq!(seen("wp5434-class", &unit, &h, &a57()), a7_only(&["Paste", "Paste_Test"]));
}

/// The inner macro is redefined between two uses. As for a direct paste,
/// a site is evaluated with every read definition, so the receipt is the
/// union; it covers what each use forms.
#[test]
fn wp5434_inner_macro_redefined_between_uses() {
    let h = guard(NESTED);
    let unit = edit(
        "NEST_TEST(First);\n#undef NEST_CN\n#define NEST_CN(s) s##_Other\nNEST_TEST(Paste);\n",
    );
    let products = ["First_Other", "First_Test", "Paste_Other", "Paste_Test"];
    assert_eq!(
        seen("wp5434-redef", &unit, &h, &a57()),
        Seen::Ok {
            assumptions: PlacementAssumptions::R2_HEAD_NEUTRAL_MACRO
                .union(PlacementAssumptions::A7_PASTE_PRODUCTS),
            a5: AssumedExternalMacros::None,
            a7: AssumedPasteProducts::Known(set(&[
                "First",
                "First_Other",
                "First_Test",
                "Paste",
                "Paste_Other",
                "Paste_Test"
            ])),
        }
    );
    if let Some(formed) = clang_formed("wp5434-redef-clang", &unit, &[("gtest.h", &h)]) {
        assert_eq!(formed, set(&["First_Test", "Paste_Other"]));
        assert!(formed.is_subset(&set(&products)));
    }
}

/// The inner macro is undefined between two uses, so the second call
/// leaves `int NEST_CN(Paste);` as text. Every read definition is still
/// used at each call: the union receipt is a sound superset of what clang
/// forms.
#[test]
fn wp5434_inner_macro_undefined_between_uses() {
    let h = guard(NESTED);
    let unit = edit("NEST_TEST(First);\n#undef NEST_CN\nstruct Paste {};\nNEST_TEST(Paste);\n");
    let receipt = set(&["First", "First_Test", "Paste", "Paste_Test"]);
    assert_eq!(
        seen("wp5434-undef", &unit, &h, &a57()),
        Seen::Ok {
            assumptions: PlacementAssumptions::R2_HEAD_NEUTRAL_MACRO
                .union(PlacementAssumptions::A7_PASTE_PRODUCTS),
            a5: AssumedExternalMacros::None,
            a7: AssumedPasteProducts::Known(receipt.clone()),
        }
    );
    if let Some(formed) = clang_formed("wp5434-undef-clang", &unit, &[("gtest.h", &h)]) {
        assert_eq!(formed, set(&["First_Test"]));
        assert!(formed.is_subset(&receipt));
    }
}

/// The forwarder is redefined between two uses to call another pasting
/// macro: both definitions are walked at each call.
#[test]
fn wp5434_forwarder_redefined_between_uses() {
    let h = guard(
        "#define NEST_CN(s) s##_Test\n#define NEST_OT(s) s##_Other\n\
         #define NEST_TEST(s) int NEST_CN(s)\n",
    );
    let unit = edit(
        "NEST_TEST(First);\n#undef NEST_TEST\n#define NEST_TEST(s) int NEST_OT(s)\nNEST_TEST(Paste);\n",
    );
    let products = ["First_Other", "First_Test", "Paste_Other", "Paste_Test"];
    assert_eq!(
        seen("wp5434-fwd-redef", &unit, &h, &a57()),
        Seen::Ok {
            assumptions: PlacementAssumptions::R2_HEAD_NEUTRAL_MACRO
                .union(PlacementAssumptions::A7_PASTE_PRODUCTS),
            a5: AssumedExternalMacros::None,
            a7: AssumedPasteProducts::Known(set(&[
                "First",
                "First_Other",
                "First_Test",
                "Paste",
                "Paste_Other",
                "Paste_Test"
            ])),
        }
    );
    if let Some(formed) = clang_formed("wp5434-fwd-redef-clang", &unit, &[("gtest.h", &h)]) {
        assert_eq!(formed, set(&["First_Test", "Paste_Other"]));
        assert!(formed.is_subset(&set(&products)));
    }
}

/// The argument is a macro another configuration can define differently
/// (`#ifndef`): the product changes with it.
#[test]
fn wp5434_argument_is_an_open_macro() {
    let h = guard(&format!("#ifndef NEST_SUITE\n#define NEST_SUITE Paste\n#endif\n{NESTED}"));
    let unit = edit("NEST_TEST(NEST_SUITE);\n");
    assert_eq!(
        seen("wp5434-argopen", &unit, &h, &a57()),
        refused(
            PlacementHazardRule::R2UnstableMacro,
            "ConditionalArmChangesScope",
            "edit.cpp:2@19-28"
        )
    );
    let c = closure("wp5434-argopen-closure", &unit, &h, "NEST_TEST");
    assert_eq!(text_sites(&c), vec![((19, 40), Err(PasteUnclosed::ArgumentIsMacro))]);
    assert_eq!(c.products, None);
}

/// The argument is a fixed macro: a nested paste of a macro-replaced
/// argument is not modelled.
#[test]
fn wp5434_argument_is_a_fixed_macro() {
    let h = guard(&format!("#define NEST_SUITE Paste\n{NESTED}"));
    let unit = edit("NEST_TEST(NEST_SUITE);\n");
    assert_eq!(seen("wp5434-argfixed", &unit, &h, &a57()), unknown_text("edit.cpp:2@19-28"));
    let c = closure("wp5434-argfixed-closure", &unit, &h, "NEST_TEST");
    assert_eq!(text_sites(&c), vec![((19, 40), Err(PasteUnclosed::ArgumentIsMacro))]);
}

/// The argument is itself a pasting call.
#[test]
fn wp5434_argument_is_a_paste_call() {
    let h = guard(NESTED);
    let unit = edit("NEST_TEST(NEST_CN(Inner));\n");
    assert_eq!(seen("wp5434-argcall", &unit, &h, &a57()), unknown_text("edit.cpp:2@19-28"));
    let c = closure("wp5434-argcall-closure", &unit, &h, "NEST_TEST");
    assert_eq!(text_sites(&c), vec![((19, 44), Err(PasteUnclosed::ArgumentIsMacro))]);
}

/// A macro in a forwarded argument that is not itself pasted still refuses:
/// its replacement could re-split the inner call's arguments.
#[test]
fn wp5434_macro_argument_in_unpasted_position() {
    let h = guard(
        "#define NEST_INT int\n#define NEST_TAG(t, n) t n##_Tag;\n\
         #define NEST_DECL(t, n) NEST_TAG(t, n)\n",
    );
    let unit = edit("NEST_DECL(NEST_INT, Value)\n");
    assert_eq!(seen("wp5434-unpasted", &unit, &h, &a57()), unknown_text("edit.cpp:2@19-28"));
    let c = closure("wp5434-unpasted-closure", &unit, &h, "NEST_DECL");
    assert_eq!(text_sites(&c), vec![((19, 45), Err(PasteUnclosed::ArgumentIsMacro))]);
    // The same chain with a plain type is admitted.
    let unit = edit("NEST_DECL(long, Value)\n");
    assert_eq!(seen("wp5434-unpasted-ok", &unit, &h, &a57()), a7_only(&["Value", "Value_Tag"]));
}

/// The forwarded argument is an identifier a conditional test forms
/// (`Pas##te`), which gives it a name-table entry; an argument no test
/// site forms is admitted.
#[test]
fn wp5434_argument_possibly_derived_by_a_test() {
    let h = guard(&format!("#define NEST_MK(x) Pas##x\n#if NEST_MK(te)\n#endif\n{NESTED}"));
    let unit = edit("NEST_TEST(Paste);\n");
    let c = closure("wp5434-derived-closure", &unit, &h, "NEST_TEST");
    assert_eq!(text_sites(&c), vec![((19, 35), Err(PasteUnclosed::ArgumentIsMacro))]);
    assert_eq!(
        seen("wp5434-derived", &unit, &h, &a57()),
        refused(
            PlacementHazardRule::R2UnstableMacro,
            "ConditionalArmChangesScope",
            "edit.cpp:2@19-28"
        )
    );
    let other = edit("NEST_TEST(Other);\n");
    assert_eq!(seen("wp5434-derived-other", &other, &h, &a57()), a7_only(&["Other", "Other_Test"]));
}

/// The forwarded argument has a definition in a skipped arm only.
#[test]
fn wp5434_argument_defined_in_skipped_arm() {
    let h = guard(&format!("#if 0\n#define Paste 1\n#endif\n{NESTED}"));
    let unit = edit("NEST_TEST(Paste);\n");
    let c = closure("wp5434-skipped-closure", &unit, &h, "NEST_TEST");
    assert_eq!(text_sites(&c), vec![((19, 35), Err(PasteUnclosed::ArgumentIsMacro))]);
    assert_eq!(
        seen("wp5434-skipped", &unit, &h, &a57()),
        refused(
            PlacementHazardRule::R2UnstableMacro,
            "ConditionalArmChangesScope",
            "edit.cpp:2@19-28"
        )
    );
}

/// The forwarded argument is reserved (`_Paste`) although the product
/// (`My_Paste`) is not: the implementation may define it.
#[test]
fn wp5434_forwarded_argument_is_reserved() {
    let h = guard("#define NEST_CN(s) My##s\n#define NEST_TEST(s) int NEST_CN(s)\n");
    let unit = edit("NEST_TEST(_Paste);\n");
    let c = closure("wp5434-reserved-closure", &unit, &h, "NEST_TEST");
    assert_eq!(text_sites(&c), vec![((19, 36), Err(PasteUnclosed::ProductReserved))]);
    assert_eq!(seen("wp5434-reserved", &unit, &h, &a57()), unknown_text("edit.cpp:2@19-28"));
    let unit = edit("NEST_TEST(Paste);\n");
    assert_eq!(seen("wp5434-reserved-ok", &unit, &h, &a57()), a7_only(&["MyPaste", "Paste"]));
}

/// The forwarder pastes its parameter into the inner call's argument.
#[test]
fn wp5434_forwarder_pastes_the_argument() {
    let h = guard("#define NEST_CN(s) s##_Test\n#define NEST_TEST(s) int NEST_CN(s##Mid)\n");
    let unit = edit("NEST_TEST(Paste);\n");
    let (seen, c) =
        answer("wp5434-pasted", &unit, &[("gtest.h", &h)], &a57(), &["NEST_TEST", "NEST_CN"]);
    assert_eq!(seen, unknown_text("edit.cpp:2@19-28"));
    // The forwarder's own paste closes; its call of the inner macro does not.
    assert_eq!(text_sites(&c[0]), vec![((19, 35), Ok(vec![plain("PasteMid")]))]);
    assert_eq!(first_outcome(&c[1]), Err(PasteUnclosed::ArgumentNotOneToken));
    assert_eq!(c[1].products, None);
}

/// One order of concatenation does not form one token (`a` `.5`), although
/// clang's left-to-right order forms the pp-number `1.a.5`.
#[test]
fn wp5434_paste_forming_an_invalid_token() {
    let h = guard(
        "#define NEST_STR_(x) #x\n#define NEST_STR(x) NEST_STR_(x)\n\
         #define NEST_CAT3(a, b, c) a##b##c\n#define NEST_FWD3(a, b, c) NEST_CAT3(a, b, c)\n",
    );
    let unit = edit("const char *s = NEST_STR(NEST_FWD3(1., a, .5));\n");
    assert_eq!(seen("wp5434-token", &unit, &h, &a57()), unknown_text("edit.cpp:2@35-43"));
    let c = closure("wp5434-token-closure", &unit, &h, "NEST_FWD3");
    assert_eq!(text_sites(&c), vec![((44, 64), Err(PasteUnclosed::ProductNotOneToken))]);
}

/// The product is a keyword (`namespace`).
#[test]
fn wp5434_product_is_a_keyword() {
    let h = guard("#define NEST_CAT(a, b) a##b\n#define NEST_KW(a, b) NEST_CAT(a, b)\n");
    let unit = edit("NEST_KW(names, pace) kw {}\n");
    assert_eq!(seen("wp5434-keyword", &unit, &h, &a57()), unknown_text("edit.cpp:2@19-26"));
    let c = closure("wp5434-keyword-closure", &unit, &h, "NEST_KW");
    assert_eq!(text_sites(&c), vec![((19, 39), Err(PasteUnclosed::ProductScopeToken))]);
}

/// The product names an entity (`legacy::move`). An A7 receipt lists the
/// formed names and does not check them against what a cut moves
/// (`spec/ast.md`, A7): a caller that moves entities matches every receipt
/// name against its moved set, since a mover cannot rewrite text formed by
/// a paste.
#[test]
fn wp5434_product_names_an_entity() {
    let h = guard("#define NEST_CN(s) s##ve\n#define NEST_CALL(s) legacy::NEST_CN(s)()\n");
    let unit = edit("namespace legacy { int move(); }\nint call() { return NEST_CALL(mo); }\n");
    assert_eq!(seen("wp5434-entity", &unit, &h, &a57()), a7_only(&["mo", "move"]));
}

/// The direct twin: a paste formed in the called macro itself closes
/// statically, so the cut is admitted with no assumption and no receipt,
/// as before WP-5434. The caller's move contract covers this case too.
#[test]
fn wp5434_direct_product_names_an_entity() {
    let h = guard("#define NEST_CALL(s) legacy::s##ve()\n");
    let unit = edit("namespace legacy { int move(); }\nint call() { return NEST_CALL(mo); }\n");
    assert_eq!(seen("wp5434-entity-direct", &unit, &h, &a57()), admitted());
}

/// A variadic forwarder is not evaluated.
#[test]
fn wp5434_variadic_forwarder() {
    let h = guard("#define NEST_CN(s) s##_Test\n#define NEST_TEST(s, ...) int NEST_CN(s)\n");
    let unit = edit("NEST_TEST(Paste);\n");
    assert_eq!(seen("wp5434-variadic", &unit, &h, &a57()), unknown_text("edit.cpp:2@19-28"));
    let c = closure("wp5434-variadic-closure", &unit, &h, "NEST_TEST");
    assert!(!c.regular);
    assert_eq!(text_sites(&c), vec![((19, 35), Err(PasteUnclosed::IrregularDefinition))]);
}

/// Mutually recursive forwarders: the walk stops at its depth bound.
#[test]
fn wp5434_recursive_forwarders() {
    let h = guard(
        "#define NEST_STR_(x) #x\n#define NEST_STR(x) NEST_STR_(x)\n\
         #define NEST_A(x) NEST_B(x)\n#define NEST_B(x) x##_y + NEST_A(x)\n",
    );
    let unit = edit("const char *s = NEST_STR(NEST_A(Z));\n");
    assert_eq!(seen("wp5434-recursive", &unit, &h, &a57()), unknown_text("edit.cpp:2@35-43"));
    let c = closure("wp5434-recursive-closure", &unit, &h, "NEST_A");
    assert_eq!(text_sites(&c), vec![((44, 53), Err(PasteUnclosed::IrregularDefinition))]);
    if let Some(formed) = clang_formed("wp5434-recursive-clang", &unit, &[("gtest.h", &h)]) {
        assert_eq!(formed, set(&["Z_y"]));
    }
}

/// A chain of forwarders is walked to 32 nested calls.
#[test]
fn wp5434_forwarding_depth_limit() {
    let chain = |levels: usize| {
        let mut h = "#define NEST_F0(s) s##_Test\n".to_owned();
        for i in 1..=levels {
            writeln!(h, "#define NEST_F{i}(s) NEST_F{}(s)", i - 1).unwrap();
        }
        (guard(&h), edit(&format!("int NEST_F{levels}(Paste);\n")))
    };
    let (h, unit) = chain(31);
    assert_eq!(seen("wp5434-depth-31", &unit, &h, &a57()), a7_only(&["Paste", "Paste_Test"]));
    let (h, unit) = chain(32);
    assert_eq!(seen("wp5434-depth-32", &unit, &h, &a57()), unknown_text("edit.cpp:2@23-31"));
    let c = closure("wp5434-depth-32-closure", &unit, &h, "NEST_F32");
    assert_eq!(text_sites(&c), vec![((23, 38), Err(PasteUnclosed::IrregularDefinition))]);
}

// Controls: the answers on the base of WP-5434.

/// A direct paste in the invoked macro: static closure, no assumption.
#[test]
fn wp5434_control_direct_paste() {
    let h = guard("#define NEST_TEST(s) int s##_Test\n");
    let unit = edit("NEST_TEST(Paste);\n");
    assert_eq!(seen("wp5434-c-direct-off", &unit, &h, &PlacementOptions::off()), admitted());
    assert_eq!(seen("wp5434-c-direct", &unit, &h, &a57()), admitted());
}

/// A direct paste behind `#ifndef`: A5 names the macro, A7 the product.
#[test]
fn wp5434_control_direct_paste_ifndef() {
    let h = guard("#ifndef NEST_TEST\n#define NEST_TEST(s) int s##_Test\n#endif\n");
    let unit = edit("NEST_TEST(Paste);\n");
    assert_eq!(
        seen("wp5434-c-ifndef", &unit, &h, &a57()),
        Seen::Ok {
            assumptions: PlacementAssumptions::A5_EXTERNAL_DEFS_NEUTRAL
                .union(PlacementAssumptions::A7_PASTE_PRODUCTS),
            a5: AssumedExternalMacros::Known(set(&["NEST_TEST"])),
            a7: AssumedPasteProducts::Known(set(&["Paste_Test"])),
        }
    );
    assert_eq!(
        seen("wp5434-c-ifndef-off", &unit, &h, &PlacementOptions::off()),
        refused(
            PlacementHazardRule::R2UnstableMacro,
            "ConditionalArmChangesScope",
            "edit.cpp:2@19-28"
        )
    );
}

/// Nesting without a paste.
#[test]
fn wp5434_control_nesting_without_paste() {
    let h = guard("#define NEST_CN(s) s\n#define NEST_TEST(s) int NEST_CN(s)\n");
    let unit = edit("NEST_TEST(Paste);\n");
    assert_eq!(seen("wp5434-c-nopaste-off", &unit, &h, &PlacementOptions::off()), admitted());
    assert_eq!(seen("wp5434-c-nopaste", &unit, &h, &a57()), admitted());
}

/// `K##NodeKind` in an X-macro table bracketed by its includer (the
/// WP-5430 shape).
#[test]
fn wp5434_control_xmacro_paste() {
    let h = guard("enum Kind {\n#define NODE(NodeKind) K##NodeKind,\n#include \"nodes.def\"\n};\n");
    let def = "#ifndef NODE\n#error Define NODE\n#endif\nNODE(First)\nNODE(Second)\n#undef NODE\n";
    let unit = edit("");
    let files = [("gtest.h", h.as_str()), ("nodes.def", def)];
    for (label, opts) in [("off", PlacementOptions::off()), ("a57", a57())] {
        let (seen, _) = answer(&format!("wp5434-c-xmacro-{label}"), &unit, &files, &opts, &[]);
        assert_eq!(seen, admitted(), "{label}");
    }
    let (_, c) = answer("wp5434-c-xmacro-closure", &unit, &files, &a57(), &["NODE"]);
    assert_eq!(c[0].products, Some(set(&["KFirst", "KSecond"])));
}
