//! WP-6895: the outcome entry (`kiln_driver::outcome`, spec/driver.md
//! "Outcome entry"): what makes a whole unit unknown, which options two
//! outcomes must share, the byte form, the plain data of a row, and the
//! first difference of two rows.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::expr::ExprKind;
use kiln_ast::stmt::StmtKind;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, UnitEnd, run_front_end};
use kiln_driver::outcome::{
    Comparison, EditSide, EntityInfo, NoRowStream, NodeInfo, NodeKind, OrderEventKind,
    OrderSequence, OrderStep, OutcomeBytesError, OutcomeMap, RowKind, RowState, RowStream,
    RowVerdict, StreamNode, Uncovered, UnitOutcome, UnitVerdict, UnknownReason, compare,
    first_difference, first_order_difference, order_sequence, row_stream, unit_outcome,
    walker_config_of,
};
use kiln_driver::{DeclIdentityMove, NamespaceRename, UnkeyableReason};
use kiln_sema::outcome::unit_type_steps;
use kiln_source::Overlay;

const _: () = {
    const fn leaves_the_run<T: Send + Sync + 'static>() {}
    leaves_the_run::<UnitOutcome>();
    leaves_the_run::<RowStream>();
    leaves_the_run::<OrderSequence>();
};

/// A fresh temporary directory, removed when dropped.
struct Scratch(scratch::ScratchDir);

impl Scratch {
    fn new(name: &str) -> Self {
        Self(scratch::scratch(name))
    }

    fn write(&self, name: &str, text: &str) -> String {
        let p = self.0.join(name);
        std::fs::write(&p, text).unwrap();
        p.to_str().unwrap().to_owned()
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

/// Runs `f` on the unit of a command line.
fn on<R: Send>(
    line: &[&str],
    options: FrontEndOptions,
    f: impl FnOnce(&FrontEnd<'_, '_>) -> R + Send,
) -> R {
    let line: Vec<String> = ["-fsyntax-only"].iter().chain(line).map(|&s| s.to_owned()).collect();
    let report = run_front_end("kiln++", &line, options, f).unwrap();
    report.value.unwrap_or_else(|| panic!("no unit: {:?}", report.first_error))
}

/// The outcome of a command line under the identity map.
fn outcome(line: &[&str]) -> UnitOutcome {
    on(line, FrontEndOptions::default(), |fe| unit_outcome(fe, OutcomeMap::Identity))
}

/// The outcome of a text as `a.cpp` in C++20, with more command line.
fn of_text(s: &Scratch, text: &str, args: &[&str]) -> UnitOutcome {
    let main = s.write("a.cpp", text);
    outcome(&[&["-std=c++20"], args, &[&main]].concat())
}

const OLD_TO_APP: NamespaceRename<'static> = NamespaceRename { from: &["old"], to: &["app"] };

/// No declaration matches these pragmas. Only the recorded targets can
/// distinguish the two spellings of the alias and its target.
#[test]
fn recorded_weak_pragma_checks_each_name_under_the_map() {
    let s = Scratch::new("recorded-weak");
    for (names, hit) in [
        ("_ZN3old1fEv", true),
        ("_ZN3old1fEv = missing", true),
        ("alias_name = _ZN3app1fEv", true),
        ("alias_name = _ZN5other1fEv", false),
    ] {
        let path =
            s.write("weak.cpp", &format!("namespace old {{ int f(); }}\n#pragma weak {names}\n"));
        on(&["-std=c++20", "-fkiln-decl-extents", &path], FrontEndOptions::default(), |fe| {
            assert_eq!(fe.ordered_pragmas.len(), 1);
            let mapped = unit_outcome(fe, OutcomeMap::Namespace(OLD_TO_APP));
            assert_eq!(
                mapped.unit.unknown(),
                hit.then_some(UnknownReason::SymbolNameString),
                "{names}"
            );
            assert_eq!(unit_outcome(fe, OutcomeMap::Identity).unit.unknown(), None);
        });
    }
}

/// The unit is unknown for `reason`, has no row, and is unknown against
/// itself.
#[track_caller]
fn is_unknown(o: &UnitOutcome, reason: UnknownReason) {
    assert_eq!(o.unknown, Some(reason));
    assert!(o.rows.is_empty() && o.unkeyed.is_empty() && o.entities.is_empty());
    let c = compare(o, o);
    assert!(matches!(c.unit, UnitVerdict::Unknown(_)), "{:?}", c.unit);
    assert_eq!(UnitOutcome::from_bytes(&o.to_bytes()).as_ref(), Ok(o));
}

#[test]
fn a_unit_with_an_error_is_unknown() {
    let s = Scratch::new("outcome-error");
    let o = of_text(&s, "int f() { return missing; }\nint g() { return 1; }\n", &[]);
    is_unknown(&o, UnknownReason::UnitHasErrors);
}

#[test]
fn a_unit_cut_short_is_unknown() {
    let s = Scratch::new("outcome-cut-short");
    // A fatal error: an `#include` that no directory has.
    let main = s.write("a.cpp", "int f() { return 1; }\n#include \"missing.h\"\nint g();\n");
    let mut options = FrontEndOptions::default();
    options.call_on_cut_short = true;
    let o = on(&["-std=c++20", &main], options, |fe| {
        (unit_outcome(fe, OutcomeMap::Identity), row_stream(fe, OutcomeMap::Identity, 0).err())
    });
    // The fatal error is an error, which is the reason that is named.
    is_unknown(&o.0, UnknownReason::UnitHasErrors);
    assert_eq!(o.1, Some(NoRowStream::Unknown(UnknownReason::UnitHasErrors)));

    // A failed overlay loader cuts the unit short without a diagnostic.
    let header = s.write("gone.h", "");
    let main = s.write("b.cpp", "#if __has_include(\"gone.h\")\n#endif\nint f() { return 1; }\n");
    let mut overlay = Overlay::new();
    overlay
        .replace_with(Path::new(&header), Box::new(|| Err(std::io::Error::other("gone"))))
        .unwrap();
    let mut options = FrontEndOptions::default();
    options.call_on_cut_short = true;
    options.overlay = Some(Arc::new(overlay));
    let o = on(&["-std=c++20", &main], options, |fe| {
        assert!(matches!(fe.unit_end, UnitEnd::CutShort(_)), "{:?}", fe.unit_end);
        unit_outcome(fe, OutcomeMap::Identity)
    });
    is_unknown(&o, UnknownReason::UnitCutShort);
}

#[test]
fn a_unit_that_imports_a_module_is_unknown() {
    let s = Scratch::new("outcome-import");
    s.write("m.cppm", "export module m;\nexport int one() { return 1; }\n");
    let main = s.write("a.cpp", "import m;\nint f() { return one(); }\n");
    let path = format!("-fprebuilt-module-path={}", s.path("."));
    is_unknown(&outcome(&["-std=c++20", &path, &main]), UnknownReason::UnitImportsModule);
}

#[test]
fn a_c_unit_is_unknown() {
    let s = Scratch::new("outcome-c");
    let main = s.write("a.c", "int f(void) { return 1; }\n");
    is_unknown(&outcome(&["-x", "c", "-std=c17", &main]), UnknownReason::CMode);
}

#[test]
fn a_map_into_std_is_refused() {
    let s = Scratch::new("outcome-std");
    let main = s.write("a.cpp", "namespace old { int f() { return 1; } }\n");
    for (from, to) in [(["old"], ["std"]), (["std"], ["old"])] {
        let rename = NamespaceRename { from: &from, to: &to };
        let o = on(&["-std=c++20", &main], FrontEndOptions::default(), |fe| {
            unit_outcome(fe, OutcomeMap::Namespace(rename))
        });
        is_unknown(&o, UnknownReason::ReservedNamespace);
    }
}

/// A rename cannot tell what it brings to a namespace from what is there.
/// A move names its declarations and can.
#[test]
fn a_populated_destination_needs_the_move_form() {
    let s = Scratch::new("outcome-populated");
    let text = "namespace app { int g() { return 2; } }\n\
                namespace old { int f() { return app::g(); } }\n";
    let main = s.write("a.cpp", text);
    let rename = NamespaceRename { from: &["old"], to: &["app"] };
    let (renamed, moved) = on(&["-std=c++20", &main], FrontEndOptions::default(), |fe| {
        let names = AstNames::for_keys(fe.ast, fe.sm);
        let f = fe.ast.decls.ids().find(|&d| {
            fe.ast.decls.get(d).kind() == DeclKind::Function
                && names.decl_key(d).starts_with("old::f")
        });
        let m = DeclIdentityMove::new(fe.ast, fe.sm, rename, &[f.unwrap()], &[]).unwrap();
        (unit_outcome(fe, OutcomeMap::Namespace(rename)), unit_outcome(fe, OutcomeMap::Move(&m)))
    });
    is_unknown(&renamed, UnknownReason::MapRejected(UnkeyableReason::RenameCollision));
    assert_eq!(moved.unknown, None);
    assert_eq!(moved.rows.len(), 2);
}

/// Outcomes are compared only between command lines that agree on what
/// code generation or the evaluator reads.
#[test]
fn an_option_that_code_generation_reads_separates_outcomes() {
    // Both targets are named: the default one is the host's.
    const X86: &str = "--target=x86_64-unknown-linux-gnu";
    let s = Scratch::new("outcome-config");
    let text = "int f(int a) { return a + 1; }\n";
    let plain = of_text(&s, text, &[X86]);
    assert_eq!(compare(&plain, &plain).unit, UnitVerdict::Equal);
    for read in [
        "-std=c++23",
        "-std=gnu++20",
        "-fno-exceptions",
        "-fno-rtti",
        "-fno-builtin",
        "-fno-builtin-memcpy",
        "-ffast-math",
        "-fwrapv",
        "-O2",
        "-fPIC",
        "-fclang-compat=19",
        "-fshort-enums",
        "-fvisibility=hidden",
        "-fsanitize=address",
        "-fconstexpr-steps=1000",
        "-fkiln-builtin-literals",
        "-ftrivial-auto-var-init=pattern",
        "--target=aarch64-unknown-linux-gnu",
        // Read by the passes and by the LLVM tools alone.
        "-O1",
        "-Og",
        "-ffunction-sections",
        "-fdata-sections",
        "-mbranches-within-32B-boundaries",
        "-mtls-dialect=gnu2",
        "-ffp-contract=fast",
        "-flto",
        "-fsanitize-coverage=trace-pc-guard",
        "-Wa,--noexecstack",
        // The pragmas are in the unit's digest only when they are recorded.
        "-fkiln-decl-extents",
    ] {
        let other = of_text(&s, text, &[X86, read]);
        assert_eq!(other.unknown, None, "{read}");
        assert_ne!(plain.config, other.config, "{read}");
        let unit = compare(&plain, &other).unit;
        assert!(matches!(unit, UnitVerdict::Unknown(_)), "{read}: {unit:?}");
    }
    // The output has the places of nodes, which no row has.
    for places in [
        &["-fsanitize=undefined"][..],
        &["-fprofile-instr-generate", "-fcoverage-mapping"],
        &["-fmason-metadata"],
        &["-fmason-metadata=min"],
    ] {
        let other = of_text(&s, text, places);
        assert_eq!(other.unknown, Some(UnknownReason::NodePlaces), "{places:?}");
        for (a, b) in [(&plain, &other), (&other, &other)] {
            let unit = compare(a, b).unit;
            assert!(matches!(unit, UnitVerdict::Unknown(_)), "{places:?}: {unit:?}");
        }
    }
    let off = of_text(&s, text, &[X86, "-fmason-metadata", "-fno-mason-metadata"]);
    assert_eq!(compare(&plain, &off).unit, UnitVerdict::Equal);
    for not_read in [
        "-Wall",
        "-g",
        "-ftemplate-depth=77",
        "-fno-access-control",
        "-fconstexpr-backtrace-limit=3",
        "-fkiln-fn-names",
        "-DUNUSED=1",
        "-Iinclude",
        "-ferror-limit=3",
        "-fno-caret-diagnostics",
        "-fcolor-diagnostics",
        "-oanother.o",
        "-MD",
        "-MFanother.d",
    ] {
        let other = of_text(&s, text, &[X86, not_read]);
        assert_eq!(plain.config, other.config, "{not_read}");
        assert_eq!(compare(&plain, &other).unit, UnitVerdict::Equal, "{not_read}");
    }
    // Nor the input's name.
    let main = s.write("another-name.cpp", text);
    assert_eq!(plain.config, outcome(&["-std=c++20", X86, &main]).config);
    // Nor whether the unit has rows.
    let error = of_text(&s, "int f() { return missing; }\n", &[X86]);
    assert_eq!((error.unknown, error.config), (Some(UnknownReason::UnitHasErrors), plain.config));
    // Nor whether the entry or the walker finds that it has none.
    let into_std = OutcomeMap::Namespace(NamespaceRename { from: &["a"], to: &["std"] });
    let line = ["-std=c++20", X86, &main];
    let rejected = on(&line, FrontEndOptions::default(), |fe| unit_outcome(fe, into_std));
    assert!(rejected.unknown.is_some());
    assert_eq!(rejected.config, plain.config);
}

/// Options of a pass count when the command line enables that pass.
#[test]
fn an_option_of_an_enabled_pass_separates_outcomes() {
    const X86: &str = "--target=x86_64-unknown-linux-gnu";
    let s = Scratch::new("outcome-pass-options");
    let text = "int f(int a) { return a + 1; }\n";
    for (pass, option) in [
        ("-fsanitize=address", "-fsanitize-address-use-after-return=always"),
        ("-fsanitize=address", "-fno-sanitize-address-use-after-scope"),
        ("-fsanitize=address", "-fsanitize-recover=address"),
        ("-fsanitize=memory", "-fsanitize-memory-track-origins"),
        ("-fsanitize-coverage=trace-pc-guard", "-fsanitize-coverage=trace-cmp"),
        ("-fprofile-instr-generate", "-fprofile-update=atomic"),
        ("--coverage", "-fprofile-update=atomic"),
        ("-flto=thin", "-fsplit-lto-unit"),
    ] {
        let one = of_text(&s, text, &[X86, pass]);
        let two = of_text(&s, text, &[X86, pass, option]);
        assert_eq!((one.unknown, two.unknown), (None, None), "{pass} {option}");
        let unit = compare(&one, &two).unit;
        assert!(matches!(unit, UnitVerdict::Unknown(_)), "{pass} {option}: {unit:?}");
        assert_eq!(compare(&one, &of_text(&s, text, &[X86, pass])).unit, UnitVerdict::Equal);
        let not_read = of_text(&s, text, &[X86, pass, "-fcolor-diagnostics"]);
        assert_eq!(compare(&one, &not_read).unit, UnitVerdict::Equal, "{pass}");
    }
}

/// The items of a unit that have no entity.
#[test]
fn asm_and_pragmas_are_in_the_digest_of_the_unit() {
    let s = Scratch::new("outcome-unit");
    let digest = |text: &str, args: &[&str]| {
        let o = of_text(&s, text, args);
        assert_eq!(o.unknown, None, "{text}");
        assert!(matches!(o.unit, RowState::Digest(_)), "{text}: {:?}", o.unit);
        o
    };
    let f = "extern \"C\" { int e(); int f(); int g() { return 1; } }\n";
    let texts = [
        f.to_owned(),
        format!("{f}asm(\"nop\");\n"),
        format!("{f}asm(\"nop\"); asm(\"ret\");\n"),
        format!("{f}asm(\"ret\"); asm(\"nop\");\n"),
        format!("{f}#pragma weak h = g\n"),
        format!("{f}#pragma weak i = g\n"),
        format!("{f}#pragma weak h = f\n"),
        format!("{f}#pragma weak f\n"),
        // Another declaration, with nothing else to tell them apart.
        format!("{f}#pragma weak e\n"),
        format!("{f}#pragma redefine_extname f h\n"),
        format!("{f}#pragma redefine_extname f i\n"),
        format!("{f}#pragma comment(lib, \"m\")\n"),
        format!("{f}#pragma comment(lib, \"n\")\n"),
    ];
    for args in [&[][..], &["-fkiln-decl-extents"]] {
        let all: Vec<UnitOutcome> = texts.iter().map(|t| digest(t, args)).collect();
        for (i, one) in all.iter().enumerate() {
            for (j, two) in all.iter().enumerate() {
                let same = compare(one, two).unit == UnitVerdict::Equal;
                assert_eq!(same, i == j, "{}\n{}", texts[i], texts[j]);
                // An alias has a row and is not among the unit's items.
                let aliases = texts[i].contains(" = ") || texts[j].contains(" = ");
                assert!(aliases || (one.unit == two.unit) == same);
            }
        }
        // Where the items are is not a fact of the unit.
        let moved = digest(&format!("\n\n  {}", texts[4]), args);
        assert_eq!(moved.unit, all[4].unit);
    }
}

/// The live rows are equal, and only what the changed order does is not known.
fn assert_order_unknown(c: &Comparison) {
    let UnitVerdict::Unknown(Some((_, r))) = c.unit else { panic!("{c:?}") };
    let changed = Uncovered::Fact("order of declarations changed");
    assert_eq!(r, UnknownReason::NotCovered(changed), "{c:?}");
    assert!(c.rows.iter().all(|r| !r.live || r.verdict == RowVerdict::Equal), "{c:?}");
}

/// A symbol that an attribute makes of a declaration without a definition:
/// another target, another attribute, and with or without it are never equal.
/// The entity has a row, which holds the target.
#[test]
fn symbols_made_by_an_attribute_are_in_the_outcome() {
    let s = Scratch::new("outcome-alias");
    let f = "extern \"C\" { int f() { return 1; } int g() { return 2; }\n\
             int (*r())() { return f; } int v = 1; int w = 2; }\nnamespace n { ";
    let texts = [
        "int h();",
        "int h() __attribute__((alias(\"f\")));",
        "int h() __attribute__((alias(\"g\")));",
        // The same target, so only the kind of the attribute differs.
        "int h() __attribute__((alias(\"r\")));",
        "int h() __attribute__((ifunc(\"r\")));",
        "int i() __attribute__((alias(\"f\")));",
        "int h(); int h() __attribute__((weak, alias(\"f\"))); int i() __attribute__((alias(\"f\")));",
        "extern int h __attribute__((alias(\"v\")));",
        "extern int h __attribute__((alias(\"w\")));",
        "struct S { static int h() __attribute__((alias(\"f\"))); };",
        "struct S { static int h() __attribute__((alias(\"g\"))); };",
    ]
    .map(|t| format!("{f}{t} }}\n"));
    let args = &["--target=x86_64-unknown-linux-gnu"];
    let all: Vec<UnitOutcome> = texts.iter().map(|t| of_text(&s, t, args)).collect();
    for (one, a) in all.iter().zip(&texts) {
        assert!(matches!(one.unit, RowState::Digest(_)), "{a}: {:?}", one.unit);
        for (two, b) in all.iter().zip(&texts) {
            assert_eq!(compare(one, two).unit == UnitVerdict::Equal, a == b, "{a}\n{b}");
        }
    }
    // A redeclaration after it adds nothing to its row, and one more
    // declaration changes the order. A weak reference makes no symbol, and it
    // is another declaration, and the entity goes by the edit's map.
    let twice = "int h() __attribute__((alias(\"f\"))); int h();";
    let equal = |a: &UnitOutcome, b| assert_eq!(compare(a, b).unit, UnitVerdict::Equal);
    let c = compare(&of_text(&s, &format!("{f}{twice} }}\n"), args), &all[1]);
    assert_order_unknown(&c);
    let weakref = "static int h() __attribute__((weakref(\"f\")));";
    let weakref = of_text(&s, &format!("{f}{weakref} }}\n"), args);
    assert_order_unknown(&compare(&weakref, &all[0]));
    let renamed = s.write("renamed.cpp", &texts[1].replace("namespace n", "namespace old"));
    let map = OutcomeMap::Namespace(NamespaceRename { from: &["old"], to: &["n"] });
    let line = ["-std=c++20", args[0], &renamed];
    let renamed = on(&line, FrontEndOptions::default(), |fe| unit_outcome(fe, map));
    equal(&renamed, &all[1]);
    // An alias in a template that nothing instantiates makes no symbol.
    let member = "template<class T> struct S { static int h(); };";
    let alias = member.replace("h()", "h() __attribute__((alias(\"f\")))");
    let [plain, pattern] = [member, &alias]
        .map(|t| of_text(&s, &format!("extern \"C\" int f() {{ return 1; }}\n{t}\n"), args));
    assert_eq!(compare(&plain, &pattern).unit, UnitVerdict::Equal);
    // A mangled target can be the old name of what the edit moves: it is
    // written as the entity that has the symbol.
    let mangled = s.write(
        "mangled.cpp",
        "namespace old { int f() { return 1; } int h() __attribute__((alias(\"_ZN3old1fEv\"))); }\n",
    );
    let moved = s.write(
        "moved.cpp",
        "namespace n { int f() { return 1; } int h() __attribute__((alias(\"_ZN1n1fEv\"))); }\n",
    );
    let read = |file: &str, map| {
        on(&["-std=c++20", args[0], file], FrontEndOptions::default(), |fe| unit_outcome(fe, map))
    };
    equal(&read(&mangled, map), &read(&moved, OutcomeMap::Identity));
}

/// The symbol of an `alias` or `ifunc` has the facts that a defined
/// function has before its body, whether the source writes them on the same
/// declaration, on another one or in a pragma: with and without each, the
/// unit is never equal.
#[test]
fn a_symbol_made_by_an_attribute_has_the_facts_of_a_definition() {
    const X86: &str = "--target=x86_64-unknown-linux-gnu";
    let s = Scratch::new("outcome-alias-facts");
    let before = "extern \"C\" { int a() { return 1; } int (*r())() { return a; } }\n";
    let hidden =
        |t: &str| format!("#pragma GCC visibility push(hidden)\n{t}\n#pragma GCC visibility pop\n");
    let by_pragma = |a: &str, t: &str| {
        format!(
            "#pragma clang attribute push(__attribute__(({a})), apply_to = function)\n{t}\n\
             #pragma clang attribute pop\n"
        )
    };
    for made in ["alias(\"a\")", "ifunc(\"r\")"] {
        let plain = format!("extern \"C\" int c() __attribute__(({made}));");
        // What each says of the symbol, and how it says it.
        let texts = [
            ("nothing", plain.clone()),
            ("weak", format!("extern \"C\" int c() __attribute__((weak, {made}));")),
            ("weak", format!("{plain}\nextern \"C\" int c() __attribute__((weak));")),
            ("weak", format!("{plain}\n#pragma weak c")),
            ("weak", by_pragma("weak", &plain)),
            (
                "hidden",
                format!("extern \"C\" int c() __attribute__((visibility(\"hidden\"), {made}));"),
            ),
            ("hidden", hidden(&plain)),
            (
                "hidden",
                format!(
                    "namespace n __attribute__((visibility(\"hidden\"))) {{ extern \"C\" int c() \
                     __attribute__(({made})); }}"
                ),
            ),
            (
                "protected",
                format!("extern \"C\" int c() __attribute__((visibility(\"protected\"), {made}));"),
            ),
            ("x1", format!("extern \"C\" int c() __asm__(\"x1\") __attribute__(({made}));")),
            ("x1", format!("#pragma redefine_extname c x1\n{plain}")),
            ("x2", format!("extern \"C\" int c() __asm__(\"x2\") __attribute__(({made}));")),
            ("mangled", format!("int c() __attribute__(({made}));")),
            ("long", format!("extern \"C\" long c() __attribute__(({made}));")),
            ("int parameter", format!("extern \"C\" int c(int) __attribute__(({made}));")),
            ("noexcept", format!("extern \"C\" int c() noexcept __attribute__(({made}));")),
            ("s1", format!("extern \"C\" int c() __attribute__((section(\"s1\"), {made}));")),
            ("s2", format!("extern \"C\" int c() __attribute__((section(\"s2\"), {made}));")),
            ("cold", format!("extern \"C\" int c() __attribute__((cold, {made}));")),
        ]
        .map(|(fact, t)| (fact, format!("{before}{t}\n")));
        let all: Vec<UnitOutcome> = texts.iter().map(|(_, t)| of_text(&s, t, &[X86])).collect();
        for (one, (says, a)) in all.iter().zip(&texts) {
            assert_eq!(compare(one, one).unit, UnitVerdict::Equal, "{a}");
            for (two, (other, b)) in all.iter().zip(&texts) {
                // Two ways to say the same can be equal and need not be.
                if says != other {
                    assert_eq!(compare(one, two).unit, UnitVerdict::Different, "{a}\n{b}");
                }
            }
        }
    }
    // Internal linkage still gives the alias a live function row.
    let text = format!(
        "{before}extern \"C\" int b() {{ return 2; }}\nstatic int c() __attribute__((alias(\"a\")));\n"
    );
    let o = of_text(&s, &text, &[X86]);
    assert!(
        o.rows.values().any(|r| r.live
            && r.kind == RowKind::Function
            && o.entity(r.decl).unwrap().name == "c()")
    );
    assert_eq!(compare(&o, &o).unit, UnitVerdict::Equal);
    let other = of_text(&s, &text.replace("alias(\"a\")", "alias(\"b\")"), &[X86]);
    assert_eq!(compare(&o, &other).unit, UnitVerdict::Different);
    // One more declaration changes no row, only the order of the declarations.
    let plain = format!("{before}extern \"C\" int c() __attribute__((alias(\"a\")));\n");
    let again = format!("{plain}\n\nextern \"C\" int c();\n");
    let c = compare(&of_text(&s, &plain, &[X86]), &of_text(&s, &again, &[X86]));
    assert_order_unknown(&c);

    // A variable alias has its own live row, including the target.
    for variable in [
        "extern int w __attribute__((alias(\"v\")));",
        "extern int w __attribute__((weak, alias(\"v\")));",
        "extern unsigned w __attribute__((alias(\"v\")));",
        "extern __thread int w __attribute__((alias(\"t\")));",
    ] {
        let text = format!("extern \"C\" {{ int v = 1; __thread int t = 1; {variable} }}\n");
        let o = of_text(&s, &text, &[X86]);
        assert_eq!((o.unknown, o.unit.unknown()), (None, None), "{text}");
        assert_eq!(compare(&o, &o).unit, UnitVerdict::Equal, "{text}");
        assert_eq!(
            o.rows.values().filter(|r| r.live && r.kind == RowKind::Variable).count(),
            3,
            "{text}"
        );
    }
}

/// The live alias row in an unnamed namespace describes its declaration.
#[test]
fn the_declaration_of_an_internal_alias_is_described() {
    let s = Scratch::new("outcome-unit-referent");
    let text = "extern \"C\" int f() { return 1; }\n\
                namespace { int h() __attribute__((alias(\"f\"))); }\n";
    let o = of_text(&s, text, &["--target=x86_64-unknown-linux-gnu"]);
    assert_eq!(compare(&o, &o).unit, UnitVerdict::Equal);
    let d = o
        .rows
        .values()
        .find(|r| {
            r.live && r.kind == RowKind::Function && o.entity(r.decl).unwrap().name.ends_with("h()")
        })
        .unwrap()
        .decl;
    let o = UnitOutcome::from_bytes(&o.to_bytes()).unwrap();
    let place = o.entity(d).expect("the declaration has no entry").place.as_ref().unwrap();
    assert_eq!(place.offset as usize, text.find("h()").unwrap());
}

/// The types that the walks without a budget of their own visit for `text`.
fn type_steps(s: &Scratch, text: &str) -> u64 {
    let main = s.write("dag.cpp", text);
    on(&["-std=c++23", &main], FrontEndOptions::default(), |fe| {
        let o = unit_outcome(fe, OutcomeMap::Identity);
        assert_eq!(o.unknown, None, "{text}");
        unit_type_steps(fe.ast, fe.sm, &walker_config_of(fe), OutcomeMap::Identity)
    })
}

/// Each level names the one before it ten times, so the last has 10^n paths
/// through n types. What the walks visit is counted: every level adds the
/// same number, which is a small one.
#[test]
fn a_walk_visits_a_type_once_and_not_once_per_path() {
    let s = Scratch::new("outcome-type-dag");
    let ten = |x: String| vec![x; 10].join(", ");
    let levels = |n: usize, one: &dyn Fn(usize) -> String| -> String {
        (1..=n).map(|i| format!("using A{i} = {};", one(i - 1))).collect::<Vec<_>>().join("\n")
    };
    let function = |i| format!("void (*)({})", ten(format!("A{i}")));
    let member = |i| format!("int (C::*)({})", ten(format!("A{i}")));
    let argument = |i| format!("T<{}>", ten(format!("A{i}")));
    let pack = |i| format!("void (*)(P<{0}>, {0})", ten(format!("A{i}")));
    let start = "using A0 = void (*)(int);\nstruct C {};\n\
                 template<class, class, class, class, class, class, class, class, class, class>\n\
                 struct T {};\ntemplate<class...> struct P {};\n\
                 template<class X> int g() { return 1; }\n\
                 template<class... X> int k() { return 1; }\n\
                 __attribute__((visibility(\"hidden\"))) int hidden() { return 1; }\n";
    // The same for a row of each level, each of which walks its own type.
    let rows = |n: usize| {
        let each: Vec<String> = (1..=n).map(|i| format!("void f{i}(A{i}*) {{}}")).collect();
        type_steps(&s, &format!("{start}{}\n{}\n", levels(n, &function), each.join("\n")))
    };
    let counts = [rows(5), rows(12), rows(24), rows(36)];
    assert_eq!(counts[3] - counts[2], counts[2] - counts[1], "{counts:?}");
    let shapes: [(&str, &dyn Fn(usize) -> String); 4] =
        [("function", &function), ("member", &member), ("argument", &argument), ("pack", &pack)];
    for (name, shape) in shapes {
        // A parameter, a template argument, a pack, and a class's member.
        let steps = |n: usize| {
            let uses = format!(
                "void f(A{n}*) {{}}\nint a = g<A{n}>();\nint b = k<A{n}, A{n}*, A{n}>();\n\
                 struct M {{ int m(A{n} p) {{ return p ? 1 : 2; }} int operator()(A{n}&) \
                 {{ return 1; }} }};\n"
            );
            let uses = if name == "argument" { uses.replace("p ? 1 : 2", "1") } else { uses };
            type_steps(&s, &format!("{start}{}\n{uses}", levels(n, shape)))
        };
        // Few paths first: a walk per path fails here in little time.
        let counts = [2, 3, 4, 5, 9, 12, 16].map(|n| {
            let count = steps(n);
            assert!(count <= 64 * (n as u64 + 1), "{name}: {count} steps for {n} levels");
            count
        });
        // No key of the last levels is within the encoder's budget: each
        // level adds the same number.
        let [.., nine, twelve, sixteen] = counts;
        assert_eq!((twelve - nine) * 4, (sixteen - twelve) * 3, "{name}: {counts:?}");
    }
}

/// Every pragma that the parser can record, where it changes a declaration
/// and where it changes none: the unit with it is never equal to the unit
/// without it, whether the run records pragmas or not.
#[test]
fn no_pragma_that_names_a_symbol_reads_equal() {
    let s = Scratch::new("outcome-pragmas");
    let silent = UnknownReason::NotCovered(Uncovered::Fact("pragma that changed no declaration"));
    // The text before the pragma, the pragma, the text after it, and
    // whether the tree does not tell of it.
    let cases = [
        ("extern \"C\" int f();", "weak f", "", false),
        ("extern \"C\" int f() { return 1; }", "weak f", "", false),
        ("", "weak f", "extern \"C\" int f();", false),
        ("", "weak f", "int f();", true),
        ("", "weak f", "", true),
        ("struct f;", "weak f", "", true),
        ("extern \"C\" int f() { return 1; }", "weak h = f", "", false),
        ("", "weak h = f", "extern \"C\" int f();", false),
        ("", "weak h = f", "", true),
        (
            "extern \"C\" { int g() { return 1; } int f() __attribute__((alias(\"g\"))); }",
            "weak h = f",
            "",
            true,
        ),
        ("extern \"C\" int f();", "redefine_extname f h", "", false),
        ("", "redefine_extname f h", "extern \"C\" int f();", false),
        ("", "redefine_extname f h", "", true),
        ("int f();", "redefine_extname f h", "", true),
        ("extern \"C\" int f() { return 1; } int z();", "redefine_extname f h", "", true),
        ("extern \"C\" int f() __asm__(\"i\");", "redefine_extname f h", "", true),
        ("extern int v;", "unused(v)", "", true),
        ("int v __attribute__((unused));", "unused(v)", "", true),
        ("int f();", "unused(f)", "", true),
        ("", "unused(v)", "", true),
        ("extern int v; int f() {", "unused(v)", "return 1; }", true),
    ];
    for (before, pragma, after, is_silent) in cases {
        let with = format!("{before}\n#pragma {pragma}\n{after}\n");
        let without = format!("{before}\n\n{after}\n");
        for recorded in [false, true] {
            let args = if recorded { &["-fkiln-decl-extents"][..] } else { &[] };
            let (o, plain) = (of_text(&s, &with, args), of_text(&s, &without, args));
            assert_eq!((o.unknown, plain.unknown), (None, None), "{with}");
            // An alias has a row and is not among the unit's items.
            assert!(o.unit != plain.unit || pragma.contains('='), "{with}");
            let unknown = is_silent && !recorded;
            assert_eq!(o.unit.unknown(), unknown.then_some(silent), "{with}");
            for c in [compare(&plain, &o), compare(&o, &plain), compare(&o, &o)] {
                let same = c.unit == UnitVerdict::Equal;
                assert!(!same || o.unit.unknown().is_none(), "{with}");
            }
            let c = compare(&plain, &o).unit;
            assert!(!matches!(c, UnitVerdict::Equal | UnitVerdict::EqualInCore), "{with}: {c:?}");
        }
    }
    // The second of two for one name is dropped where the first waits.
    for twice in ["weak f", "redefine_extname f h"] {
        let text = format!("#pragma {twice}\n#pragma {twice}\nextern \"C\" int f();\n");
        assert_eq!(of_text(&s, &text, &[]).unit.unknown(), Some(silent), "{text}");
    }
    // A pragma that names no symbol of the unit's is not one of them.
    let local = "int f(int a) {\n#pragma unused(a)\nreturn 1; }\n";
    assert_eq!(of_text(&s, local, &[]).unit.unknown(), None);
}

/// A verdict without a digest says whose declaration its reason names.
#[test]
fn an_unknown_verdict_says_its_side() {
    let s = Scratch::new("outcome-side");
    let known = of_text(&s, "int f() { return 1; }\n", &[]);
    let error = of_text(&s, "int f() { return missing; }\n", &[]);
    let errors = UnknownReason::UnitHasErrors;
    let unit = |b, a| compare(b, a).unit;
    assert_eq!(unit(&error, &known), UnitVerdict::Unknown(Some((EditSide::Before, errors))));
    assert_eq!(unit(&known, &error), UnitVerdict::Unknown(Some((EditSide::After, errors))));

    // The row of `f`, and the items of the unit.
    let silent = of_text(&s, "int f() { return 1; }\n#pragma weak z\n", &[]);
    let RowState::Unknown(reason) = silent.unit else { panic!("{:?}", silent.unit) };
    assert_eq!(unit(&silent, &known), UnitVerdict::Unknown(Some((EditSide::Before, reason))));
    assert_eq!(unit(&known, &silent), UnitVerdict::Unknown(Some((EditSide::After, reason))));
    let known = of_text(&s, "unsigned long f() { return 1; }\n", &[]);
    let row = of_text(&s, "unsigned long f() { return sizeof([] { return 1; }); }\n", &[]);
    let reason = |o: &UnitOutcome| o.rows.values().next().unwrap().state.unknown().unwrap();
    let verdict = |b, a| compare(b, a).rows[0].verdict;
    assert_eq!(verdict(&row, &known), RowVerdict::Unknown(EditSide::Before, reason(&row)));
    assert_eq!(verdict(&known, &row), RowVerdict::Unknown(EditSide::After, reason(&row)));
}

/// A printed name has a bound, and takes time and memory for what it
/// prints, not for each of the 10^9 paths through a type.
#[test]
fn a_printed_name_is_bounded() {
    let stress = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/stress");
    for file in ["linkage-type-dag-10x10.cpp", "linkage-pack-dag-36x17.cpp"] {
        let o = outcome(&["-std=c++20", stress.join(file).to_str().unwrap()]);
        assert_eq!(o.unknown, None, "{file}");
        let names: Vec<&str> = o.entities.values().map(|e| &*e.name).collect();
        assert!(names.iter().all(|n| n.len() <= EntityInfo::MAX_NAME), "{file}");
        assert!(names.iter().any(|n| n.ends_with("...")), "{file}");
        assert_eq!(UnitOutcome::from_bytes(&o.to_bytes()), Ok(o), "{file}");
    }
    let s = Scratch::new("outcome-names");
    // `name()`: whole up to the bound, cut between characters after it.
    for (letter, len) in [("x", 1022), ("x", 1023), ("\u{e9}", 511), ("\u{e9}", 512)] {
        let name = letter.repeat(len);
        let o = of_text(&s, &format!("int {name}() {{ return 1; }}\n"), &[]);
        let row = o.rows.values().next().unwrap();
        let printed = &o.entity(row.decl).unwrap().name;
        let whole = format!("{name}()");
        if whole.len() <= EntityInfo::MAX_NAME {
            assert_eq!(*printed, whole);
        } else {
            let kept = printed.strip_suffix("...").unwrap();
            assert!(whole.starts_with(kept) && kept.len() >= EntityInfo::MAX_NAME - 6);
        }
    }
}

const BEFORE: &str = "namespace app { void put(int); }
namespace old {
void put(double);
template<class T> void emit(T v) { put(v); }
int same() { return 1; }
}
void use() { old::emit(1); }
";

fn after() -> String {
    BEFORE.replace("old", "app")
}

/// The two sides of the pair, neither parse alive.
fn sides(s: &Scratch) -> (UnitOutcome, UnitOutcome) {
    let before = s.write("before.cpp", BEFORE);
    let before = on(&["-std=c++20", &before], FrontEndOptions::default(), |fe| {
        unit_outcome(fe, OutcomeMap::Namespace(OLD_TO_APP))
    });
    let after = s.write("after.cpp", &after());
    (before, outcome(&["-std=c++20", &after]))
}

/// Both sides go through their bytes, as if parsed in two jobs, and the
/// comparison says the same of them as of the originals.
#[test]
fn two_decoded_outcomes_compare_without_a_parse() {
    let s = Scratch::new("outcome-bytes");
    let (before, after) = sides(&s);
    let (b, a) = (before.to_bytes(), after.to_bytes());
    let decoded = (UnitOutcome::from_bytes(&b).unwrap(), UnitOutcome::from_bytes(&a).unwrap());
    assert_eq!(decoded, (before.clone(), after.clone()));
    assert_eq!((decoded.0.to_bytes(), decoded.1.to_bytes()), (b, a));

    let c = compare(&decoded.0, &decoded.1);
    assert_eq!(c, compare(&before, &after));
    assert_eq!(c.unit, UnitVerdict::Different);
    // The reader names each row from the data alone.
    let mut named: Vec<(&str, RowVerdict)> = c
        .rows
        .iter()
        .map(|r| {
            let side = r
                .before
                .map_or_else(|| decoded.1.entity(r.after.unwrap()), |d| decoded.0.entity(d));
            assert!(r.key.is_some());
            (side.unwrap().name.as_str(), r.verdict)
        })
        .filter(|(_, v)| *v != RowVerdict::Equal)
        .collect();
    named.sort_by_key(|(n, _)| *n);
    assert_eq!(
        named,
        [
            ("app::put(int)", RowVerdict::Added),
            ("old::emit<int>(int)", RowVerdict::Different),
            ("old::put(double)", RowVerdict::Removed),
        ]
    );
}

#[test]
fn damaged_and_foreign_bytes_are_an_error() {
    let s = Scratch::new("outcome-damaged");
    let mut o = of_text(&s, "int f() { return 1; }\n", &[]);
    let good = o.to_bytes();
    assert_eq!(UnitOutcome::from_bytes(&good).as_ref(), Ok(&o));
    for i in 0..good.len() {
        let mut bad = good.clone();
        bad[i] ^= 1 << (i % 8);
        assert!(UnitOutcome::from_bytes(&bad).is_err(), "byte {i}");
        assert!(UnitOutcome::from_bytes(&good[..i]).is_err(), "cut at {i}");
    }
    let longer = [&good[..], &[0]].concat();
    assert_eq!(UnitOutcome::from_bytes(&longer), Err(OutcomeBytesError::Damaged));
    assert_eq!(UnitOutcome::from_bytes(b"{}"), Err(OutcomeBytesError::NotAnOutcome));
    assert_eq!(UnitOutcome::from_bytes(b""), Err(OutcomeBytesError::NotAnOutcome));

    o.scheme = "kiln-outcome-0";
    assert_eq!(
        UnitOutcome::from_bytes(&o.to_bytes()),
        Err(OutcomeBytesError::OtherScheme("kiln-outcome-0".to_owned()))
    );
}

/// The name and the place of an entity, for an instantiation the place of
/// its pattern's name, and in a macro that of the expansion.
#[test]
fn a_row_says_where_its_entity_is_written() {
    let s = Scratch::new("outcome-places");
    let header = "#pragma once\nnamespace n {\ntemplate<class T> struct Box {\n  T v;\n  \
                  T get() const { return v; }\n};\ntemplate<class T, int N> T twice(T v) \
                  { return v * N; }\n}\n";
    s.write("box.h", header);
    let text = "#include \"box.h\"\n#define MAKE(name) int name() { return 2; }\n\
                MAKE(made)\nint use(n::Box<int> b) { return n::twice<int, 2>(b.get()); }\n";
    let o = of_text(&s, text, &[]);
    let o = UnitOutcome::from_bytes(&o.to_bytes()).unwrap();
    let place = |name: &str| {
        let found: Vec<&EntityInfo> =
            o.rows.values().filter_map(|r| o.entity(r.decl)).filter(|e| e.name == name).collect();
        let [one] = found[..] else {
            panic!("{name}: {found:?} in {:#?}", o.entities.values().collect::<Vec<_>>())
        };
        let p = one.place.as_ref().unwrap_or_else(|| panic!("{name} has no place"));
        let file = Path::new(&*p.file).file_name().unwrap().to_str().unwrap();
        (file.to_owned(), p.offset as usize)
    };
    let at = |file: &str, text: &str, name: &str| (file.to_owned(), text.find(name).unwrap());
    assert_eq!(place("use(n::Box<int>)"), at("a.cpp", text, "use("));
    assert_eq!(place("made()"), at("a.cpp", text, "MAKE(made)"));
    assert_eq!(place("n::twice<int, 2>(int)"), at("box.h", header, "twice("));
    assert_eq!(place("n::Box<int>::get() const"), at("box.h", header, "get("));
    assert_eq!(place("n::Box<int>"), at("box.h", header, "Box "));
}

/// The variable that makes the test below write its outcome to a file and
/// end: it is the second process.
const CHILD: &str = "KILN_OUTCOME_ENTRY_CHILD";

/// One unit, two processes, the same bytes: neither an address, nor a hash
/// seed, nor an arena id is in a key or a digest.
#[test]
fn two_processes_write_the_same_bytes() {
    let run = |main: &str| {
        on(&["-std=c++20", main], FrontEndOptions::default(), |fe| {
            unit_outcome(fe, OutcomeMap::Namespace(OLD_TO_APP)).to_bytes()
        })
    };
    if let Ok(files) = std::env::var(CHILD) {
        let (main, out) = files.split_once('\n').unwrap();
        std::fs::write(out, run(main)).unwrap();
        return;
    }
    let s = Scratch::new("outcome-processes");
    let main = s.write("a.cpp", BEFORE);
    let mut written = Vec::new();
    for name in ["one", "two"] {
        let out = s.path(name);
        let done = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "two_processes_write_the_same_bytes"])
            .env(CHILD, format!("{main}\n{out}"))
            .output()
            .unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stdout));
        written.push(std::fs::read(&out).unwrap());
    }
    assert!(!UnitOutcome::from_bytes(&written[0]).unwrap().rows.is_empty());
    assert!(written[0] == written[1], "two processes differ");
    assert!(written[0] == run(&main), "this process differs");
}

fn call(nodes: &[NodeInfo]) -> &NodeInfo {
    nodes
        .iter()
        .find(|n| n.kind == NodeKind::Expr(ExprKind::CallExpr))
        .unwrap_or_else(|| panic!("no call in {nodes:#?}"))
}

/// The call that picks another overload is named on both sides, both
/// parses alive.
#[test]
fn the_first_difference_names_the_call_on_both_sides() {
    let s = Scratch::new("outcome-difference");
    let (p, q) = (s.write("before.cpp", BEFORE), s.write("after.cpp", &after()));
    let map = OutcomeMap::Namespace(OLD_TO_APP);
    on(&["-std=c++20", &p], FrontEndOptions::default(), |b| {
        let before = unit_outcome(b, map);
        let key = |name: &str| {
            *before
                .rows
                .iter()
                .find(|(_, r)| before.entity(r.decl).unwrap().name == name)
                .unwrap()
                .0
        };
        let (emit, same) = (key("old::emit<int>(int)"), key("old::same()"));
        let stream = |k| row_stream(b, map, k).unwrap();
        let (emit_before, same_before) = (stream(emit), stream(same));
        let found = on(&["-std=c++20", &q], FrontEndOptions::default(), |a| {
            let identity = OutcomeMap::Identity;
            let equal = row_stream(a, identity, same).unwrap();
            assert_eq!(first_difference(&same_before, &equal), None);
            assert_eq!(row_stream(a, identity, 1).err(), Some(NoRowStream::NoRow));
            let other = row_stream(a, identity, emit).unwrap();
            let found = first_difference(&emit_before, &other).unwrap();
            let StreamNode::Expr(e) = call(&found.after).node else { panic!("{found:?}") };
            assert_eq!(a.ast.exprs.get(e).kind(), ExprKind::CallExpr);
            found
        });
        let StreamNode::Expr(e) = call(&found.before).node else { panic!("{found:?}") };
        assert_eq!(b.ast.exprs.get(e).kind(), ExprKind::CallExpr);
        for (nodes, text) in [(&found.before, BEFORE), (&found.after, &*after())] {
            let place = call(nodes).place.as_ref().unwrap();
            let rest = &text[place.offset as usize..];
            assert!(rest.starts_with("put(v)") || rest.starts_with("(v)"), "{rest}");
            // The row's own entity is the outermost node.
            let NodeInfo { node, kind, place: _ } = nodes.last().unwrap();
            assert!(matches!((node, kind), (StreamNode::Decl(_), NodeKind::Decl(_))));
        }
    });
}

/// The per-row walk can finish before the complete walk discovers that
/// no row holds the emitted local method in the unused default argument.
fn check_lost_stream(text: &str, name: &str) {
    let s = Scratch::new("outcome-lost-stream");
    let main = s.write("a.cpp", text);
    on(&["-std=c++20", &main], FrontEndOptions::default(), |fe| {
        let map = OutcomeMap::Identity;
        let unit = unit_outcome(fe, map);
        let (&key, row) = unit
            .rows
            .iter()
            .find(|(_, r)| unit.entity(r.decl).unwrap().name == name)
            .unwrap_or_else(|| panic!("missing row for {name}"));
        let reason = UnknownReason::NotCovered(Uncovered::Fact(
            "emitted block-scope definition held by no row",
        ));
        assert_eq!(row.state, RowState::Unknown(reason), "{name}");
        assert_eq!(row_stream(fe, map, key).err(), Some(NoRowStream::Unknown(reason)), "{name}");
    });
}

const DEFAULT_WITH_USED_METHOD: &str =
    "sizeof([] { struct L { __attribute__((used)) static int k() { return 1; } }; return 0; }())";

#[test]
fn row_stream_refuses_a_function_that_lost_its_digest() {
    check_lost_stream(&format!("void g(int x = {DEFAULT_WITH_USED_METHOD}) {{}}"), "g(int)");
}

#[test]
fn row_stream_refuses_a_method_that_lost_its_digest() {
    let text = format!(
        "struct S {{ int m(int x = {DEFAULT_WITH_USED_METHOD}) {{ return x; }} }};
         int f() {{ return S().m(1); }}"
    );
    check_lost_stream(&text, "S::m(int)");
}

/// A row stream is owned data: the two parses can follow one another.
#[test]
fn row_streams_outlive_their_parses() {
    let s = Scratch::new("outcome-streams");
    let (before, after) = sides(&s);
    let c = compare(&before, &after);
    let pair = c.rows.iter().find(|r| r.verdict == RowVerdict::Different).unwrap();
    let key = pair.key.unwrap();
    let stream = |file: &str, map| {
        on(&["-std=c++20", &s.path(file)], FrontEndOptions::default(), |fe| {
            row_stream(fe, map, key).unwrap()
        })
    };
    let before = stream("before.cpp", OutcomeMap::Namespace(OLD_TO_APP));
    let after = stream("after.cpp", OutcomeMap::Identity);
    let found = first_difference(&before, &after).unwrap();
    call(&found.before);
    call(&found.after);
}

/// A child that is absent on one side is a difference of the node around
/// it, not of the child before it.
#[test]
fn an_absent_child_is_a_difference_of_its_parent() {
    let s = Scratch::new("outcome-absent");
    let declared = "int g(); int k(); int h(int);\n";
    let stream = |body: &str| {
        let main = s.write("a.cpp", &format!("{declared}void f() {{ {body} }}\n"));
        on(&["-std=c++20", &main], FrontEndOptions::default(), |fe| {
            let o = unit_outcome(fe, OutcomeMap::Identity);
            let row = o.rows.iter().find(|(_, r)| o.entity(r.decl).unwrap().name == "f()");
            row_stream(fe, OutcomeMap::Identity, *row.unwrap().0).unwrap()
        })
    };
    let kinds = |nodes: &[NodeInfo]| nodes.iter().map(|n| n.kind).collect::<Vec<_>>();
    let body = NodeKind::Stmt(StmtKind::CompoundStmt);
    let owner = NodeKind::Decl(DeclKind::Function);
    for (absent, present, parent) in [
        ("for (h(5); ; k()) break;", "for (h(5); g(); k()) break;", StmtKind::ForStmt),
        ("for (int i = 0; i < g();) k();", "for (int i = 0; i < g(); ++i) k();", StmtKind::ForStmt),
        ("if (g()) h(1); h(9);", "if (g()) h(1); else h(2); h(9);", StmtKind::IfStmt),
    ] {
        let (without, with) = (stream(absent), stream(present));
        let around = [NodeKind::Stmt(parent), body, owner];
        let found = first_difference(&without, &with).unwrap();
        assert_eq!(kinds(&found.before), around, "{absent}");
        // The other side names the child, in the same parent.
        assert_eq!(kinds(&found.after)[1..], around, "{present}");
        let back = first_difference(&with, &without).unwrap();
        assert_eq!((back.before, back.after), (found.after, found.before));
    }
}

/// Check a listing against the digest of the same run, including when
/// the first unequal event is present on just one side.
fn listed(path: &str, map: OutcomeMap<'_>) -> (UnitOutcome, OrderSequence) {
    on(&["-std=c++20", "-fkiln-decl-extents", path], FrontEndOptions::default(), |fe| {
        (unit_outcome(fe, map), order_sequence(fe, map).unwrap())
    })
}

fn order_diff(
    a: &(UnitOutcome, OrderSequence),
    b: &(UnitOutcome, OrderSequence),
) -> Option<kiln_driver::outcome::OrderDifference> {
    let diff = first_order_difference(&a.1, &b.1);
    assert_eq!(diff.is_none(), a.0.order.sequence == b.0.order.sequence);
    if let Some(d) = &diff {
        let reverse = first_order_difference(&b.1, &a.1).unwrap();
        assert_eq!(d.index, reverse.index);
        assert_eq!(d.before, reverse.after);
        assert_eq!(d.after, reverse.before);
    }
    diff
}

fn check_step(step: &OrderStep, kind: OrderEventKind, file: &str, line: u32, column: u32) {
    assert_eq!(step.event.kind, kind);
    assert!(step.event.key.is_some());
    let pos = step.position.as_ref().unwrap();
    assert!(Path::new(pos.file.as_ref()).ends_with(file), "{pos:?}");
    assert_eq!((pos.line, pos.column), (line, column));
}

#[test]
fn order_compares_mapped_keys_and_ignores_their_positions() {
    let s = Scratch::new("order-move");
    let old = "namespace old {\nint z;\nint x;\nint y;\n}";
    let new = format!("\n{}", old.replace("old", "app"));
    let a = listed(&s.write("old.cpp", old), OutcomeMap::Namespace(OLD_TO_APP));
    let same = listed(&s.write("same.cpp", &new), OutcomeMap::Identity);
    assert!(order_diff(&a, &same).is_none());
    let edit = new.replace("int x;\nint y;", "int y;\nint x;");
    let b = listed(&s.write("new.cpp", &edit), OutcomeMap::Identity);
    let d = order_diff(&a, &b).unwrap();
    assert_eq!(d.index, 1);
    let (left_step, right_step) = (d.before.unwrap(), d.after.unwrap());
    check_step(&left_step, OrderEventKind::Definition, "old.cpp", 3, 5);
    check_step(&right_step, OrderEventKind::Definition, "new.cpp", 4, 5);
    assert_eq!(left_step.event.declaration, Some(DeclKind::Var));
    assert_ne!(left_step.event.key, right_step.event.key);
    assert_eq!(left_step.event, b.1.events[2].event);
    assert_eq!(right_step.event, a.1.events[2].event);
    let bad = s.write("bad.cpp", "int x = missing;");
    on(&[&bad], FrontEndOptions::default(), |fe| {
        assert_eq!(
            order_sequence(fe, OutcomeMap::Identity).unwrap_err(),
            UnknownReason::UnitHasErrors
        );
    });
}

#[test]
fn directives_and_late_definitions_name_the_explicit_instantiation() {
    let s = Scratch::new("order-explicit");
    let side = |file: &str, text: &str| listed(&s.write(file, text), OutcomeMap::Identity);
    let head = "template<class T> struct S { void a(){} void b(){} };\nS<int> s;\n";
    let a = side("a.cpp", &format!("{head}template void S<int>::a();\ntemplate void S<int>::b();"));
    let b = side("b.cpp", &format!("{head}template void S<int>::b();\ntemplate void S<int>::a();"));
    let d = order_diff(&a, &b).unwrap();
    assert_eq!(d.index, 1);
    let (left_step, right_step) = (d.before.unwrap(), d.after.unwrap());
    check_step(&left_step, OrderEventKind::Directive, "a.cpp", 3, 1);
    check_step(&right_step, OrderEventKind::Directive, "b.cpp", 3, 1);
    assert_eq!(left_step.event.before, Some(1));
    assert_eq!(right_step.event.before, Some(1));
    assert_ne!(left_step.event.key, right_step.event.key);
    assert_eq!(left_step.event.key, b.1.events[3].event.key);
    assert_eq!(right_step.event.key, a.1.events[3].event.key);
    assert_eq!(a.1.events[2].event.kind, OrderEventKind::Declaration);
    assert_eq!(a.1.events[2].event.key, left_step.event.key);
    // Only the first needs to hand over the definition at the end.
    let a = side(
        "late.cpp",
        "template<int> void f();\ntemplate void f<1>();\ntemplate<int> void f(){}",
    );
    let b = side(
        "early.cpp",
        "template<int> void f();\ntemplate<int> void f(){}\ntemplate void f<1>();",
    );
    let d = order_diff(&a, &b).unwrap();
    assert_eq!(d.index, 1);
    assert!(d.after.is_none());
    let left_step = d.before.unwrap();
    check_step(&left_step, OrderEventKind::Late, "late.cpp", 2, 1);
    assert_eq!(left_step.event.before, Some(1));
    assert_eq!(left_step.event.key, a.1.events[0].event.key);
}

#[test]
fn the_first_order_difference_in_the_pair_directories() {
    use OrderEventKind as K;
    let pair = |name| {
        let dir = format!("{}/../../tests/outcome/sequence-{name}", env!("CARGO_MANIFEST_DIR"));
        ["before", "after"].map(|file| listed(&format!("{dir}/{file}.cpp"), OutcomeMap::Identity))
    };
    let [a, b] = pair("name-taken");
    assert!(order_diff(&a, &b).is_none());
    assert!(a.1.events.iter().all(|s| s.event.kind != K::Name));
    for (name, kind, index, left, right, counts) in [
        ("split-directive", K::Definition, 1, (2, 19), (2, 19), Some((0, 1))),
        ("split-static-member", K::AtReference, 5, (7, 30), (11, 30), Some((2, 4))),
        ("name-asm-label", K::Name, 10, (11, 14), (11, 14), Some((4, 5))),
        ("unused-instantiates", K::AtEnd, 3, (3, 25), (2, 32), None),
    ] {
        let [a, b] = pair(name);
        let d = order_diff(&a, &b).unwrap();
        assert_eq!(d.index, index);
        let (left_step, right_step) = (d.before.unwrap(), d.after.unwrap());
        check_step(&left_step, kind, "before.cpp", left.0, left.1);
        check_step(&right_step, kind, "after.cpp", right.0, right.1);
        assert_eq!(left_step.event.before.zip(right_step.event.before), counts);
        assert_eq!(left_step.event.key == right_step.event.key, counts.is_some());
    }
    let [a, b] = pair("split-class");
    let d = order_diff(&a, &b).unwrap();
    assert_eq!(d.index, 4);
    assert!(d.before.is_none());
    let right_step = d.after.unwrap();
    check_step(&right_step, K::Completeness, "after.cpp", 4, 6);
    assert_eq!(right_step.row, right_step.event.key);
    assert_eq!(b.0.rows[&right_step.event.key.unwrap()].kind, RowKind::Variable);
    assert_eq!(b.0.rows[&right_step.event.class.unwrap()].kind, RowKind::Class);
}

#[test]
fn unnumbered_reservations_stay_out_even_with_symbol_text_or_assembly() {
    let s = Scratch::new("order-pragma");
    for item in [
        "#pragma weak __kiln_const_0",
        "#pragma weak other = __kiln_const_0",
        "#pragma redefine_extname other __kiln_const_0",
        "#pragma weak other",
        r#"asm("");"#,
        r#"void live() { asm(""); }"#,
        r#"inline void unused() { asm(""); }"#,
    ] {
        let [a, b] = ["before", "after"].map(|side| {
            let file = format!(
                "{}/../../tests/outcome/sequence-name-taken/{side}.cpp",
                env!("CARGO_MANIFEST_DIR")
            );
            let code = format!("{}\n{item}\n", std::fs::read_to_string(file).unwrap());
            listed(&s.write("pragma.cpp", &code), OutcomeMap::Identity)
        });
        assert!(order_diff(&a, &b).is_none(), "{item}");
        assert!(a.1.events.iter().all(|s| s.event.kind != OrderEventKind::Name));
    }
}

#[test]
fn order_steps_link_to_rows_without_comparing_the_links() {
    use OrderEventKind as K;
    let s = Scratch::new("order-rows");
    for (text, map, expected) in [
        (
            "namespace old {\nint f();\nint f() { return 1; }\nint x = f();\n}",
            OutcomeMap::Namespace(OLD_TO_APP),
            &[2, 2, 4][..],
        ),
        (
            "struct S { int a; };\nextern int x;\nint g(S s) { return x + s.a; }",
            OutcomeMap::Identity,
            &[1, 2, 3],
        ),
        (
            "template<class T> static constexpr int f(T x) { return x; }\nnamespace lib {\nclass Sink;\nenum Mode { A = f(2) };\n}",
            OutcomeMap::Identity,
            &[0, 4],
        ),
    ] {
        let file = s.write("rows.cpp", text);
        on(&["-std=c++20", &file], FrontEndOptions::default(), |fe| {
            let out = unit_outcome(fe, map);
            let seq = order_sequence(fe, map).unwrap();
            let mut lines = Vec::new();
            for step in &seq.events {
                if step.event.kind == K::Completeness {
                    assert_eq!(step.row, step.event.key);
                    continue;
                }
                let Some(key) = step.row else {
                    lines.push(0);
                    continue;
                };
                let row = &out.rows[&key];
                assert_eq!(row.decl, fe.ast.first(row.decl));
                let loc = fe.ast.decls.get(row.decl).loc();
                lines.push(fe.sm.line_col(loc).unwrap().line);
                if step.event.declaration == Some(DeclKind::Enum) {
                    assert_eq!(row.kind, RowKind::Enumeration);
                    assert_ne!(Some(key), step.event.key);
                    row_stream(fe, map, key).unwrap();
                }
            }
            assert_eq!(lines, expected, "{text}: {:?}", seq.events);
            let mut without = seq.clone();
            for step in &mut without.events {
                step.row = None;
            }
            assert!(first_order_difference(&seq, &without).is_none());
        });
    }
    let keyless = listed(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/outcome/sequence-number-using-free/before.cpp"
        ),
        OutcomeMap::Identity,
    );
    let name = keyless.1.events.iter().find(|s| s.event.kind == K::Name).unwrap();
    assert_eq!((name.event.key, name.row), (None, None));
}

/// Only the level-22 spelling of the member-like friend includes the closure.
#[test]
fn a_friends_early_name_uses_the_units_compatibility_level() {
    let scratch = Scratch::new("friend-name");
    let file = scratch.write(
        "friend.cpp",
        "static auto aa = []{ return 1; };
         using A = decltype(aa);
         struct Tag {};
         namespace { struct Q {}; }
         template<class T> struct S : Tag {
             template<class U> friend constexpr int f(Tag*, U)
                 requires (sizeof(T) > 0) { return 1; }
         };
         namespace lib { enum Mode { M = f((S<A>*)nullptr, Q{}) }; }
         int main() { return 0; }",
    );
    for (level, count) in [(22, 1), (19, 0)] {
        let flag = format!("-fclang-compat={level}");
        let sequence = on(&["-std=c++20", &flag, &file], FrontEndOptions::default(), |fe| {
            order_sequence(fe, OutcomeMap::Identity).unwrap()
        });
        let names = sequence.events.iter().filter(|s| s.event.kind == OrderEventKind::Name);
        assert_eq!(names.count(), count, "level {level}");
    }
}
