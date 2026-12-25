//! The targets of a block-scope using-declaration in a function
//! template's body and in its instantiations (`Ast::using_shadows`,
//! WP-6501; [temp.nondep]/1, [namespace.udecl]). A name whose qualifier
//! is not dependent is bound where the template is defined, so an
//! instantiation's targets are the pattern's, whatever is declared after
//! the template; a dependent qualifier is looked up for each
//! specialization. Each test parses a TU and reads the `Ast` alone.

use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ParseOptions, parse_file};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// What `read` gives for the `Ast` of `src`, and the diagnostics.
fn with_ast<R>(src: &str, read: impl FnOnce(&Ast, &SourceManager) -> R) -> (R, Vec<String>) {
    let interner = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let ast = parse_file(&sm, &interner, file, &engine, target, &ParseOptions::default());
    let diags = sink.take().iter().map(|d| d.message.clone()).collect();
    (read(&ast, &sm), diags)
}

/// Each block-scope `Using` in declaration order (a pattern before its
/// instantiations).
fn block_scope(ast: &Ast) -> impl Iterator<Item = DeclId> + '_ {
    ast.decls.ids().filter(|&d| {
        ast.decls.get(d).kind() == DeclKind::Using
            && ast.decls.get(d).ctx().is_some_and(|c| ast.decls.get(c).kind().is_function())
    })
}

/// The targets of each block-scope `Using` of `src`, and the diagnostics.
fn block_usings(src: &str) -> (Vec<Vec<String>>, Vec<String>) {
    with_ast(src, |ast, sm| {
        block_scope(ast)
            .map(|d| ast.using_shadows(d).map(|s| line(ast, sm, ast.strip_shadow(s))).collect())
            .collect()
    })
}

/// `d` as its name and the line it is declared on.
fn line(ast: &Ast, sm: &SourceManager, d: DeclId) -> String {
    let n = ast.decls.get(d);
    let name = n.name().as_ident().map_or("?".to_owned(), |s| ast.symbols().as_str(s).to_owned());
    format!("{name}@{}", sm.line_col(n.loc()).expect("a location").line)
}

/// A later overload is no target of the instantiation; the call and the
/// address see the pattern's one function.
#[test]
fn later_overload_is_no_target() {
    let (usings, diags) = block_usings(
        "namespace d { template <class T> char hv(const T &, int); }\n\
         template <class T> int f(const T &t) { using ::d::hv; auto p = static_cast<int (*)(const T &)>(&hv); return p(t); }\n\
         namespace d { struct L {}; int hv(const L &) { return 7; } }\n\
         int main() { return f(d::L{}); }\n",
    );
    assert_eq!(usings, [["hv@1"], ["hv@1"]]);
    assert_eq!(
        diags,
        [
            "address of overloaded function 'hv' cannot be static_cast to type 'int (*)(const d::L &)'"
        ]
    );
}

/// Two targets in the pattern, five later overloads, two instantiations.
#[test]
fn five_later_overloads() {
    let (usings, diags) = block_usings(
        "namespace d { template <class T> int hv(const T &); int hv(int, int, int); struct L {}; }\n\
         template <class T> int f(const T &t) { using ::d::hv; return hv(t); }\n\
         namespace d { int hv(int); int hv(long); int hv(char); int hv(int, int); int hv(const L &); }\n\
         int main() { return f(d::L{}) + f(1); }\n",
    );
    assert_eq!(diags, [""; 0]);
    assert_eq!(usings.len(), 3);
    assert_eq!(usings[0].len(), 2);
    assert_eq!(usings[1], usings[0]);
    assert_eq!(usings[2], usings[0]);
}

/// A dependent qualifier is looked up for the specialization, which may
/// be declared after the template.
#[test]
fn dependent_qualifier_is_looked_up() {
    let (usings, diags) = block_usings(
        "template <class T> struct B;\n\
         template <class T> int f(T) { using T::x; return (int)x; }\n\
         template <class T> int g(T) { using B<T>::y; return (int)y; }\n\
         template <class... T> int h(T...) { using B<T>::y...; return (int)y; }\n\
         enum class E { x = 5 };\n\
         template <> struct B<E> { enum { y = 6 }; };\n\
         int main() { return f(E::x) + g(E::x) + h(E::x); }\n",
    );
    assert_eq!(diags, [""; 0]);
    assert_eq!(usings, [["x@5"], ["y@6"], ["y@6"]]);
}

/// The unresolved target of a `using_if_exists` that names nothing is the
/// instantiation's own, a declaration of its function, not the pattern's.
#[test]
fn unresolved_target_is_the_instantiations_own() {
    let src = "namespace d {}\n\
               template <class T> int f(T) { using d::later __attribute__((using_if_exists)); return 1; }\n\
               namespace d { int later; }\n\
               int k = f(1);\n";
    let owners = with_ast(src, |ast, _| {
        block_scope(ast)
            .map(|u| {
                let [s] = ast.using_shadows(u).collect::<Vec<_>>()[..] else {
                    panic!("not one target")
                };
                let t = ast.strip_shadow(s);
                assert_eq!(ast.decls.get(t).kind(), DeclKind::UnresolvedUsingIfExists);
                (t, ast.decls.get(t).ctx() == ast.decls.get(u).ctx())
            })
            .collect::<Vec<_>>()
    });
    let ([(pattern, true), (instantiation, true)], []) = (&owners.0[..], &owners.1[..]) else {
        panic!("{owners:?}")
    };
    assert_ne!(pattern, instantiation);
}

/// Reduced from real code: a namespace's combine function names a hash
/// function through a block-scope using-declaration, and another
/// namespace's declarations of the name, all after it, are moved into the
/// first. `extra` is what the second namespace declares besides.
fn moved_pair(combine: &str, extra: &str) -> [Vec<Vec<String>>; 2] {
    ["legacy", "acme"].map(|ns| {
        let (usings, diags) = block_usings(&format!(
            "namespace acme {{\n\
             struct Code {{ int c; constexpr Code(int v) : c(v) {{}} }};\n\
             struct Raw {{ int r = 5; constexpr operator Code() const {{ return Code(r); }} }};\n\
             constexpr int hash_value(const Code &) {{ return 1; }}\n\
             constexpr int hash_value(const char *) {{ return 4; }}\n\
             constexpr int twist(const Code &) {{ return 0; }}\n\
             template <class T> constexpr int combine(const T &v) {{ using ::acme::hash_value; {combine} }}\n\
             }}\n\
             namespace {ns} {{\n\
             struct Token {{ int t; }};\n\
             constexpr int hash_value(const Token &) {{ return 2; }}\n\
             constexpr int twist(const Token &) {{ return 3; }}\n\
             {extra}\n\
             }}\n\
             int main() {{\n\
             int k = acme::combine(acme::Code(3)) * 100 + acme::combine(acme::Raw{{}}) * 10;\n\
             {ns}::Token t{{7}};\n\
             return k + acme::combine(t);\n\
             }}\n"
        ));
        assert_eq!(diags, [""; 0], "{ns}: {combine}");
        usings
    })
}

/// The pattern and its three instantiations have one set, before and after
/// the move, also where the move changes the function a call selects (that
/// difference is in the call's own record).
#[test]
fn moved_declarations_are_no_targets() {
    let template = "template <class T> constexpr int hash_value(const T &) { return 2; }";
    for (combine, sets) in [
        ("return hash_value(v);", 1),
        ("return [&] { return hash_value(v); }();", 1),
        ("return [](const auto &x) { return hash_value(x); }(v);", 1),
        (
            "struct L { static constexpr int f(const T &x) { return hash_value(x); } }; return L::f(v);",
            1,
        ),
        ("using ::acme::twist; return hash_value(v) + twist(Code(1));", 2),
    ] {
        for extra in ["", template] {
            let [before, moved] = moved_pair(combine, extra);
            let one = [
                vec!["hash_value@4".to_owned(), "hash_value@5".to_owned()],
                vec!["twist@6".to_owned()],
            ];
            let want: Vec<_> = one[..sets].iter().cycle().take(4 * sets).cloned().collect();
            assert_eq!(before, want, "{combine}");
            assert_eq!(moved, want, "{combine}");
        }
    }
}
