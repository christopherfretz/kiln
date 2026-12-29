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
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, UnitEnd, run_front_end};
use kiln_driver::outcome::{
    EntityInfo, NoRowStream, NodeInfo, NodeKind, OutcomeBytesError, OutcomeMap, RowState,
    RowStream, RowVerdict, StreamNode, UnitOutcome, UnitVerdict, UnknownReason, compare,
    first_difference, row_stream, unit_outcome,
};
use kiln_driver::{DeclIdentityMove, NamespaceRename, UnkeyableReason};
use kiln_source::Overlay;

const _: () = {
    const fn leaves_the_run<T: Send + Sync + 'static>() {}
    leaves_the_run::<UnitOutcome>();
    leaves_the_run::<RowStream>();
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
    let s = Scratch::new("outcome-config");
    let text = "int f(int a) { return a + 1; }\n";
    let plain = of_text(&s, text, &[]);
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
        // The pragmas are in the unit's digest only when they are recorded.
        "-fkiln-decl-extents",
    ] {
        let other = of_text(&s, text, &[read]);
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
    let off = of_text(&s, text, &["-fmason-metadata", "-fno-mason-metadata"]);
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
    ] {
        let other = of_text(&s, text, &[not_read]);
        assert_eq!(plain.config, other.config, "{not_read}");
        assert_eq!(compare(&plain, &other).unit, UnitVerdict::Equal, "{not_read}");
    }
    // Nor the input's name.
    let main = s.write("another-name.cpp", text);
    assert_eq!(plain.config, outcome(&["-std=c++20", &main]).config);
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
    let f = "extern \"C\" { int f(); int g() { return 1; } }\n";
    let texts = [
        f.to_owned(),
        format!("{f}asm(\"nop\");\n"),
        format!("{f}asm(\"nop\"); asm(\"ret\");\n"),
        format!("{f}asm(\"ret\"); asm(\"nop\");\n"),
        // An alias that no row describes.
        format!("{f}#pragma weak h = g\n"),
        format!("{f}#pragma weak i = g\n"),
    ];
    for args in [&[][..], &["-fkiln-decl-extents"]] {
        let all: Vec<UnitOutcome> = texts.iter().map(|t| digest(t, args)).collect();
        for (i, one) in all.iter().enumerate() {
            for (j, two) in all.iter().enumerate() {
                assert_eq!(one.unit == two.unit, i == j, "{}\n{}", texts[i], texts[j]);
                assert_eq!(compare(one, two).unit == UnitVerdict::Equal, i == j);
            }
        }
        // Where the items are is not a fact of the unit.
        let moved = digest(&format!("\n\n  {}", texts[4]), args);
        assert_eq!(moved.unit, all[4].unit);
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
