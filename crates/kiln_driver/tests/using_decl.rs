//! Namespace using-declaration insertions, with pre-edit and applied oracles.

mod scratch;
mod toolchain;

use kiln_ast::decl::DeclKind;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{PlacementReason, UsingDeclPlacement, UsingDeclReason as R};
use std::fs;
use std::path::Path;
use std::process::Command;

const PASTE: &str = "/*paste*/";

fn run<T: Send>(
    path: &Path,
    compat: &str,
    token_table: bool,
    f: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_string_lossy().into_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.pp_record = true;
    opts.decl_extents = true;
    opts.written_refs = true;
    opts.token_table = token_table;
    let report = run_front_end("kiln++", &args, opts, |fe| f(fe)).unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    report.value.unwrap()
}

fn query(fe: &FrontEnd<'_, '_>, file: &str, name: &str) -> Result<UsingDeclPlacement, R> {
    let ast = fe.ast;
    let file = fe.sm.file_ids().find(|&f| fe.sm.file_name(f).ends_with(file)).unwrap();
    let at = u32::try_from(fe.sm.text(file).find(PASTE).unwrap()).unwrap();
    let moved = fe.interner.intern("moved");
    let symbol = fe.interner.intern(name);
    let entity = ast
        .decls
        .ids()
        .find(|&d| {
            let decl = ast.decls.get(d);
            decl.name().as_ident() == Some(symbol)
                && !matches!(decl.kind(), DeclKind::CXXConstructor | DeclKind::CXXDestructor)
                && ast.decls.get(ast.enclosing_namespace(d)).name().as_ident() == Some(moved)
        })
        .unwrap();
    fe.using_decl_admissible(file, at, &[moved], entity)
}

fn check_case(
    test: &str,
    code: &str,
    name: &str,
    check: impl Fn(&FrontEnd<'_, '_>, Result<UsingDeclPlacement, R>) + Sync,
    edited: Oracle,
) {
    let dir = scratch::scratch("using-decl");
    let source = dir.join("main.cpp");
    let applied = dir.join("applied.cpp");
    fs::write(&source, code).unwrap();
    fs::write(&applied, edit(code, name)).unwrap();
    for compat in ["19", "22"] {
        run(&source, compat, true, |fe| check(fe, query(fe, "main.cpp", name)));
        clang(test, &source, compat, Oracle::Exit(0));
        clang(test, &applied, compat, edited);
    }
}

#[derive(Clone, Copy)]
enum Oracle {
    Exit(i32),
    Error(&'static str),
}

/// `test` is the calling test, for its `skipped:` line.
fn clang(test: &str, path: &Path, compat: &str, expect: Oracle) {
    let compiler = format!("clang++-{compat}");
    let exe = path.with_extension("run");
    let output =
        match Command::new(&compiler).arg("-std=c++20").arg(path).arg("-o").arg(&exe).output() {
            Ok(output) => output,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let why = format!("no {compiler} on PATH");
                toolchain::missing(toolchain::REQUIRE_LLVM, test, &why);
                return;
            }
            Err(err) => panic!("could not run {compiler}: {err}"),
        };
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    match expect {
        Oracle::Error(wanted) => assert!(
            !output.status.success() && diagnostics.contains(wanted),
            "{compiler} on {}: {diagnostics}",
            path.display()
        ),
        Oracle::Exit(code) => {
            assert!(output.status.success(), "{compiler} on {}: {diagnostics}", path.display());
            assert_eq!(
                Command::new(exe).status().unwrap().code(),
                Some(code),
                "{}",
                path.display()
            );
        }
    }
}

fn edit(code: &str, name: &str) -> String {
    code.replace(PASTE, &format!("\nusing ::moved::{name};\n"))
}

fn location<'sm>(
    fe: &FrontEnd<'_, 'sm>,
    result: &Result<UsingDeclPlacement, R>,
) -> (&'sm str, u32) {
    let Err(R::UnprovedLookup(loc)) = result else { panic!("{result:?}") };
    let (file, offset) = fe.sm.offset_of(fe.sm.expansion_loc(*loc)).unwrap();
    (fe.sm.file_name(file), offset)
}

#[test]
fn clean_inline_paste_and_use_before_paste_are_certified() {
    // [namespace.def] covers this reopening of an inline namespace.
    let code = "int N = 40; namespace moved { int N = 7; }
        namespace dest { inline namespace version { int unrelated; } }
        namespace dest { inline namespace version { int old = N; /*paste*/ } }
        int main() { return dest::old != 40; }";
    check_case(
        "clean_inline_paste_and_use_before_paste_are_certified",
        code,
        "N",
        |fe, result| {
            let cert = result.unwrap();
            assert_eq!(cert.checked.len(), 3);
            assert!(fe.ast.is_inline_namespace(cert.placement.opening));
        },
        Oracle::Exit(0),
    );
}

#[test]
fn direct_reopening_and_same_signature_conflicts_refuse() {
    // [namespace.udecl]/10–11 governs conflicts in the destination.
    for (name, code) in [
        (
            "N",
            "namespace moved { int N; } namespace dest { /*paste*/ }
            namespace dest { int N; } int main() {}",
        ),
        (
            "pick",
            "namespace moved { int pick(int); } namespace dest { int pick(int); }
            namespace dest { /*paste*/ } int main() {}",
        ),
    ] {
        check_case(
            "direct_reopening_and_same_signature_conflicts_refuse",
            code,
            name,
            |fe, result| {
                let Err(R::Conflict(decl)) = result else { panic!("{result:?}") };
                assert_eq!(
                    fe.ast.decls.get(decl).name().as_ident(),
                    Some(fe.interner.intern(name))
                );
            },
            Oracle::Error("conflict"),
        );
    }
}

#[test]
fn inline_and_using_declaration_conflicts_refuse_as_unproved() {
    // [namespace.udecl]/10–11 governs the existing using-declaration.
    // [namespace.def] governs the inline namespace case.
    for (name, code, edited) in [
        (
            "N",
            "namespace moved { int N = 7; }
            namespace dest { inline namespace v { int N = 40; } }
            namespace dest { /*paste*/ }
            int main() { return dest::N != 40; }",
            Oracle::Error("ambiguous"),
        ),
        (
            "pick",
            "namespace moved { int pick(int) { return 7; } }
            namespace other { int pick(long) { return 40; } }
            namespace dest { using other::pick; }
            namespace dest { /*paste*/ }
            int main() { return dest::pick(0) != 40; }",
            Oracle::Exit(1),
        ),
    ] {
        check_case(
            "inline_and_using_declaration_conflicts_refuse_as_unproved",
            code,
            name,
            |fe, result| {
                let Err(R::UnprovedConflict(decl)) = result else { panic!("{result:?}") };
                assert_eq!(
                    fe.ast.decls.get(decl).name().as_ident(),
                    Some(fe.interner.intern(name))
                );
            },
            edited,
        );
    }
}

#[test]
fn insertion_into_std_refuses() {
    // [namespace.std] governs declarations in std, which language facilities can use.
    let code = "namespace moved { int N = 7; }
        namespace std { /*paste*/ }
        int main() {}";
    check_case(
        "insertion_into_std_refuses",
        code,
        "N",
        |_, result| assert_eq!(result, Err(R::UnsupportedObserver)),
        Oracle::Exit(0),
    );
}

#[test]
fn a_template_observer_can_certify_the_targets_introducing_token() {
    // [temp.dep.candidate] and [temp.point] govern lookup at instantiation.
    // The introduced name occurs only in its own declaration.
    let code = "template<class T> struct Box { T t; };
        namespace moved { int N = 7; }
        namespace dest { /*paste*/ }
        int main() { Box<int> b{0}; return b.t; }";
    check_case(
        "a_template_observer_can_certify_the_targets_introducing_token",
        code,
        "N",
        |fe, result| {
            let cert = result.unwrap();
            assert_eq!(cert.checked, [fe.ast.decls.get(cert.target).loc()]);
        },
        Oracle::Exit(0),
    );
}

#[test]
fn ordinary_lookup_overload_growth_and_ambiguity_refuse_at_the_use() {
    // [basic.scope.scope] and [basic.lookup] describe the effect of a new binding.
    for (name, code, needle, edited) in [
        (
            "N",
            "int N = 40; namespace moved { int N = 7; }
            namespace dest { /*paste*/ int value = N; }
            int main() { return dest::value != 40; }",
            "N; }",
            Oracle::Exit(1),
        ),
        (
            "pick",
            "namespace moved { int pick(int) { return 7; } }
            namespace dest { int pick(long) { return 40; } /*paste*/ int value = pick(0); }
            int main() { return dest::value != 40; }",
            "pick(0)",
            Oracle::Exit(1),
        ),
        (
            "N",
            "namespace moved { int N = 7; } namespace old { int N = 40; }
            namespace dest { /*paste*/ } using namespace old; using namespace dest;
            int main() { return N != 40; }",
            "N != 40",
            Oracle::Error("ambiguous"),
        ),
        (
            "N",
            "namespace moved { int N = 7; }
            namespace old { int N = 40; } namespace dest { using namespace old; /*paste*/ }
            int main() { return dest::N != 40; }",
            "N != 40",
            Oracle::Exit(1),
        ),
    ] {
        check_case(
            "ordinary_lookup_overload_growth_and_ambiguity_refuse_at_the_use",
            code,
            name,
            |fe, result| {
                assert_eq!(location(fe, &result).1 as usize, code.rfind(needle).unwrap());
            },
            edited,
        );
    }
}

#[test]
fn dependent_adl_before_the_insertion_refuses_at_the_pattern() {
    // [basic.lookup.argdep] and [temp.dep.candidate] govern ADL after insertion.
    let code = "namespace old { struct Base {}; }
        namespace dest { struct Tag : old::Base {}; }
        namespace moved { int pick(dest::Tag) { return 7; } }
        template<class T> int call(T t) { return pick(t); }
        namespace dest { /*paste*/ }
        namespace old { int pick(Base) { return 40; } }
        int main() { return call(dest::Tag{}) != 40; }";
    check_case(
        "dependent_adl_before_the_insertion_refuses_at_the_pattern",
        code,
        "pick",
        |fe, result| {
            assert_eq!(location(fe, &result).1 as usize, code.find("pick(t)").unwrap());
        },
        Oracle::Exit(1),
    );
}

#[test]
fn macro_spelling_and_delivered_macro_identifiers_are_checked() {
    // [cpp.replace] governs the spelled and expanded identifiers.
    let code = "namespace moved { int N; }
        #define using typedef
        namespace dest { /*paste*/ }
        #undef using
        int main() {}";
    check_case(
        "macro_spelling_and_delivered_macro_identifiers_are_checked",
        code,
        "N",
        |fe, result| {
            assert_eq!(result, Err(R::MacroSpelling(fe.interner.intern("using"))));
        },
        Oracle::Error("error:"),
    );

    let code = "int N = 40; namespace moved { int N = 7; }
        #define GET() N
        namespace dest { /*paste*/ int value = GET(); }
        int main() { return dest::value != 40; }";
    check_case(
        "macro_spelling_and_delivered_macro_identifiers_are_checked",
        code,
        "N",
        |fe, result| {
            assert_eq!(location(fe, &result).1 as usize, code.rfind("GET()").unwrap());
        },
        Oracle::Exit(1),
    );

    let code = "namespace moved { int N; }
        #define EMPTY()
        namespace dest { EMPTY(/*paste*/) } int main() {}";
    check_case(
        "macro_spelling_and_delivered_macro_identifiers_are_checked",
        code,
        "N",
        |_, result| {
            assert_eq!(result, Err(R::Placement(PlacementReason::InsideMacroInvocation)));
        },
        Oracle::Error("error:"),
    );
}

#[test]
fn unavailable_macro_history_refuses_an_otherwise_valid_insertion() {
    // Under [cpp.include] and [cpp.replace], this position-sensitive invocation
    // begins in a header and ends in the includer, leaving a gap in the history.
    let test = "unavailable_macro_history_refuses_an_otherwise_valid_insertion";
    let dir = scratch::scratch("using-decl-macro-history");
    let source = dir.join("main.cpp");
    let applied = dir.join("applied.cpp");
    let code = r#"namespace moved { int N = 7; }
namespace dest { /*paste*/ }
#define COUNT(arg) (__COUNTER__ + (arg))
constexpr int count =
#include "call.h"
0);
int main() { return count; }
"#;
    fs::write(dir.join("call.h"), "COUNT(\n").unwrap();
    fs::write(&source, code).unwrap();
    fs::write(&applied, edit(code, "N")).unwrap();
    for compat in ["19", "22"] {
        run(&source, compat, true, |fe| {
            let result = query(fe, "main.cpp", "N");
            assert_eq!(result, Err(R::UnknownMacroState(fe.interner.intern("using"))));
        });
        clang(test, &source, compat, Oracle::Exit(0));
        clang(test, &applied, compat, Oracle::Exit(0));
    }
}

#[test]
fn a_header_is_checked_independently_in_each_observer() {
    // [cpp.include] and [basic.scope.scope] make textual include order significant.
    let test = "a_header_is_checked_independently_in_each_observer";
    let dir = scratch::scratch("using-decl-observers");
    let placements = "namespace dest { /*paste*/ }\n";
    let use_header = "namespace dest { int seen = N; }\n";
    let placement = dir.join("placement.h");
    fs::write(&placement, placements).unwrap();
    fs::write(dir.join("use.h"), use_header).unwrap();
    let sources = [("before.cpp", "use.h", "placement.h"), ("after.cpp", "placement.h", "use.h")];
    for (name, first, second) in sources {
        fs::write(dir.join(name), format!("int N = 40; namespace moved {{ int N = 7; }}\n\
             #include \"{first}\"\n#include \"{second}\"\nint main() {{ return dest::seen != 40; }}\n")).unwrap();
    }
    for compat in ["19", "22"] {
        let before = dir.join("before.cpp");
        let after = dir.join("after.cpp");
        run(&before, compat, true, |fe| query(fe, "placement.h", "N")).unwrap();
        run(&after, compat, true, |fe| {
            let (file, offset) = location(fe, &query(fe, "placement.h", "N"));
            assert!(file.ends_with("use.h"), "{file}");
            assert_eq!(offset as usize, use_header.find("N;").unwrap());
        });
        assert_eq!(
            run(&before, compat, false, |fe| query(fe, "placement.h", "N")),
            Err(R::IncompleteObserver)
        );
        clang(test, &before, compat, Oracle::Exit(0));
        clang(test, &after, compat, Oracle::Exit(0));
        fs::write(&placement, edit(placements, "N")).unwrap();
        clang(test, &before, compat, Oracle::Exit(0));
        clang(test, &after, compat, Oracle::Exit(1));
        fs::write(&placement, placements).unwrap();
    }
}

#[test]
fn a_synthesized_range_lookup_is_outside_the_identifier_proof() {
    // [stmt.ranged] and [basic.lookup.argdep] govern the implicit begin lookup.
    let code = "namespace old {
        struct Base { int array[1] = {40}; };
        int *begin(Base &r) { return r.array; }
        int *end(Base &r) { return r.array + 1; }
    }
    namespace dest { struct Range : old::Base {}; }
    namespace moved { int *begin(dest::Range &r) { return r.array + 1; } }
    namespace dest { /*paste*/ }
    int main() {
        int total = 0;
        for (int v : dest::Range{}) total += v;
        return total != 40;
    }";
    check_case(
        "a_synthesized_range_lookup_is_outside_the_identifier_proof",
        code,
        "begin",
        |_, result| {
            assert_eq!(result, Err(R::UnsupportedTarget));
        },
        Oracle::Exit(1),
    );
}

#[test]
fn an_implicit_std_lookup_can_reach_the_destination_through_a_directive() {
    // [dcl.struct.bind] and [namespace.qual] govern the implicit tuple_size lookup.
    let code = "namespace moved {
        template<class T> struct tuple_size { static constexpr int value = 1; };
    }
    namespace dest { /*paste*/ }
    namespace std {
        using namespace dest;
        template<int I, class T> struct tuple_element { using type = int; };
    }
    struct Range { int x = 40; };
    template<int I> int get(Range&&) { return 7; }
    int main() { auto [i] = Range{}; return i != 40; }";
    check_case(
        "an_implicit_std_lookup_can_reach_the_destination_through_a_directive",
        code,
        "tuple_size",
        |_, result| assert_eq!(result, Err(R::UnsupportedTarget)),
        Oracle::Exit(1),
    );
}

#[test]
fn expanded_pragma_operands_refuse_at_the_use() {
    // [cpp.pragma] permits these implementation-defined lookup operands.
    for (pragma, needle) in [
        ("#pragma clang loop unroll_count(Count)", "Count)"),
        (r#"_Pragma("clang loop unroll_count(Count)")"#, "_Pragma"),
    ] {
        let code = format!(
            "namespace moved {{ constexpr int Count = 0; }}
            constexpr int Count = 4;
            namespace dest {{
                /*paste*/
                void f() {{
                    {pragma}
                    for (int i=0; i<4; ++i) {{}}
                }}
            }}
            int main() {{ dest::f(); }}"
        );
        check_case(
            "expanded_pragma_operands_refuse_at_the_use",
            &code,
            "Count",
            |fe, result| {
                assert_eq!(location(fe, &result).1 as usize, code.rfind(needle).unwrap());
            },
            Oracle::Error("must be positive"),
        );
    }

    let code = r#"namespace moved { constexpr int Count = 0; }
    constexpr int Count = 4;
    #define ARG Count
    namespace dest {
        /*paste*/
        #pragma clang attribute push(__attribute__((annotate("tag", 4 / ARG))), apply_to = function)
        void call() {}
        #pragma clang attribute pop
    }
    int main() { dest::call(); }"#;
    check_case(
        "expanded_pragma_operands_refuse_at_the_use",
        code,
        "Count",
        |fe, result| {
            assert_eq!(location(fe, &result).1 as usize, code.rfind("ARG").unwrap());
        },
        Oracle::Error("constant expression"),
    );
}

#[test]
fn earlier_lookup_pragma_operands_refuse_at_the_operand() {
    // Under [cpp.pragma], delayed processing can consult an earlier token.
    for (name, code, operand) in [
        (
            "pick",
            "extern \"C\" int pick() { return 0; }
            #pragma weak pick
            namespace moved { int pick(int) { return 7; } }
            namespace dest { /*paste*/ }
            int main() { return pick(); }",
            "pick\n",
        ),
        (
            "pick",
            "extern \"C\" int pick() { return 0; }
            #pragma redefine_extname pick other_pick
            namespace moved { int pick(int) { return 7; } }
            namespace dest { /*paste*/ }
            int main() { return pick(); }",
            "pick other_pick",
        ),
        (
            "N",
            "namespace moved { int N = 7; }
            namespace dest {
                void f() { int N;
                    #pragma unused(N)
                }
                /*paste*/
            }
            int main() { dest::f(); }",
            "N)",
        ),
    ] {
        check_case(
            "earlier_lookup_pragma_operands_refuse_at_the_operand",
            code,
            name,
            |fe, result| {
                assert_eq!(location(fe, &result).1 as usize, code.find(operand).unwrap());
            },
            Oracle::Exit(0),
        );
    }
}

#[test]
fn the_inserted_spelling_must_precede_any_poisoning() {
    // Under [cpp.pragma], poisoning rejects a subsequently introduced identifier.
    for pragma in ["#pragma GCC poison N", r#"_Pragma("clang poison N")"#] {
        let code = format!(
            "namespace moved {{ int N = 7; }}
            {pragma}
            namespace dest {{ /*paste*/ }}
            int main() {{}}"
        );
        check_case(
            "the_inserted_spelling_must_precede_any_poisoning",
            &code,
            "N",
            |fe, result| {
                let Err(R::PoisonedSpelling(symbol, _)) = result else { panic!("{result:?}") };
                assert_eq!(symbol, fe.interner.intern("N"));
            },
            Oracle::Error("poisoned identifier"),
        );
    }
    let code = "namespace moved { int N = 7; }
        namespace dest { /*paste*/ }
        #pragma GCC poison N
        int main() {}";
    check_case(
        "the_inserted_spelling_must_precede_any_poisoning",
        code,
        "N",
        |_, result| assert!(result.is_ok(), "{result:?}"),
        Oracle::Exit(0),
    );
}
