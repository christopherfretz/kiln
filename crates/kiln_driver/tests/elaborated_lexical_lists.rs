//! WP-5596: the lexical lists of the classes an elaborated-type-specifier first
//! declares (`struct Q *p;`; spec/ast.md §6.1 "Lexical lists").
//!
//! `Ast::lexical_members`, `Ast::lexical_owner`, `Ast::stmt_lexical_decls` and
//! `Ast::stmt_declared_classes` by position and by scope, that the lists the
//! compiler reads are what they were, the predicate for a placed class, and
//! the lists after a precompiled header, a replayed module and a module's
//! declaration image. Every unit also passes `Ast::verify_lexical_lists`.
#![forbid(unsafe_code)]
#![allow(clippy::many_single_char_names, reason = "short names mirror the C++ under test")]

mod scratch;

use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::lexical_lists::{LexicalList, NotRecorded, Unlisted};
use kiln_ast::lexical_text::TextSkip;
use kiln_ast::stmt::StmtKind;
use kiln_ast::{Ast, DeclId, StmtId};
use kiln_driver::env::Environment;
use kiln_driver::front_end::{FirstError, FrontEndOptions, run_front_end};

fn kilnpp() -> Command {
    Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
}

fn name_of(ast: &Ast, d: DeclId) -> String {
    let n = ast.decls.get(d);
    if let Some(sym) = n.name().as_ident() {
        ast.symbols().as_str(sym).to_owned()
    } else {
        format!("<{:?}>", n.kind())
    }
}

/// The lexical members of `c`.
fn lexical(ast: &Ast, c: DeclId) -> impl Iterator<Item = DeclId> + '_ {
    ast.lexical_members(c).unwrap()
}

/// Every statement of the unit.
fn stmt_ids(ast: &Ast) -> impl Iterator<Item = StmtId> {
    (1..=ast.stmts.len() as u32).map(StmtId::new)
}

fn names_of(ast: &Ast, ds: impl IntoIterator<Item = DeclId>) -> Vec<String> {
    ds.into_iter().map(|d| name_of(ast, d)).collect()
}

/// The faults of `ast`'s lexical lists (`Ast::verify_lexical_lists`), with the
/// names of the classes.
fn check_single_lexical_list(ast: &Ast) -> Vec<String> {
    ast.verify_lexical_lists().into_iter().map(|f| ast.describe_lexical_list_fault(f)).collect()
}

/// The options of a front end that compares every class with the text, as
/// under `KILN_VERIFY_LEXICAL_LISTS`.
fn checked() -> FrontEndOptions {
    static ENVIRONMENT: LazyLock<Environment> = LazyLock::new(|| {
        let check = ("KILN_VERIFY_LEXICAL_LISTS".into(), "1".into());
        Environment::fixed(std::env::vars_os().chain([check]))
    });
    let mut options = FrontEndOptions::default();
    options.environment = ENVIRONMENT.clone();
    options
}

fn parse_cpp<T: Send>(
    name: &str,
    src: &str,
    extra: &[&str],
    f: impl FnOnce(&Ast) -> T + Send,
) -> T {
    let d = scratch::scratch(name);
    let path = d.join("t.cpp");
    std::fs::write(&path, src).unwrap();
    let mut args: Vec<String> = vec![
        "--target=x86_64-unknown-linux-gnu".into(),
        "-std=c++23".into(),
        "-fsyntax-only".into(),
        "-w".into(),
    ];
    args.extend(extra.iter().map(|&s| s.to_owned()));
    args.push(path.to_str().unwrap().to_owned());
    let rep = run_front_end("kiln++", &args, checked(), |fe| {
        let viols = check_single_lexical_list(fe.ast);
        assert!(viols.is_empty(), "{name}: single-list violations:\n{viols:#?}");
        f(fe.ast)
    })
    .unwrap();
    assert_eq!(rep.errors, 0, "{name}: parse errors: {:?}", rep.first_error);
    rep.value.unwrap()
}

fn find_fn_body(ast: &Ast, name: &str) -> StmtId {
    let f = ast
        .decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind().is_function()
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
                && ast.decls.function(d).and_then(|fd| fd.body).is_some()
        })
        .unwrap_or_else(|| panic!("function {name} not found"));
    ast.decls.function(f).unwrap().body.unwrap()
}

fn find_decl(ast: &Ast, kind: DeclKind, name: &str) -> DeclId {
    ast.decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == kind
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .unwrap_or_else(|| panic!("{kind:?} {name} not found"))
}

fn compound_children(ast: &Ast, s: StmtId) -> Vec<StmtId> {
    ast.lists.iter::<StmtId>(ast.stmts.compound_body(s)).collect()
}

fn decl_stmt_names(ast: &Ast, s: StmtId) -> Vec<String> {
    assert_eq!(ast.stmts.get(s).kind(), StmtKind::DeclStmt);
    names_of(ast, ast.stmt_lexical_decls(s).unwrap())
}

#[test]
fn block_decl_stmts_and_creation_order() {
    // 1. Simple variable declaration: Q, p
    parse_cpp("r1_simple", "void f() { struct Q *p; }\n", &[], |ast| {
        let stmts = compound_children(ast, find_fn_body(ast, "f"));
        assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["Q", "p"]);
        assert_eq!(ast.all_stmt_declared_classes().count(), 0);
    });

    // 2. Twin with prior `struct Q;`: p only
    parse_cpp("r1_prior", "struct Q; void f() { struct Q *p; }\n", &[], |ast| {
        let stmts = compound_children(ast, find_fn_body(ast, "f"));
        assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["p"]);
    });

    // 3. Multi-declarator: Q, p, q
    parse_cpp("r1_multi", "void f() { struct Q *p, *q; }\n", &[], |ast| {
        let stmts = compound_children(ast, find_fn_body(ast, "f"));
        assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["Q", "p", "q"]);
    });

    // 4. Typedef & using alias: Q, T | R, U
    parse_cpp(
        "r1_typedef_using",
        "void f() { typedef struct Q *T; using U = struct R *; }\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["Q", "T"]);
            assert_eq!(decl_stmt_names(ast, stmts[1]), vec!["R", "U"]);
        },
    );

    // 5. Block-scope function declaration parameter: P, g
    parse_cpp("r1_block_fn_param", "void f() { void g(struct P *); }\n", &[], |ast| {
        let stmts = compound_children(ast, find_fn_body(ast, "f"));
        assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["P", "g"]);
    });

    // 6. Creation order in initializers: `int n = sizeof(struct Q *);` -> n, Q
    //    and `struct Q *p = (struct R *)0, *q;` -> Q, p, R, q
    parse_cpp(
        "r1_init_creation_order",
        "void f() { int n = sizeof(struct Q *); }\n\
         void g() { struct A *p = (struct A *)(struct B *)0, *q; }\n",
        &[],
        |ast| {
            let fs = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(decl_stmt_names(ast, fs[0]), vec!["n", "Q"]);
            let gs = compound_children(ast, find_fn_body(ast, "g"));
            assert_eq!(decl_stmt_names(ast, gs[0]), vec!["A", "p", "B", "q"]);
        },
    );

    // 7. `for` init-statement: Q, p
    parse_cpp(
        "r1_for_init",
        "int f() { for (struct Q *p = nullptr; p;) return 1; return 0; }\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            let init = ast.stmts.loop_data(stmts[0]).init.expect("for init");
            assert_eq!(decl_stmt_names(ast, init), vec!["Q", "p"]);
            assert_eq!(ast.all_stmt_declared_classes().count(), 0);
        },
    );

    // 8. Redeclaration chain across two statements: first [Q1, p], second [Q2, x] with prev(Q2)==Q1
    parse_cpp(
        "r1_redecl_chain",
        "void f() { struct Q *p; struct Q { int v; } x; p = &x; }\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            let d1: Vec<DeclId> = ast.stmt_lexical_decls(stmts[0]).unwrap().collect();
            let d2: Vec<DeclId> = ast.stmt_lexical_decls(stmts[1]).unwrap().collect();
            assert_eq!(names_of(ast, d1.iter().copied()), vec!["Q", "p"]);
            assert_eq!(names_of(ast, d2.iter().copied()), vec!["Q", "x"]);
            assert_eq!(ast.prev(d2[0]), Some(d1[0]));
        },
    );

    // 9. Macro expansion inside DeclStmt
    parse_cpp("r1_macro", "#define DECL struct Q *p;\nvoid f() { DECL }\n", &[], |ast| {
        let stmts = compound_children(ast, find_fn_body(ast, "f"));
        assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["Q", "p"]);
    });
}

#[test]
#[allow(clippy::too_many_lines)]
fn class_bodies_delayed_parts_local_class_and_friends() {
    // 1. Out-of-namespace class definition: members(N) = [Y, p], owner(Y) = N, ctx(Y) = legacy
    parse_cpp(
        "r2_out_of_ns",
        "namespace legacy { struct A { struct N; }; }\n\
         struct legacy::A::N { struct Y *p; };\n",
        &[],
        |ast| {
            let legacy = find_decl(ast, DeclKind::Namespace, "legacy");
            let n_def = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && name_of(ast, d) == "N"
                        && ast.definition(d) == Some(d)
                })
                .expect("N def");
            let y = find_decl(ast, DeclKind::CXXRecord, "Y");
            assert_eq!(names_of(ast, lexical(ast, n_def)), vec!["Y", "p"]);
            assert_eq!(ast.lexical_owner(y), Ok(Some(n_def)));
            assert_eq!(ast.decls.get(y).ctx(), Some(legacy));
            assert!(!lexical(ast, legacy).any(|m| m == y));
        },
    );

    // 2. Twin with prior `struct Y;` in namespace: nothing new in N
    parse_cpp(
        "r2_prior_in_ns",
        "namespace legacy { struct Y; struct A { struct N; }; }\n\
         struct legacy::A::N { struct Y *p; };\n",
        &[],
        |ast| {
            let n_def = ast
                .decls
                .ids()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && name_of(ast, d) == "N"
                        && ast.definition(d) == Some(d)
                })
                .expect("N def");
            assert_eq!(names_of(ast, lexical(ast, n_def)), vec!["p"]);
        },
    );

    // 3. In-namespace class body: members(N) = [a, Y, p] and [R, P, h]
    parse_cpp(
        "r2_in_ns",
        "namespace n { struct N { int a; struct Y *p; struct R *h(struct P *); }; }\n",
        &[],
        |ast| {
            let n = find_decl(ast, DeclKind::CXXRecord, "N");
            assert_eq!(names_of(ast, lexical(ast, n)), vec!["a", "Y", "p", "R", "P", "h"]);
        },
    );

    // 4. Delayed class parts (default arg, noexcept, NSDMI): appended after members in replay order
    parse_cpp(
        "r2_delayed_parts",
        "struct N {\n\
           int a;\n\
           void g(struct Q * = (struct Q *)(struct R *)0) noexcept(sizeof(struct S *) > 0);\n\
           int x = sizeof(struct T *);\n\
         };\n",
        &[],
        |ast| {
            let n = find_decl(ast, DeclKind::CXXRecord, "N");
            assert_eq!(names_of(ast, lexical(ast, n)), vec!["a", "Q", "g", "x", "R", "S", "T"]);
            for nm in ["Q", "R", "S", "T"] {
                let tag = find_decl(ast, DeclKind::CXXRecord, nm);
                assert_eq!(ast.lexical_owner(tag), Ok(Some(n)));
            }
            for nm in ["Q", "R", "T"] {
                let tag = find_decl(ast, DeclKind::CXXRecord, nm);
                assert_eq!(ast.decls.get(tag).ctx(), Some(ast.tu));
            }
        },
    );

    // 5. Local class member: DeclStmt = [L], members(L) = [Q, g], owner(Q) = L, ctx(Q) = f
    parse_cpp(
        "r2_local_class",
        "void f() { struct L { void g(struct Q *); }; struct Q { int v; } x; }\n",
        &[],
        |ast| {
            let f = find_decl(ast, DeclKind::Function, "f");
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            let l = find_decl(ast, DeclKind::CXXRecord, "L");
            assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["L"]);
            assert_eq!(names_of(ast, lexical(ast, l)), vec!["Q", "g"]);
            let q1 = lexical(ast, l).next().unwrap();
            assert_eq!(ast.lexical_owner(q1), Ok(Some(l)));
            assert_eq!(ast.decls.get(q1).ctx(), Some(f));
            let d2: Vec<DeclId> = ast.stmt_lexical_decls(stmts[1]).unwrap().collect();
            assert_eq!(names_of(ast, d2.iter().copied()), vec!["Q", "x"]);
            assert_eq!(ast.prev(d2[0]), Some(q1));
        },
    );

    // 6. Friend declaration stays unchanged (`FriendKind::Undeclared`, not a
    //    regular non-friend elaborated member, and not duplicated into ns).
    parse_cpp(
        "r2_friend_unchanged",
        "namespace n { struct N { friend struct Y; int a; }; }\n",
        &[],
        |ast| {
            let ns = find_decl(ast, DeclKind::Namespace, "n");
            let y = find_decl(ast, DeclKind::CXXRecord, "Y");
            assert_eq!(ast.decls.get(y).misc().friend(), kiln_ast::decl::FriendKind::Undeclared);
            assert!(!lexical(ast, ns).any(|m| m == y));
        },
    );
}

#[test]
fn namespace_scope_creation_order() {
    parse_cpp(
        "r3_ns_order",
        "namespace n {\n\
           void g(struct P *);\n\
           struct R *h();\n\
           int x = sizeof(struct Q *);\n\
           auto lam = [](struct S *) -> struct T * { return nullptr; };\n\
         }\n",
        &[],
        |ast| {
            let ns = find_decl(ast, DeclKind::Namespace, "n");
            let user_names: Vec<String> = lexical(ast, ns)
                .filter(|&m| !ast.decls.get(m).has(DeclFlags::IMPLICIT))
                .map(|m| name_of(ast, m))
                .collect();
            assert_eq!(user_names, vec!["P", "g", "R", "h", "x", "Q", "lam", "S", "T"]);
        },
    );
}

#[test]
fn non_decl_stmt_innermost_attachment() {
    // 1. if condition
    parse_cpp(
        "r4_if_cond",
        "int f(void *v) { if (struct Q *p = static_cast<struct Q *>(v)) return p != nullptr; return 0; }\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(ast.stmts.get(stmts[0]).kind(), StmtKind::IfStmt);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[0]).unwrap()), vec!["Q"]);
            let all: Vec<(StmtId, String)> =
                ast.all_stmt_declared_classes().map(|(s, d)| (s, name_of(ast, d))).collect();
            assert_eq!(all, vec![(stmts[0], "Q".to_owned())]);
        },
    );

    // 2. return statement, expr statement, nested innermost statement
    parse_cpp(
        "r4_return_expr_nested",
        "int f(bool b) {\n\
           (void)sizeof(struct A *);\n\
           if (b) { return (struct B *)0 == 0; }\n\
           return (struct C *)0 == 0;\n\
         }\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[0]).unwrap()), vec!["A"]);
            // Outer IfStmt and its CompoundStmt must NOT claim B; inner ReturnStmt owns B.
            assert_eq!(ast.stmt_declared_classes(stmts[1]).unwrap().count(), 0);
            let then_block = ast.stmts.if_data(stmts[1]).then.expect("if then");
            assert_eq!(ast.stmt_declared_classes(then_block).unwrap().count(), 0);
            let inner_ret = compound_children(ast, then_block)[0];
            assert_eq!(ast.stmts.get(inner_ret).kind(), StmtKind::ReturnStmt);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(inner_ret).unwrap()), vec!["B"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[2]).unwrap()), vec!["C"]);
        },
    );

    // 3. while, for cond+inc, range-for, catch, ctor mem-initializer
    parse_cpp(
        "r4_control_catch_ctor",
        "struct C { int x; C() : x(sizeof(struct M *)) {} };\n\
         void f() {\n\
           while (struct W *w = nullptr) {}\n\
           for (; struct Fc *c = nullptr; (void)(struct Fi *)0) {}\n\
           for (struct Fr *r : *(struct Fr *(*)[1])0) {}\n\
           try {} catch (struct E **e) {}\n\
         }\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[0]).unwrap()), vec!["W"]);
            assert_eq!(
                names_of(ast, ast.stmt_declared_classes(stmts[1]).unwrap()),
                vec!["Fc", "Fi"]
            );
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[2]).unwrap()), vec!["Fr"]);
            let catch_stmt =
                ast.lists.iter::<StmtId>(ast.stmts.try_handlers(stmts[3])).next().unwrap();
            assert_eq!(names_of(ast, ast.stmt_declared_classes(catch_stmt).unwrap()), vec!["E"]);
        },
    );
}

#[test]
fn templates_instantiations_unchanged_and_pattern_listed() {
    let src = r"
template<class T> struct N { struct Y *p; int a; };
N<int> n1;
N<double> n2;

template<class T> struct M {
    void m() {
        struct Mq *p;
        (void)(struct Mr *)0;
        (void)p;
    }
    void m_inst() {
        struct Md { int v; } d;
        (void)d;
    }
};

template<class T> void f() {
    struct Q *p;
    struct Q { int v; } x;
    p = &x;
}
void call_f() {
    f<int>();
    f<double>();
    M<int>().m_inst();
    auto gl = [](auto v) {
        struct Gq *p;
        (void)p;
        (void)v;
        return (struct Gr *)0;
    };
    (void)gl(1);
    (void)gl(2.0);
}
";
    parse_cpp("templates", src, &[], |ast| {
        let ct = find_decl(ast, DeclKind::ClassTemplate, "N");
        let pat = ast.template_info(ct).and_then(|t| t.pattern).unwrap();
        assert_eq!(names_of(ast, lexical(ast, pat)), vec!["Y", "p", "a"]);

        // Inspect instantiations of `f<T>`: check whether `p`'s pointee record
        // and `x`'s record match in each specialization, and pin that each
        // instantiated `DeclStmt` did not duplicate the reference-only tag.
        let ft = find_decl(ast, DeclKind::FunctionTemplate, "f");
        let mut specs = 0;
        for &s in ast.templates.specs_of(ft) {
            let Some(body) = ast.decls.function(s).and_then(|fd| fd.body) else { continue };
            let stmts = compound_children(ast, body);
            assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["p"]);
            assert_eq!(decl_stmt_names(ast, stmts[1]), vec!["Q", "x"]);
            let p_decl = ast.stmt_lexical_decls(stmts[0]).unwrap().next().unwrap();
            let d2: Vec<DeclId> = ast.stmt_lexical_decls(stmts[1]).unwrap().collect();
            let x_decl = d2[1];
            let p_ty = ast.decls.get(p_decl).ty().unwrap();
            let p_pointee = ast.types.pointee(p_ty).and_then(|t| ast.types.as_record(t));
            let x_rec = ast.decls.get(x_decl).ty().and_then(|t| ast.types.as_record(t));
            eprintln!(
                "f spec #{specs}: p_pointee={p_pointee:?} x_rec={x_rec:?} same_first={}",
                p_pointee.map(|a| ast.first(a)) == x_rec.map(|b| ast.first(b))
            );
            assert_eq!(
                p_pointee.map(|a| ast.first(a)),
                x_rec.map(|b| ast.first(b)),
                "p and x in f<T> instantiation share the same record entity"
            );
            specs += 1;
        }
        assert_eq!(specs, 2);
    });
}

#[test]
fn union_enum_lambdas_and_extended_stmt_positions() {
    // Unions and opaque enums at block and class scope.
    parse_cpp(
        "union_enum",
        "void f() {\n\
           union U *u;\n\
           enum E : int;\n\
           enum E *ep;\n\
           enum class SC : int;\n\
           (void)u; (void)ep;\n\
         }\n\
         struct C {\n\
           union V *v;\n\
           enum CE : int;\n\
           enum CE *cep;\n\
         };\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["U", "u"]);
            assert_eq!(decl_stmt_names(ast, stmts[1]), vec!["E"]);
            assert_eq!(decl_stmt_names(ast, stmts[2]), vec!["ep"]);
            assert_eq!(decl_stmt_names(ast, stmts[3]), vec!["SC"]);
            let c = find_decl(ast, DeclKind::CXXRecord, "C");
            assert_eq!(names_of(ast, lexical(ast, c)), vec!["V", "v", "CE", "cep"]);
        },
    );

    // Lambdas in block scope and in class NSDMI.
    parse_cpp(
        "lambdas_block_and_nsdmi",
        "void f() {\n\
           auto l = [](struct Lp *p) -> struct Lr * { (void)p; (void)(struct Lb *)0; return nullptr; };\n\
           (void)l;\n\
         }\n\
         struct C {\n\
           int x = [](struct Np *p) -> struct Nr * { (void)p; (void)(struct Nb *)0; return nullptr; }(nullptr) == nullptr;\n\
         };\n",
        &[],
        |ast| {
            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(decl_stmt_names(ast, stmts[0]), vec!["l", "Lp", "Lr"]);
            let c = find_decl(ast, DeclKind::CXXRecord, "C");
            let user_c: Vec<String> = lexical(ast, c)
                .filter(|&m| !ast.decls.get(m).has(DeclFlags::IMPLICIT))
                .map(|m| name_of(ast, m))
                .collect();
            assert_eq!(user_c, vec!["x", "Np", "Nr"]);
        },
    );

    // Remaining non-DeclStmt positions: alignof, typeid, new, template argument,
    // switch cond, noexcept/requires, trailing return type, nested blocks, macro.
    parse_cpp(
        "r4_extended",
        "#define CAST_MACRO (void)(struct MacroR4 *)0\n\
         namespace std { class type_info { public: virtual ~type_info(); }; }\n\
         template<class T> struct Box {};\n\
         auto tr() -> struct Tr * { return nullptr; }\n\
         void f(int k) {\n\
           (void)alignof(struct Al *);\n\
           (void)typeid(struct Ti *);\n\
           (void)new struct Nw *;\n\
           (void)sizeof(Box<struct Ta *>);\n\
           switch (int s = sizeof(struct Sw *)) { default: (void)s; break; }\n\
           (void)noexcept(sizeof(struct Nx *) > 0);\n\
           (void)requires { sizeof(struct Rq *); };\n\
           if (k) { { (void)(struct Deep *)0; } }\n\
           CAST_MACRO;\n\
         }\n",
        &[],
        |ast| {
            let tu_names: Vec<String> = lexical(ast, ast.tu)
                .filter(|&m| !ast.decls.get(m).has(DeclFlags::IMPLICIT))
                .map(|m| name_of(ast, m))
                .collect();
            let tr_pos = tu_names.iter().position(|n| n == "Tr").unwrap();
            let fn_pos = tu_names.iter().position(|n| n == "tr").unwrap();
            assert!(tr_pos < fn_pos, "Tr must precede tr in TU members: {tu_names:?}");

            let stmts = compound_children(ast, find_fn_body(ast, "f"));
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[0]).unwrap()), vec!["Al"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[1]).unwrap()), vec!["Ti"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[2]).unwrap()), vec!["Nw"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[3]).unwrap()), vec!["Ta"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[4]).unwrap()), vec!["Sw"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[5]).unwrap()), vec!["Nx"]);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(stmts[6]).unwrap()), vec!["Rq"]);
            // Deep must be attached to the innermost ExprStmt, not the IfStmt or blocks.
            assert_eq!(ast.stmt_declared_classes(stmts[7]).unwrap().count(), 0);
            let outer_block = ast.stmts.if_data(stmts[7]).then.unwrap();
            let inner_block = compound_children(ast, outer_block)[0];
            let deep_stmt = compound_children(ast, inner_block)[0];
            assert_eq!(ast.stmt_declared_classes(outer_block).unwrap().count(), 0);
            assert_eq!(ast.stmt_declared_classes(inner_block).unwrap().count(), 0);
            assert_eq!(names_of(ast, ast.stmt_declared_classes(deep_stmt).unwrap()), vec!["Deep"]);
            assert_eq!(
                names_of(ast, ast.stmt_declared_classes(stmts[8]).unwrap()),
                vec!["MacroR4"]
            );
        },
    );
}

#[test]
fn c_mode_block_and_prototype_scope() {
    let d = scratch::scratch("c_mode_wp5596");
    let path = d.join("t.c");
    std::fs::write(
        &path,
        "void g(struct P *p);\nvoid f(void) { struct Q *q; (void)sizeof(struct R *); }\n",
    )
    .unwrap();
    let args: Vec<String> = vec![
        "--target=x86_64-unknown-linux-gnu".into(),
        "-std=c17".into(),
        "-fsyntax-only".into(),
        "-w".into(),
        path.to_str().unwrap().to_owned(),
    ];
    let rep = run_front_end("kiln", &args, checked(), |fe| {
        let viols = check_single_lexical_list(fe.ast);
        assert!(viols.is_empty(), "C mode violations:\n{viols:#?}");
        let p = find_decl(fe.ast, DeclKind::CXXRecord, "P");
        assert!(lexical(fe.ast, fe.ast.tu).any(|m| m == p));
        let stmts = compound_children(fe.ast, find_fn_body(fe.ast, "f"));
        assert_eq!(decl_stmt_names(fe.ast, stmts[0]), vec!["Q", "q"]);
        assert_eq!(names_of(fe.ast, fe.ast.stmt_declared_classes(stmts[1]).unwrap()), vec!["R"]);
    })
    .unwrap();
    assert_eq!(rep.errors, 0, "C mode errors: {:?}", rep.first_error);
}

/// In C the compiler's lists hold a tag in the struct or enumeration it is
/// written in, inside a function too: nothing is placed there.
#[test]
fn c_structs_and_enumerations_list_their_tags_themselves() {
    let d = scratch::scratch("c_members_wp5596");
    let path = d.join("t.c");
    let src = "struct A { struct Q1 *a; void (*f)(struct Q2 *); };\n\
               void f(void) {\n\
                 struct B { struct Q3 *a; enum E { X = sizeof(struct Q4 *) } e; } b;\n\
                 enum G { Y = sizeof(struct Q5 *) };\n\
               }\n";
    std::fs::write(&path, src).unwrap();
    let args = ["--target=x86_64-unknown-linux-gnu", "-std=c17", "-fsyntax-only", "-w"];
    let args: Vec<String> =
        args.iter().copied().chain([path.to_str().unwrap()]).map(str::to_owned).collect();
    let rep = run_front_end("kiln", &args, checked(), |fe| {
        let ast = fe.ast;
        assert_eq!(check_single_lexical_list(ast), Vec::<String>::new());
        assert_eq!(ast.changed_lexical_lists(), []);
        let of = |kind, name| names_of(ast, lexical(ast, find_decl(ast, kind, name)));
        assert_eq!(of(DeclKind::CXXRecord, "A"), ["Q1", "a", "Q2", "f"]);
        assert_eq!(of(DeclKind::CXXRecord, "B"), ["Q3", "a", "E", "e"]);
        assert_eq!(of(DeclKind::Enum, "E"), ["Q4", "X"]);
        assert_eq!(of(DeclKind::Enum, "G"), ["Q5", "Y"]);
        let stmts = compound_children(ast, find_fn_body(ast, "f"));
        assert_eq!(decl_stmt_names(ast, stmts[0]), ["B", "b"]);
        assert_eq!(decl_stmt_names(ast, stmts[1]), ["G"]);
    })
    .unwrap();
    assert_eq!(rep.errors, 0, "{:?}", rep.first_error);
}

/// The lists hold in a unit with errors: a class defined where none may be, a
/// qualified name of no class, a friend enumeration, and the classes of a statement dropped after an error, which the statement
/// around it lists.
#[test]
fn an_erroneous_unit_has_single_lists_too() {
    let d = scratch::scratch("erroneous_wp5596");
    let lists = |src: &str| {
        let path = d.join("t.cpp");
        std::fs::write(&path, src).unwrap();
        let args = ["--target=x86_64-unknown-linux-gnu", "-std=c++20", "-fsyntax-only", "-w"];
        let args: Vec<String> =
            args.iter().copied().chain([path.to_str().unwrap()]).map(str::to_owned).collect();
        let rep = run_front_end("kiln++", &args, checked(), |fe| {
            let ast = fe.ast;
            assert_eq!(check_single_lexical_list(ast), Vec::<String>::new(), "{src}");
            let tag = |k: DeclKind| matches!(k, DeclKind::CXXRecord | DeclKind::Enum);
            let q =
                ast.decls.ids().find(|&d| tag(ast.decls.get(d).kind()) && name_of(ast, d) == "Q");
            let owner = ast.lexical_owner(q.unwrap());
            let side: Vec<String> = ast
                .all_stmt_declared_classes()
                .map(|(s, d)| format!("{:?} {}", ast.stmts.get(s).kind(), name_of(ast, d)))
                .collect();
            (owner.unwrap().map(|o| name_of(ast, o)), side)
        })
        .unwrap();
        assert_ne!(rep.errors, 0, "{src}");
        rep.value.unwrap()
    };
    for in_class in [
        "struct S { void g() noexcept(sizeof(struct Q { int x; })); };",
        "struct S { struct ::Q *p; };",
        "void f() { struct S { friend enum Q; }; }",
    ] {
        assert_eq!(lists(in_class), (Some("S".to_owned()), vec![]), "{in_class}");
    }
    let in_lambda = lists("int l = [] { struct Q *; return 1; }();");
    let body = vec!["CompoundStmt Q".to_owned()];
    assert_eq!(in_lambda, (Some("<CXXMethod>".to_owned()), body), "the body of the lambda");
    for dropped in [
        "int n = ({ struct Q *; 1; });",
        "if (struct Q *p = ) ;",
        "sizeof(struct Q *) = ;",
        "alignas(sizeof(struct Q *))",
        "try { } catch (struct Q *p)",
        "for (struct Q *p : ) ;",
        "struct Q *;",
        "asm(\"\" : \"r\"(sizeof(struct Q *)) ;",
    ] {
        let want = (Some("f".to_owned()), vec!["CompoundStmt Q".to_owned()]);
        assert_eq!(lists(&format!("void f() {{ {dropped} }}")), want, "{dropped}");
    }
    let (_, no_body) = lists("struct S { S(); int a; }; S::S() : a(sizeof(struct Q *));");
    assert_eq!(no_body, ["CompoundStmt Q"], "the initializers of a constructor without a body");
}

/// Precompiles `h.h` of `d`, restores its snapshot, parses `body` after it and
/// runs `f` on the result.
fn after_pch<T>(d: &Path, body: &str, f: impl FnOnce(&Ast) -> T) -> T {
    let pre_args = vec![
        "--target=x86_64-unknown-linux-gnu".to_owned(),
        "-std=c++23".to_owned(),
        "-fkiln-pch-snapshot".to_owned(),
        "-x".to_owned(),
        "c++-header".to_owned(),
        d.join("h.h").to_str().unwrap().to_owned(),
        "-o".to_owned(),
        d.join("h.pch").to_str().unwrap().to_owned(),
    ];
    let code = kiln_driver::run(
        &pre_args,
        kiln_driver::Io {
            stdout: Box::new(std::io::sink()),
            stderr: kiln_driver::SharedWriter::new(std::io::sink()),
            stdin: Box::new(std::io::empty()),
        },
    );
    assert_eq!(code, 0, "pch build failed");

    let pch_bytes = std::fs::read(d.join("h.pch")).unwrap();
    let lay = kiln_driver::pch_fuzz::layout(&pch_bytes).expect("pch layout");
    let section = &pch_bytes[lay.snapshot().expect("snapshot section")];
    let roots_start =
        kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;
    let mut reader = kiln_snap::Reader::new(&section[roots_start..]);
    let sm: kiln_source::SourceManager = reader.get().expect("SourceManager");
    let interner: std::sync::Arc<kiln_source::symbol::Interner> = reader.get().expect("Interner");
    let mut engine = kiln_diag::DiagEngine::new(
        &sm,
        &kiln_diag::DiagOptions::default(),
        kiln_diag::MemorySink::new(),
    );
    engine.snap_restore(&mut reader).expect("DiagEngine");
    let pp_opts = kiln_pp::PpOptions::new(kiln_lex::Std::Cxx23);
    let mut pp = kiln_pp::Preprocessor::new(&sm, &engine, &interner, pp_opts);
    pp.snap_restore(&mut reader).expect("Preprocessor");
    let popts = kiln_parse::ParseOptions { std: kiln_lex::Std::Cxx23, ..Default::default() };
    let target = kiln_sema::target::Target::from_triple("x86_64-unknown-linux-gnu").unwrap();
    let mut sema = kiln_parse::new_sema(
        std::sync::Arc::clone(&interner),
        &engine,
        target.clone(),
        &popts,
        kiln_parse::ConstexprLimits::default(),
    );
    sema.snap_restore(&mut reader).expect("Sema");
    let main_id = sm.add_virtual(&d.join("t.cpp").to_string_lossy(), body.to_owned()).unwrap();
    pp.enter_next_main_file(main_id).unwrap();
    let (tu, _) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
    assert_eq!(engine.error_count(), 0, "pch restored errors");
    f(&tu.ast)
}

#[test]
#[allow(clippy::too_many_lines)]
fn pch_snapshot_preserves_stmt_declared_classes_and_lists() {
    let hdr = r"
namespace legacy { struct A { struct N; }; }
struct legacy::A::N { struct Y *p; };
inline int h_fn(void *v) {
    struct Q *q;
    if (struct I *i = static_cast<struct I *>(v)) return (struct R *)0 == 0;
    return 0;
}
";
    let body = "int main() { return h_fn(nullptr); }\n";
    let d = scratch::scratch("pch_wp5596");
    std::fs::write(d.join("h.h"), hdr).unwrap();
    std::fs::write(d.join("t.cpp"), body).unwrap();
    std::fs::write(d.join("textual.cpp"), format!("#include \"h.h\"\n{body}")).unwrap();

    let summarize = |ast: &Ast| -> (Vec<String>, Vec<String>, Vec<String>, Vec<String>) {
        let viols = check_single_lexical_list(ast);
        assert!(viols.is_empty(), "single-list violations:\n{viols:#?}");
        let n_def = ast
            .decls
            .ids()
            .find(|&id| {
                ast.decls.get(id).kind() == DeclKind::CXXRecord
                    && name_of(ast, id) == "N"
                    && ast.definition(id) == Some(id)
            })
            .unwrap();
        let class_m = names_of(ast, lexical(ast, n_def));
        let stmts = compound_children(ast, find_fn_body(ast, "h_fn"));
        let decl_s = decl_stmt_names(ast, stmts[0]);
        let side: Vec<String> =
            ast.all_stmt_declared_classes().map(|(_, id)| name_of(ast, id)).collect();
        let owners = ast
            .decls
            .ids()
            .filter(|&d| {
                let n = ast.decls.get(d);
                n.kind() == DeclKind::CXXRecord && !n.has(DeclFlags::IMPLICIT)
            })
            .map(|d| {
                let owner = ast.lexical_owner(d).unwrap().unwrap();
                let placed = if ast.is_lexically_placed_tag(d) { " placed" } else { "" };
                format!("{} in {}{placed}", name_of(ast, d), name_of(ast, owner))
            })
            .collect();
        (class_m, decl_s, side, owners)
    };

    let r_restored = after_pch(&d, body, summarize);

    let textual_args = vec![
        "--target=x86_64-unknown-linux-gnu".to_owned(),
        "-std=c++23".to_owned(),
        "-fsyntax-only".to_owned(),
        d.join("textual.cpp").to_str().unwrap().to_owned(),
    ];
    let r_textual =
        run_front_end("kiln++", &textual_args, checked(), |fe| summarize(fe.ast)).unwrap();
    assert_eq!(r_textual.errors, 0, "textual errors: {:?}", r_textual.first_error);
    let r_textual = r_textual.value.expect("textual value");

    assert_eq!(r_restored, r_textual);
    assert_eq!(r_restored.0, vec!["Y", "p"]);
    assert_eq!(r_restored.1, vec!["Q", "q"]);
    assert_eq!(r_restored.2, vec!["R", "I"]);
    let owners = [
        "A in legacy",
        "N in A",
        "N in <TranslationUnit>",
        "Y in N placed",
        "Q in h_fn placed",
        "I in h_fn placed",
        "R in h_fn placed",
    ];
    assert_eq!(r_restored.3, owners);
}

/// The headers of the C++ standard library and of the C library.
const STD_HEADERS: &[&str] = &[
    "algorithm",
    "any",
    "array",
    "atomic",
    "barrier",
    "bit",
    "bitset",
    "cassert",
    "cctype",
    "cerrno",
    "cfenv",
    "cfloat",
    "charconv",
    "chrono",
    "cinttypes",
    "climits",
    "clocale",
    "cmath",
    "codecvt",
    "compare",
    "complex",
    "concepts",
    "condition_variable",
    "contracts",
    "coroutine",
    "csetjmp",
    "csignal",
    "cstdarg",
    "cstddef",
    "cstdint",
    "cstdio",
    "cstdlib",
    "cstring",
    "ctime",
    "cuchar",
    "cwchar",
    "cwctype",
    "debugging",
    "deque",
    "exception",
    "expected",
    "filesystem",
    "flat_map",
    "flat_set",
    "format",
    "forward_list",
    "fstream",
    "functional",
    "future",
    "generator",
    "hazard_pointer",
    "hive",
    "initializer_list",
    "inplace_vector",
    "iomanip",
    "ios",
    "iosfwd",
    "iostream",
    "istream",
    "iterator",
    "latch",
    "limits",
    "linalg",
    "list",
    "locale",
    "map",
    "mdspan",
    "memory",
    "memory_resource",
    "meta",
    "mutex",
    "new",
    "numbers",
    "numeric",
    "optional",
    "ostream",
    "print",
    "queue",
    "random",
    "ranges",
    "ratio",
    "rcu",
    "regex",
    "scoped_allocator",
    "semaphore",
    "set",
    "shared_mutex",
    "simd",
    "source_location",
    "span",
    "spanstream",
    "sstream",
    "stack",
    "stacktrace",
    "stdexcept",
    "stdfloat",
    "stop_token",
    "streambuf",
    "string",
    "string_view",
    "strstream",
    "syncstream",
    "system_error",
    "text_encoding",
    "thread",
    "tuple",
    "type_traits",
    "typeindex",
    "typeinfo",
    "unordered_map",
    "unordered_set",
    "utility",
    "valarray",
    "variant",
    "vector",
    "version",
];

/// Every standard header of both libraries, in one unit each.
#[test]
fn every_standard_header_is_in_single_lists() {
    let d = scratch::scratch("all_headers_wp5596");
    let path = d.join("headers.cpp");
    let mut src = String::new();
    for h in STD_HEADERS {
        src.extend(["#if __has_include(<", h, ">)\n#include <", h, ">\n#endif\n"]);
    }
    std::fs::write(&path, src).unwrap();
    for lib in ["-stdlib=libstdc++", "-stdlib=libc++"] {
        if lib.ends_with("libc++") && !Path::new("/usr/include/c++/v1/type_traits").is_file() {
            eprintln!("skipped {lib}: not installed");
            continue;
        }
        for std in ["-std=c++20", "-std=c++23", "-std=c++26"] {
            let args = [lib, std, "-fsyntax-only", "-w", path.to_str().unwrap()].map(str::to_owned);
            let rep = run_front_end("kiln++", &args, checked(), |fe| {
                (check_single_lexical_list(fe.ast), fe.ast.all_stmt_declared_classes().count())
            })
            .unwrap();
            assert_eq!(rep.errors, 0, "{lib} {std}: {:?}", rep.first_error);
            let (faults, side) = rep.value.unwrap();
            eprintln!("{lib} {std}: {side} side entries, {} faults", faults.len());
            assert!(faults.is_empty(), "{lib} {std}:\n{faults:#?}");
        }
    }
}

/// Where [`MATRIX`]'s declarations may stand.
const NS: u8 = 1;
const CLASS: u8 = 2;
const BLOCK: u8 = 4;
const LOCAL: u8 = 8;
const ANY: u8 = NS | CLASS | BLOCK | LOCAL;

/// The positions of an elaborated-type-specifier that first declares its
/// class: the scopes each can stand in, the language version it needs and its
/// text. `Q0`, `Q1`, ... are the classes it first declares. The brackets say
/// what lists a class directly in them ([`Expected::read`]).
const MATRIX: &[(u8, u32, &str)] = &[
    // Declarators and decl-specifiers.
    (ANY, 20, "struct Q0 *v;"),
    (ANY, 20, "union Q0 *v; class Q1 *w;"),
    (
        NS | BLOCK,
        20,
        "struct Q0 *v = (struct Q0 *)(struct Q1 *)0, *w = (struct Q0 *)(struct Q2 *)0;",
    ),
    (NS | BLOCK, 20, "int n = sizeof(struct Q0 *), m = sizeof(struct Q1 *);"),
    (ANY, 20, "void g(struct Q0 *);"),
    (ANY, 20, "struct Q0 *g(struct Q1 *, int = sizeof(struct Q2 *));"),
    (ANY, 20, "auto g(int) -> struct Q0 *;"),
    (ANY, 20, "void g() noexcept(sizeof(struct Q0 *) > 0);"),
    (ANY, 20, "void (*pf)(struct Q0 *);"),
    (ANY, 20, "typedef struct Q0 *A0;"),
    (ANY, 20, "using A0 = struct Q0 *;"),
    (ANY, 20, "using A0 = void (*)(struct Q0 *, struct Q1 *);"),
    (ANY, 20, "int arr[sizeof(struct Q0 *)];"),
    (ANY, 20, "decltype(sizeof(struct Q0 *)) z;"),
    (ANY, 20, "decltype((struct Q0 *)0) z;"),
    (ANY, 20, "static_assert(sizeof(struct Q0 *) > 0);"),
    (ANY, 20, "Box<struct Q0 *> *b;"),
    (ANY, 20, "alignas(sizeof(struct Q0 *)) int al;"),
    (ANY, 20, "int al __attribute__((aligned(sizeof(struct Q0 *))));"),
    (NS | BLOCK, 20, "bool r = requires ‹ (struct Q0 *)0; ›;"),
    (NS | BLOCK, 20, "bool r = requires (struct Q0 *p) ‹ p; ›;"),
    (NS | BLOCK, 20, "int *nn = new int[sizeof(struct Q0 *)];"),
    (NS | BLOCK, 20, "auto [b0, b1] = Pair‹sizeof(struct Q0 *), 0›;"),
    (NS | BLOCK, 20, "Pair pr = ‹sizeof(struct Q0 *), .b = sizeof(struct Q1 *)›;"),
    // Classes and enumerations.
    (ANY, 20, "struct Q0; struct Q1 ⟨⟩; enum Q2 : int; enum class Q3 ‹ e ›;"),
    (ANY, 20, "struct Q0 ⟨ int i; ⟩ *v;"),
    (ANY, 20, "enum E ‹ e = sizeof(struct Q0 *), f = sizeof(struct Q1 *) ›;"),
    (ANY, 20, "enum ‹ e = sizeof(struct Q0 *) ›;"),
    (ANY, 20, "enum E : decltype(sizeof(struct Q0 *)) ‹ e ›;"),
    (ANY, 20, "struct alignas(sizeof(struct Q0 *)) S ⟨ int x; ⟩;"),
    (ANY, 20, "union alignas(sizeof(struct Q0 *)) ⟨ int a; ⟩ u;"),
    (BLOCK, 20, "union alignas(sizeof(struct Q0 *)) ⟨ int a; ⟩;"),
    (NS, 20, "static union alignas(sizeof(struct Q0 *)) ⟨ int a; ⟩;"),
    (ANY, 20, "struct S : Box<struct Q0 *> ⟨⟩;"),
    (
        ANY,
        20,
        "struct S ⟨ struct Q0 *p; struct N ⟨ struct Q1 *q; void m(struct Q2 *); ⟩ n; struct Q3 *r; ⟩;",
    ),
    (ANY, 20, "struct ⟨ struct Q0 *p; ⟩ s;"),
    (ANY, 20, "typedef struct S ⟨ struct Q0 *p; ⟩ T0;"),
    (ANY, 20, "using T0 = struct S ⟨ struct Q0 *p; ⟩;"),
    (ANY, 20, "struct S ⟨ int x; ⟩ __attribute__((aligned(sizeof(struct Q0 *))));"),
    (ANY, 20, "struct S ⟨ int x; ⟩ __attribute__((aligned(sizeof(struct Q0 *)))) v;"),
    // Members, with the delayed parts.
    (
        ANY,
        20,
        "struct S ⟨ int x = sizeof(struct Q0 *); int f(int = sizeof(struct Q1 *)) noexcept(sizeof(struct Q2 *) > 0) { return sizeof(struct Q3 *); } int y; ⟩;",
    ),
    (ANY, 20, "struct S ⟨ int a; S(int) ⌊: a(sizeof(struct Q0 *)) {}⌋ ⟩;"),
    (
        ANY,
        20,
        "struct S ⟨ int a; S(int) ⌊try : a(sizeof(struct Q0 *)) { (void)(struct Q1 *)0; } catch (...) { (void)(struct Q2 *)0; }⌋ ⟩;",
    ),
    (
        ANY,
        20,
        "struct S ⟨ void f() ⌊try { (void)(struct Q0 *)0; } catch (int (*)(struct Q1 *)) { }⌋ ⟩;",
    ),
    (ANY, 20, "struct S ⟨ int b : sizeof(struct Q0 *); int c : 8 = sizeof(struct Q1 *); ⟩;"),
    (ANY, 20, "struct S ⟨ enum ‹ e = sizeof(struct Q0 *) ›; ⟩;"),
    (NS | CLASS, 20, "struct S ⟨ friend void ff(struct Q0 *); ⟩;"),
    (ANY, 20, "struct S ⟨ explicit(sizeof(struct Q0 *) > 0) S(int); operator struct Q1 *(); ⟩;"),
    (
        ANY,
        20,
        "struct S ⟨ alignas(sizeof(struct Q0 *)) int x; void f() __attribute__((aligned(sizeof(struct Q1 *)))); ⟩;",
    ),
    (ANY, 20, "struct S ⟨ union ⟨ struct Q0 *p; int i; ⟩; struct ⟨ struct Q1 *q; ⟩; ⟩;"),
    (
        ANY,
        20,
        "struct S ⟨ static_assert(sizeof(struct Q0 *) > 0); using U = struct Q1 *; typedef struct Q2 *V; ⟩;",
    ),
    (
        NS | CLASS,
        20,
        "struct S ⟨ static constexpr int si = sizeof(struct Q0 *); static inline int sj = sizeof(struct Q1 *); ⟩;",
    ),
    (
        ANY,
        20,
        "struct S ⟨ void f() { struct L ⟨ struct Q0 *p; void m(struct Q1 *) { struct Q2 *z; } ⟩; struct Q3 *w; } ⟩;",
    ),
    // Lambdas.
    (NS | BLOCK, 20, "auto l = [](struct Q0 *) -> struct Q1 * { struct Q2 *z; return nullptr; };"),
    (
        NS | BLOCK,
        20,
        "auto l = [](auto v, struct Q0 *) { struct Q1 *z; return (struct Q2 *)0; }; int k = (l(1, nullptr), 0);",
    ),
    (
        NS | BLOCK,
        20,
        "auto l = [n = sizeof(struct Q0 *)]() noexcept(sizeof(struct Q1 *) > 0) { return n; };",
    ),
    (CLASS | LOCAL, 20, "int x = [](struct Q0 *) { (void)(struct Q1 *)0; return 0; }(nullptr);"),
    (CLASS, 20, "static inline auto l = [](struct Q0 *) { struct Q1 *z; };"),
    // Templates.
    (NS | CLASS, 20, "template<class U = struct Q0 *> struct TT ⟨ struct Q1 *p; ⟩;"),
    (NS | CLASS, 20, "template<int N = sizeof(struct Q0 *)> void tf(struct Q1 *);"),
    (
        NS | CLASS,
        20,
        "template<class U> void tf(U, struct Q0 *) requires (sizeof(struct Q1 *) > 0) { struct Q2 *z; (void)(struct Q3 *)0; }",
    ),
    (
        NS | CLASS,
        20,
        "template<class U> requires (sizeof(struct Q0 *) > 0) struct TT ⟨ void m(struct Q1 *) { } ⟩;",
    ),
    (NS | CLASS, 20, "template<class U> using TA = struct Q0 *;"),
    (NS, 20, "template<class U> concept K = sizeof(struct Q0 *) > 0;"),
    (NS, 20, "template<class U> int tv = sizeof(struct Q0 *);"),
    (NS, 20, "template<class U> struct BB ⟨ ⟩; template struct BB<struct Q0 *>;"),
    (NS, 20, "template<class U> struct BB; template<> struct BB<struct Q0 *> ⟨ struct Q1 *p; ⟩;"),
    (NS, 20, "template<class U> struct G ⟨ G(U); ⟩; G(struct Q0 *) -> G<int>;"),
    // Blocks of a namespace.
    (NS, 20, "namespace NN ⟨ struct Q0 *p; namespace ⟨ void g(struct Q1 *); ⟩ ⟩"),
    (NS, 20, "extern \"C\" ⟨ void ec(struct Q0 *); ⟩ ⟦extern \"C\" struct Q1 *ep;⟧"),
    (NS, 20, "⟦extern \"C\" void ec(struct Q0 *);⟧ inline namespace II ⟨ struct Q1 *p; ⟩"),
    (NS, 20, "void g(struct Q0 *) { struct Q1 *z; }"),
    // Out-of-line declarations, in the scope of another block.
    (NS, 20, "namespace NN ⟨ struct S ⟨ static int x; ⟩; ⟩ int NN::S::x = sizeof(struct Q0 *);"),
    (NS, 20, "namespace NN ⟨ struct S ⟨ struct I; ⟩; ⟩ struct NN::S::I : Box<struct Q0 *> ⟨ ⟩;"),
    (
        NS,
        20,
        "namespace NN ⟨ struct S ⟨ enum F : int; ⟩; ⟩ enum NN::S::F : int ‹ e = sizeof(struct Q0 *) ›;",
    ),
    (
        NS,
        20,
        "namespace NN ⟨ struct S ⟨ void f() noexcept(true); ⟩; ⟩ void NN::S::f() noexcept(sizeof(struct Q0 *) > 0) { }",
    ),
    // Contracts and consteval blocks.
    (
        NS | CLASS | LOCAL,
        26,
        "int g(int i) pre(i > (int)sizeof(struct Q0 *)) post(r : r > (int)sizeof(struct Q1 *));",
    ),
    (
        NS | CLASS | LOCAL,
        26,
        "int g(int i) pre(i > (int)sizeof(struct Q0 *)) { return (struct Q1 *)0 == 0; }",
    ),
    (NS | CLASS, 26, "template<class U> int g(U i) pre(sizeof(struct Q0 *) > 0) { return 0; }"),
    (ANY, 26, "consteval { (void)(struct Q0 *)0; struct Q1 *z; }"),
    // Statements.
    (BLOCK, 20, "(void)(struct Q0 *)0;"),
    (BLOCK, 20, "(void)sizeof(struct Q0 *), (void)alignof(struct Q1 *);"),
    (BLOCK, 20, "(void)new struct Q0 *; delete (struct Q1 **)0;"),
    (BLOCK, 20, "[[likely]] (void)(struct Q0 *)0;"),
    (BLOCK, 23, "[[assume(sizeof(struct Q0 *) > 0)]];"),
    (BLOCK, 20, "lab: (void)(struct Q0 *)0; if (false) goto lab;"),
    (BLOCK, 20, "(void)({ struct Q0 *z; (void)(struct Q1 *)0; 0; });"),
    (BLOCK, 20, "int n = ({ struct Q0 *z; sizeof(struct Q1 *); });"),
    (BLOCK, 20, "throw sizeof(struct Q0 *);"),
    (BLOCK, 20, "return (void)(struct Q0 *)0;"),
    (BLOCK, 20, "__extension__ struct Q0 *p; __extension__ (void)(struct Q1 *)0;"),
    (BLOCK, 20, "asm(\"\" : : \"r\"(sizeof(struct Q0 *)));"),
    (BLOCK, 20, "{ struct Q0 *p; { (void)(struct Q1 *)0; } }"),
    (BLOCK, 20, "if (struct Q0 *p = nullptr) { } else (void)(struct Q1 *)0;"),
    (
        BLOCK,
        20,
        "if (int i = sizeof(struct Q0 *); i > (int)sizeof(struct Q1 *)) { } else if (sizeof(struct Q2 *)) { }",
    ),
    (BLOCK, 20, "if ((void)(struct Q0 *)0; true) struct Q1 *z;"),
    (BLOCK, 23, "if (using V = struct Q0 *; true) { }"),
    (BLOCK, 23, "if consteval { (void)(struct Q0 *)0; } else { struct Q1 *z; }"),
    (BLOCK, 20, "if constexpr (sizeof(struct Q0 *) > 100) { struct Q1 *z; }"),
    (
        BLOCK,
        20,
        "switch (int i = sizeof(struct Q0 *); i) { case sizeof(struct Q1 *): break; default: (void)(struct Q2 *)0; }",
    ),
    (BLOCK, 20, "while (struct Q0 *p = nullptr) { }"),
    (BLOCK, 20, "while (sizeof(struct Q0 *) == 0) (void)(struct Q1 *)0;"),
    (BLOCK, 20, "do { struct Q0 *p; } while (sizeof(struct Q1 *) == 0);"),
    (
        BLOCK,
        20,
        "for (int i = sizeof(struct Q0 *); i < (int)sizeof(struct Q1 *); i += sizeof(struct Q2 *)) { struct Q3 *z; }",
    ),
    (BLOCK, 20, "for ((void)(struct Q0 *)0; false;) { }"),
    (BLOCK, 23, "for (using V = struct Q0 *; false;) { }"),
    (BLOCK, 20, "for (struct Q0 *p = nullptr; struct Q1 *q = nullptr; ) { }"),
    (BLOCK, 20, "for (struct Q0 *p : *(struct Q0 *(*)[1])0) { struct Q1 *z; }"),
    (
        BLOCK,
        20,
        "for (int i = sizeof(struct Q0 *); int x : (int[]){1, (int)sizeof(struct Q1 *)}) { }",
    ),
    (BLOCK, 26, "template for (int i = sizeof(struct Q0 *); auto x : ‹1, 2›) { struct Q1 *z; }"),
    (BLOCK, 26, "template for ((void)(struct Q0 *)0; auto x : ‹sizeof(struct Q1 *)›) { }"),
    (
        BLOCK,
        20,
        "try { (void)(struct Q0 *)0; } catch (int (*)(struct Q1 *)) { } catch (...) { struct Q2 *z; }",
    ),
    (BLOCK, 26, "contract_assert(sizeof(struct Q0 *) > 0);"),
];

/// The scopes of the matrix: what stands in for `$` and the text around it.
/// A template scope is instantiated. One around `⟦$⟧` takes one declaration.
const SCOPES: &[(&str, u8, &str)] = &[
    ("unit", NS, "$"),
    ("namespace", NS, "namespace N ⟨ int first; $ int last; ⟩"),
    ("unnamed namespace", NS, "namespace ⟨ $ ⟩"),
    ("linkage", NS, "extern \"C++\" ⟨ int first; $ int last; ⟩"),
    ("second block", NS, "namespace N ⟨ int first; ⟩ int k; namespace N ⟨ $ int last; ⟩"),
    ("linkage without braces", NS, "int first; ⟦extern \"C++\" $⟧ int last;"),
    ("export", NS, "export module m; int first; export ⟨ $ int last; ⟩"),
    ("export without braces", NS, "export module m; int first; ⟦export $⟧ int last;"),
    ("class", CLASS, "struct C ⟨ int first; $ int last; ⟩;"),
    ("class in a namespace", CLASS, "namespace N ⟨ struct C ⟨ $ int last; ⟩; int after; ⟩"),
    (
        "class outside its namespace",
        CLASS,
        "namespace N ⟨ struct C; int first; ⟩ struct N::C ⟨ $ ⟩; int after;",
    ),
    ("nested class", CLASS, "struct O ⟨ struct C ⟨ $ int last; ⟩ c; int after; ⟩;"),
    ("local class", LOCAL, "void f() { int first; struct C ⟨ $ int last; ⟩ c; int last; }"),
    (
        "class template",
        CLASS,
        "template<class T> struct C ⟨ T first; $ int last; ⟩; C<int> *c; int s = sizeof(C<int>);",
    ),
    ("class template alone", CLASS, "template<class T> struct C ⟨ T first; $ int last; ⟩;"),
    ("function template alone", BLOCK, "template<class T> void f() { T first; $ }"),
    ("block", BLOCK, "void f() { int first; $ }"),
    ("nested block", BLOCK, "void f() { int first; { $ } int last; }"),
    ("member function", BLOCK, "struct O ⟨ void f() { $ } int last; ⟩;"),
    ("constructor", BLOCK, "struct O ⟨ O(); int a; ⟩; O::O() : a(0) { $ }"),
    ("lambda", BLOCK, "auto lam = [] { $ };"),
    ("default initializer", BLOCK, "struct O ⟨ int a = ([] { $ }(), 0); int last; ⟩;"),
    ("generic lambda", BLOCK, "void f() { auto lam = [](auto gv) { $ }; }"),
    (
        "function template",
        BLOCK,
        "template<class T> void f() { T first; $ } template void f<int>();",
    ),
    (
        "local class of a template",
        LOCAL,
        "template<class T> void f() { struct C ⟨ $ int last; ⟩; }",
    ),
];

/// What lists a class.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Lister {
    /// The unit.
    Unit,
    /// The scope whose bracket is at this offset.
    Scope(usize),
    /// A statement.
    Stmt,
}

/// A program of the matrix, and what lists each class of it by its text alone.
struct Expected {
    src: String,
    /// `Q0`, `Q1`, ...
    listers: Vec<Lister>,
}

impl Expected {
    /// Reads a text whose brackets are marked: `⟨ ⟩` are the braces of a class,
    /// namespace, linkage-specification or `export` block, `{ }` those of a
    /// function, lambda or statement, `‹ ›` others, which list nothing. `⟦ ⟧`
    /// and `⌊ ⌋` are around a scope and a statement without braces of its own.
    fn read(marked: &str) -> Expected {
        let mut src = String::new();
        let mut open = Vec::new();
        let mut listers = Vec::new();
        for c in marked.chars() {
            match c {
                '⟨' | '⟦' => open.push(Lister::Scope(src.len())),
                '{' | '⌊' => open.push(Lister::Stmt),
                '⟩' | '⟧' | '}' | '⌋' => _ = open.pop().unwrap(),
                _ => {}
            }
            match c {
                '⟨' | '‹' => src.push('{'),
                '⟩' | '›' => src.push('}'),
                '⟦' | '⟧' | '⌊' | '⌋' => {}
                c => src.push(c),
            }
            if src.ends_with(&format!("Q{}", listers.len())) {
                listers.push(open.last().copied().unwrap_or(Lister::Unit));
            }
        }
        assert!(open.is_empty(), "{marked}");
        Expected { src, listers }
    }
}

/// Whether `text` is one declaration, by its brackets.
fn is_one_declaration(text: &str) -> bool {
    let mut depth = 0;
    let mut ends = 0;
    for (i, c) in text.char_indices() {
        match c {
            '⟨' | '{' | '‹' | '⟦' | '⌊' | '(' => depth += 1,
            '⟩' | '}' | '›' | '⟧' | '⌋' | ')' => depth -= 1,
            _ => {}
        }
        // A `;`, or a `}` nothing of the declaration follows.
        let rest = text[i + c.len_utf8()..].trim_start();
        let word = rest.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_');
        let last = matches!(c, '}' | '⟩') && !word.starts_with([';', '(', ')']);
        ends += u32::from(depth == 0 && (c == ';' || last));
    }
    ends == 1
}

/// Checks one program of the matrix: no fault, none but the known skips, and
/// every `Qn` is a class the unit declares, listed by what `want` says.
fn check_matrix_program(
    ast: &Ast,
    sm: &kiln_source::SourceManager,
    want: &Expected,
) -> Vec<String> {
    let mut faults = check_single_lexical_list(ast);
    let offset = |d: DeclId| sm.offset_of(ast.decls.get(d).loc()).map(|(_, o)| o as usize);
    let mut in_stmt: Vec<DeclId> = ast.all_stmt_declared_classes().map(|(_, d)| d).collect();
    for s in stmt_ids(ast) {
        if ast.stmts.get(s).kind() == StmtKind::DeclStmt {
            in_stmt.extend(ast.stmt_lexical_decls(s).unwrap());
        }
    }
    let is_scope = |&d: &DeclId| match ast.decls.get(d).kind() {
        DeclKind::CXXRecord => {
            ast.definition(d) == Some(d) && !ast.decls.get(d).has(DeclFlags::IMPLICIT)
        }
        k => matches!(k, DeclKind::Namespace | DeclKind::LinkageSpec | DeclKind::Export),
    };
    for (i, &lister) in want.listers.iter().enumerate() {
        let q = format!("Q{i}");
        let Some(d) = ast.decls.ids().find(|&d| name_of(ast, d) == q) else {
            faults.push(format!("{q} is not declared"));
            continue;
        };
        let owner = ast.lexical_owner(d).unwrap();
        let scope = match lister {
            Lister::Stmt => None,
            Lister::Unit => Some(ast.tu),
            // The scope whose name or keyword is the last before its bracket,
            // the first of those an instantiation makes from it.
            Lister::Scope(at) => {
                let before = |&d: &DeclId| offset(d).is_some_and(|o| o <= at);
                let scopes = ast.decls.ids().filter(is_scope).filter(before);
                Some(scopes.min_by_key(|&d| std::cmp::Reverse(offset(d))).unwrap())
            }
        };
        let ok = match scope {
            None => in_stmt.contains(&d),
            Some(c) => owner == Some(c) && lexical(ast, c).any(|m| m == d),
        };
        if !ok {
            faults.push(format!("{q}: {lister:?} is {scope:?}, but the owner is {owner:?}"));
        }
    }
    faults
}

/// WP-5607: the instantiation of a member function whose text first declares a
/// class is refused. The lists of such a unit are checked all the same.
fn is_known_instantiation_error(e: &FirstError) -> bool {
    e.message.contains("was not instantiated and no diagnostic says why")
        || e.message.starts_with("no member named 'Q")
}

/// `export` of a declaration it cannot have: one without a name or with
/// internal linkage.
fn is_refused_export(e: &FirstError) -> bool {
    e.message.contains("export")
}

/// Every position in every scope it can stand in. The verifier is on, and
/// compares every class with the text.
#[test]
fn every_position_in_every_scope_is_in_one_list() {
    let dir = scratch::scratch("matrix_wp5596");
    let mut failed = Vec::new();
    let mut programs = 0;
    let mut known = 0;
    let mut refused = 0;
    for &(scopes, std, text) in MATRIX {
        for &(scope, kind, around) in SCOPES {
            if scopes & kind == 0 || (around.contains("$⟧") && !is_one_declaration(text)) {
                continue;
            }
            programs += 1;
            let head = "template<class T> struct Box ⟨ ⟩; struct Pair ⟨ unsigned long a, b; ⟩;";
            let module = scope.starts_with("export");
            let around = around.replace('$', text);
            let around = match around.strip_prefix("export module m;") {
                Some(rest) => format!("export module m;\n{head}\n{rest}"),
                None => format!("{head}\n{around}"),
            };
            let want = Expected::read(&format!("{around}\n"));
            let path = dir.join(if module { "t.cppm" } else { "t.cpp" });
            std::fs::write(&path, &want.src).unwrap();
            let args: Vec<String> = [
                "--target=x86_64-unknown-linux-gnu",
                &format!("-std=gnu++{std}"),
                "-fsyntax-only",
                "-w",
                path.to_str().unwrap(),
            ]
            .map(str::to_owned)
            .to_vec();
            let rep = run_front_end("kiln++", &args, checked(), |fe| {
                let mut faults = check_matrix_program(fe.ast, fe.sm, &want);
                let mut check = fe.ast.lexical_text_check().unwrap().clone();
                check.skips.remove(&TextSkip::ExplicitInstantiation);
                if fe.diags.error_count() == 0
                    && (!check.skips.is_empty() || (check.compared as usize) < want.listers.len())
                {
                    faults.push(format!("not all compared with the text: {check:?}"));
                }
                faults
            })
            .unwrap();
            if let Some(e) = &rep.first_error {
                if is_known_instantiation_error(e) {
                    assert!(scope.contains("template"), "{scope}: {text}");
                    known += 1;
                } else if module && is_refused_export(e) {
                    refused += 1;
                    continue;
                } else {
                    failed.push(format!("{scope}: {text}\n    error: {e:?}"));
                }
            }
            for f in rep.value.into_iter().flatten() {
                failed.push(format!("{scope}: {text}\n    {f}"));
            }
        }
    }
    eprintln!("{programs} programs, {known} with a known instantiation error, {refused} refused");
    assert!(failed.is_empty(), "{} failures\n{}", failed.len(), failed.join("\n"));
}

fn stmt_list_names(ast: &Ast, s: StmtId) -> Vec<String> {
    if ast.stmts.get(s).kind() == StmtKind::DeclStmt {
        assert_eq!(ast.stmt_declared_classes(s).unwrap().count(), 0);
        decl_stmt_names(ast, s)
    } else {
        names_of(ast, ast.stmt_declared_classes(s).unwrap())
    }
}

/// The lists of the statements of `f`'s body, for positions whose place one
/// guard decides (each program is a mutant of the first version that no test
/// noticed, or a position it missed).
#[test]
fn statement_lists_by_position() {
    let programs: &[(&str, &[&[&str]])] = &[
        ("void f() { static_assert(sizeof(struct Q *) > 0); }", &[&["Q", "<StaticAssert>"]]),
        ("void f() { alignas(sizeof(struct Q *)) int x = 0; (void)x; }", &[&["Q", "x"], &[]]),
        (
            "void f() { union alignas(sizeof(struct Q *)) { int a; }; }",
            &[&["Q", "<CXXRecord>", "<Var>"]],
        ),
        ("void f() { struct alignas(sizeof(struct Q *)) K { int a; } k; }", &[&["Q", "K", "k"]]),
        ("void f() { enum E : decltype(sizeof(struct Q *)) { a }; }", &[&["Q", "E"]]),
        ("void f() { void g() pre(sizeof(struct Q *) > 0); }", &[&["g", "Q"]]),
        ("void f() { struct K { void g() noexcept(sizeof(struct Q *) > 0); }; }", &[&["K"]]),
        ("void f() { int a = sizeof(struct Q *), *b = nullptr; }", &[&["a", "Q", "b"]]),
    ];
    for &(src, lists) in programs {
        parse_cpp("by_position", src, &["-std=c++26", "-fcontracts"], |ast| {
            let body = compound_children(ast, find_fn_body(ast, "f"));
            let got: Vec<Vec<String>> = body.iter().map(|&s| stmt_list_names(ast, s)).collect();
            assert_eq!(got, lists, "{src}");
        });
    }
}

/// The init-statements of `if`, `for` and the expansion statement, a
/// function-try-block's constructor and an enumerator in a class body.
#[test]
fn nested_statement_and_class_lists_by_position() {
    let std = &["-std=c++26"];
    parse_cpp("if_alias", "void f(int k) { if (using V = struct Q *; k) { } }", std, |ast| {
        let s = compound_children(ast, find_fn_body(ast, "f"))[0];
        let init = ast.stmts.if_data(s).init.unwrap();
        assert_eq!(stmt_list_names(ast, init), ["Q", "V"]);
        assert_eq!(ast.stmt_declared_classes(s).unwrap().count(), 0);
    });
    parse_cpp("for_init", "void f(int k) { for ((void)(struct Q *)0; k;) { } }", std, |ast| {
        let s = compound_children(ast, find_fn_body(ast, "f"))[0];
        let init = ast.stmts.loop_data(s).init.unwrap();
        assert_eq!(stmt_list_names(ast, init), ["Q"]);
        assert_eq!(ast.stmt_declared_classes(s).unwrap().count(), 0);
    });
    let src = "void f() { template for ((void)(struct Q *)0; auto x : {1, 2}) { } }";
    parse_cpp("expansion_init", src, std, |ast| {
        let s = compound_children(ast, find_fn_body(ast, "f"))[0];
        let init = ast.stmts.expansion_data(s).init.unwrap();
        assert_eq!(stmt_list_names(ast, init), ["Q"]);
        assert_eq!(ast.stmt_declared_classes(s).unwrap().count(), 0);
    });
    parse_cpp("likely", "void f() { [[likely]] (void)(struct Q *)0; }", std, |ast| {
        let s = compound_children(ast, find_fn_body(ast, "f"))[0];
        assert_eq!(ast.stmts.get(s).kind(), StmtKind::AttributedStmt);
        assert_eq!(ast.stmt_declared_classes(s).unwrap().count(), 0);
        assert_eq!(stmt_list_names(ast, ast.stmts.sub_stmt(s)), ["Q"]);
    });
    let src = "struct M { int a; M(int) try : a(sizeof(struct Q *)) { } catch (...) { } };";
    parse_cpp("ctor_try", src, std, |ast| {
        let (s, d) = ast.all_stmt_declared_classes().next().unwrap();
        assert_eq!((ast.stmts.get(s).kind(), name_of(ast, d)), (StmtKind::CXXTryStmt, "Q".into()));
    });
    let src = "struct M { int a; M(int) : a(sizeof(struct Q *)) { (void)(struct R *)0; } };";
    parse_cpp("ctor_body", src, std, |ast| {
        let all: Vec<_> = ast
            .all_stmt_declared_classes()
            .map(|(s, d)| (ast.stmts.get(s).kind(), name_of(ast, d)))
            .collect();
        let want = [(StmtKind::ExprStmt, "R".into()), (StmtKind::CompoundStmt, "Q".into())];
        assert_eq!(all, want);
    });
    parse_cpp("class_enum", "struct C { enum { e = sizeof(struct Q *) }; };", std, |ast| {
        let c = find_decl(ast, DeclKind::CXXRecord, "C");
        assert_eq!(names_of(ast, lexical(ast, c)), ["<Enum>", "Q"]);
    });
}

/// What an instantiation makes is in no list the pattern does not have: the
/// members of a class, and no side list for a function or a generic lambda.
#[test]
fn instantiations_list_no_reference() {
    let src = "template<class T> struct C { struct Y *p; T t; }; C<int> c;";
    parse_cpp("inst_class", src, &[], |ast| {
        let of = |inst: bool| {
            let d = ast.decls.ids().find(|&d| {
                lexical(ast, d).any(|m| name_of(ast, m) == "p")
                    && ast.instantiated_from(d).is_some() == inst
            });
            let user = |&m: &DeclId| !ast.decls.get(m).has(DeclFlags::IMPLICIT);
            names_of(ast, lexical(ast, d.unwrap()).filter(user))
        };
        assert_eq!(of(false), ["Y", "p", "t"]);
        assert_eq!(of(true), ["p", "t"]);
    });
    let src = "void f() { auto l = [](auto v) { struct Q *p; return (struct Q *)0; }; l(1); }";
    parse_cpp("inst_lambda", src, &[], |ast| {
        assert_eq!(ast.all_stmt_declared_classes().count(), 0);
        let holding = stmt_ids(ast)
            .filter(|&s| ast.stmts.get(s).kind() == StmtKind::DeclStmt)
            .filter(|&s| decl_stmt_names(ast, s).contains(&"Q".to_owned()));
        assert_eq!(holding.count(), 1);
    });
}

/// What the compiler reads has no placed class: `Ast::members`,
/// `DeclArena::lexical_ctx` and `StmtArena::decl_stmt_decls` have each class in
/// its semantic context, or nowhere at block scope.
#[test]
fn the_lists_the_compiler_reads_have_no_placed_class() {
    let src = "namespace n { struct S { struct Q *p; }; struct S2 { struct Q *q; }; }\n\
               void f() { struct R *r; struct T; struct L { struct U *u; }; (void)(struct V *)0; }\n";
    parse_cpp("old_lists", src, &[], |ast| {
        let rec = |n| find_decl(ast, DeclKind::CXXRecord, n);
        let n = find_decl(ast, DeclKind::Namespace, "n");
        let f = find_decl(ast, DeclKind::Function, "f");
        let (s, q, l) = (rec("S"), rec("Q"), rec("L"));
        let user = |c| {
            let shown = ast.members(c).filter(|&m| !ast.decls.get(m).has(DeclFlags::IMPLICIT));
            names_of(ast, shown)
        };
        assert_eq!(user(n), ["S", "Q", "S2"]);
        assert_eq!(names_of(ast, lexical(ast, n)), ["S", "S2"]);
        assert_eq!((user(s), user(l)), (vec!["p".to_owned()], vec!["u".to_owned()]));
        assert_eq!(names_of(ast, lexical(ast, s)), ["Q", "p"]);
        assert_eq!(names_of(ast, lexical(ast, l)), ["U", "u"]);
        assert_eq!(ast.decls.lexical_ctx(q), Some(n));
        assert_eq!(ast.lexical_owner(q), Ok(Some(s)));
        for (d, owner) in [("R", f), ("T", f), ("V", f), ("U", l), ("L", f)] {
            assert_eq!(ast.decls.lexical_ctx(rec(d)), Some(f), "{d}");
            assert_eq!(ast.lexical_owner(rec(d)), Ok(Some(owner)), "{d}");
        }
        let body = compound_children(ast, find_fn_body(ast, "f"));
        let own = |i: usize| names_of(ast, ast.lists.iter(ast.stmts.decl_stmt_decls(body[i])));
        assert_eq!([own(0), own(1), own(2)], [["r"], ["T"], ["L"]]);
        assert_eq!(decl_stmt_names(ast, body[0]), ["R", "r"]);
        assert_eq!(decl_stmt_names(ast, body[1]), ["T"]);
        let placed: Vec<DeclId> =
            ast.decls.ids().filter(|&d| ast.is_lexically_placed_tag(d)).collect();
        assert_eq!(names_of(ast, placed), ["Q", "R", "U", "V"]);
    });
}

/// `-fdump-ast=lexical`: the lists the overlay changes, after the dump.
#[test]
fn the_dump_has_a_section_of_the_changed_lists() {
    let d = scratch::scratch("dump_wp5596");
    let src = "namespace n { struct S { struct Q *p; }; int k; }\n\
               void f() { struct R *r; if (sizeof(struct V *)) { } }\nint z;\n";
    std::fs::write(d.join("t.cpp"), src).unwrap();
    let dump = |opt: &str| {
        let out = kilnpp()
            .args(["--target=x86_64-unknown-linux-gnu", "-fsyntax-only", "-w", opt, "t.cpp"])
            .current_dir(&d)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let (plain, with) = (dump("-fdump-ast"), dump("-fdump-ast=lexical"));
    let want = "LexicalLists:\n\
                \x20 members of n: n::S, n::k\n\
                \x20 members of n::S: n::Q, n::S::p\n\
                \x20 DeclStmt in f: R, r\n\
                \x20 IfStmt in f: V\n";
    let section = with.strip_prefix(&plain).expect("the dump, then the section");
    let counts = section.strip_prefix(want).unwrap_or_else(|| panic!("{with}"));
    let mut counts = counts.lines();
    assert!(counts.all(|l| l.starts_with("  in no list, ") && !l.contains("(gap)")), "{with}");
}

/// Whether the explicitly instantiated function of kind `kind` in `src` is in
/// a lexical list, and how many the check counts as the `extern template` gap.
fn spec_listed(src: &str, kind: DeclKind) -> (bool, Option<u32>) {
    parse_cpp("explicit_inst_wp5596", src, &[], |ast| {
        let is_spec = |&d: &DeclId| ast.spec_info(d).is_some() && ast.decls.get(d).kind() == kind;
        let spec = ast.decls.ids().find(is_spec).unwrap_or_else(|| panic!("no {kind:?}: {src}"));
        let mut lists = ast.decls.ids().filter(|&c| ast.decls.member_list(c).is_some());
        let listed = lists.any(|c| lexical(ast, c).any(|d| d == spec));
        (listed, ast.check_lexical_lists().1.get(&Unlisted::ExternTemplateFunction).copied())
    })
}

/// `template void f(int);` is in a list; behind an `extern template` it is in
/// none, which is a known gap (WP-5646) and counted as one.
#[test]
fn an_explicit_instantiation_is_listed_unless_extern_template_declares_it_first() {
    let forms = [
        ("template<class T> void f(T) { }", "template void f(int);", DeclKind::Function),
        (
            "struct C { template<class T> void m(T) { } };",
            "template void C::m(int);",
            DeclKind::CXXMethod,
        ),
        (
            "struct C { template<class T> C(T) { } };",
            "template C::C(int);",
            DeclKind::CXXConstructor,
        ),
    ];
    for (decl, inst, kind) in forms {
        let listed = |rest: &str| spec_listed(&format!("{decl}\n{rest}\n"), kind);
        assert_eq!(listed(inst), (true, None), "{inst}");
        assert_eq!(listed(&format!("extern {inst}")), (false, Some(1)), "{inst}");
        assert_eq!(listed(&format!("extern {inst}\n{inst}")), (false, Some(1)), "{inst}");
    }
    let used = "template<class T> void f(T) { }\nvoid g() { f(1); }\ntemplate void f(int);\n";
    assert_eq!(spec_listed(used, DeclKind::Function), (true, None));
}

/// An explicit specialization is listed where it is written and has the id of
/// its first mention; the order check leaves it out (`parse_cpp` runs it).
#[test]
fn an_explicit_specialization_named_before_it_is_written_is_no_fault() {
    let src = "template<class T> struct X; X<int> *a; struct M {}; template<> struct X<int> {};\n";
    let order = parse_cpp("explicit_spec_wp5596", src, &[], |ast| {
        let spec = ast.decls.ids().find(|&d| ast.spec_info(d).is_some()).unwrap();
        let m = find_decl(ast, DeclKind::CXXRecord, "M");
        let at = |d| lexical(ast, ast.tu).position(|e| e == d).unwrap();
        (at(m) < at(spec), m.index() < spec.index())
    });
    assert_eq!(order, (true, false), "listed after M, declared before it");
}

/// Specializing a member of a class that is already instantiated makes the
/// member the instantiation declared an explicit specialization too. It is not
/// text: the written one is, and is compared.
#[test]
fn a_member_specialized_after_its_class_is_instantiated_is_no_fault() {
    let src = "template<int N> struct O { struct R; enum class K { a }; };\n\
               using A = O<2>::R; using B = O<2>::K;\n\
               template<> struct O<2>::R { struct Q *p; };\n\
               template<> enum class O<2>::K { b };\n";
    parse_cpp("member_spec_wp5596", src, &[], |ast| {
        let named = |name| {
            ast.decls.ids().filter(move |&d| {
                matches!(ast.decls.get(d).kind(), DeclKind::CXXRecord | DeclKind::Enum)
                    && name_of(ast, d) == name
            })
        };
        for name in ["R", "K"] {
            assert_eq!(named(name).count(), 3, "{name}: pattern, instantiated, written");
            let written = named(name).last().unwrap();
            assert!(lexical(ast, ast.tu).any(|d| d == written), "{name}");
        }
        let r = named("R").last().unwrap();
        assert_eq!(names_of(ast, lexical(ast, r)), ["Q", "p"]);
        // `O`, `O::R`, `O::K`, `R`, `Q` and `K`.
        assert_eq!(ast.lexical_text_check().unwrap().compared, 6);
    });
    // A member that a class-scope specialization declares and the text
    // defines for one instantiation is compared.
    let src = "template<class T> struct O { template<class U> struct I;\n\
                 template<> struct I<int> { struct M; enum class E; }; };\n\
               struct O<char>::I<int>::M { struct Q *p; };\n\
               enum class O<char>::I<int>::E { a };\n";
    parse_cpp("class_scope_member_wp5596", src, &[], |ast| {
        // `O`, `I`, `I<int>`, the declared `M` and `E`, the defined ones and `Q`.
        assert_eq!(ast.lexical_text_check().unwrap().compared, 8);
    });
    // The text of every kind of specialized member is compared.
    let src = "template<int N> struct O { void f(); static int s; template<class T> struct M;\n\
                 template<class T> void g(T); struct I { struct J; }; };\n\
               O<2> *o; int n = sizeof(O<2>);\n\
               template<> void O<2>::f() { struct L { }; struct Q0 *p; }\n\
               template<> int O<2>::s = sizeof(struct Q1 *);\n\
               template<> template<class T> struct O<2>::M { struct Q2 *p; };\n\
               template<> template<> struct O<2>::M<int> { struct Q3 *p; };\n\
               template<> template<> void O<2>::g(int) { struct Q4 *p; }\n\
               template<> struct O<2>::I { struct J { struct Q5 *p; }; };\n";
    parse_cpp("member_spec_kinds_wp5596", src, &[], |ast| {
        for q in ["Q0", "Q1", "Q2", "Q3", "Q4", "Q5"] {
            find_decl(ast, DeclKind::CXXRecord, q);
        }
        // `O`, `O::M`, `O::I`, `O::I::J`, `L`, two `M`, `I`, `J` and `Q0` to `Q5`.
        assert_eq!(ast.lexical_text_check().unwrap().compared, 15);
    });
}

/// The lists of the two classes and the function of a module `m`, or
/// `NotRecorded`.
fn module_lists(ast: &Ast) -> Vec<String> {
    let or_none = |l: Result<Vec<DeclId>, NotRecorded>| match l {
        Ok(l) => format!("{:?}", names_of(ast, l)),
        Err(NotRecorded) => "not recorded".to_owned(),
    };
    let rec = |n| find_decl(ast, DeclKind::CXXRecord, n);
    let (s, q) = (rec("S"), rec("Q"));
    let body = compound_children(ast, find_fn_body(ast, "g"));
    vec![
        or_none(
            ast.lexical_members(s)
                .map(|l| l.filter(|&m| !ast.decls.get(m).has(DeclFlags::IMPLICIT)).collect()),
        ),
        or_none(ast.lexical_owner(q).map(|o| o.into_iter().collect())),
        or_none(ast.stmt_lexical_decls(body[0]).map(Iterator::collect)),
        or_none(ast.stmt_declared_classes(body[1]).map(Iterator::collect)),
        format!("{} {}", ast.is_lexically_placed_tag(q), ast.has_lexical_lists(q)),
    ]
}

/// The parts of a module's text: a class, and a function with a class placed
/// in a `DeclStmt` and in an `if`, or without. A declaration image does not
/// carry a function with a local class.
const MODULE_HEAD: &str = "export module m;\nexport struct S { struct Q *p; int k; };\n";
const PLACED: &str = "export inline int g(S s) {\n\
    struct R *r = nullptr; if (sizeof(struct V *)) return s.k; return r == nullptr; }\n";
const PLAIN: &str =
    "export inline int g(S s) {\n  int r = s.k; if (sizeof(int *)) return r; return 1; }\n";
const IMPORTER: &str = "import m;\nstruct Own { struct Mine *p; };\nint h(S s) { return g(s); }\n";

/// An importer that replays a module has the lists of its text. One that
/// builds it from the declaration image, which does not carry them, says so
/// for the module's scopes and has its own.
#[test]
fn an_importer_has_recorded_lists_unless_an_image_restored_them() {
    let common = ["--target=x86_64-unknown-linux-gnu", "-std=c++20", "-w"];
    let lists = |dir: &str, g: &str, image: &str| {
        let d = scratch::scratch(dir);
        std::fs::write(d.join("m.cppm"), format!("{MODULE_HEAD}{g}")).unwrap();
        std::fs::write(d.join("u.cpp"), IMPORTER).unwrap();
        let out = kilnpp()
            .args(common)
            .args(["-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"])
            .current_dir(&d)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        let image_note = if g == PLAIN {
            "with a declaration image of 8 declarations"
        } else {
            "(no declaration image: a local class or enumeration"
        };
        assert!(err.contains(image_note), "{err}");

        let path = |f: &str| d.join(f).to_str().unwrap().to_owned();
        let mut args = common.map(str::to_owned).to_vec();
        args.extend([
            image.to_owned(),
            format!("-fmodule-file=m={}", path("m.pcm")),
            "-fsyntax-only".to_owned(),
            path("u.cpp"),
        ]);
        let rep = run_front_end("kiln++", &args, checked(), |fe| {
            let ast = fe.ast;
            assert_eq!(check_single_lexical_list(ast), Vec::<String>::new());
            let own = find_decl(ast, DeclKind::CXXRecord, "Own");
            let mine = find_decl(ast, DeclKind::CXXRecord, "Mine");
            assert_eq!(names_of(ast, lexical(ast, own)), ["Mine", "p"]);
            assert_eq!(ast.lexical_owner(mine), Ok(Some(own)));
            let tu: Vec<String> = names_of(ast, lexical(ast, ast.tu))
                .into_iter()
                .filter(|n| ["S", "Q", "g", "Own", "Mine", "h"].contains(&n.as_str()))
                .collect();
            (module_lists(ast), tu)
        })
        .unwrap();
        assert_eq!(rep.errors, 0, "{image}: {:?}", rep.first_error);
        rep.value.unwrap()
    };
    let (replayed, tu) = lists("replay_wp5596", PLACED, "-fno-kiln-bmi-image");
    let text = [r#"["Q", "p", "k"]"#, r#"["S"]"#, r#"["R", "r"]"#, r#"["V"]"#, "true true"];
    assert_eq!(replayed, text);
    assert_eq!(tu, ["Own", "h"], "`S` and `g` are in the lists of their `export` declarations");
    let (replayed, _) = lists("replay_plain_wp5596", PLAIN, "-fno-kiln-bmi-image");
    assert_eq!(replayed, [text[0], text[1], r#"["r"]"#, "[]", text[4]]);
    let (restored, tu) = lists("image_wp5596", PLAIN, "-fkiln-bmi-image");
    let none = "not recorded";
    assert_eq!(restored, [none, none, none, none, "false false"]);
    assert_eq!(tu, ["Own", "h"], "the unit's list is the importer's own");
}

/// The declaration image of a class that places another carries it as before:
/// three declarations, none refused.
#[test]
fn a_module_image_carries_a_unit_with_a_placed_class() {
    let d = scratch::scratch("census_wp5596");
    std::fs::write(
        d.join("m1.cppm"),
        "export module m1;\nexport struct S { struct Q *p; int k; };\n\
         export inline int g(S s) { return s.k; }\n",
    )
    .unwrap();
    let out = kilnpp()
        .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20", "-fkiln-bmi-image-census=all"])
        .args(["--precompile", "m1.cppm", "-o", "m1.pcm"])
        .current_dir(&d)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(err.contains("3 top-level declarations, 3 carried, 0 not"), "{err}");
}

/// How a unit gets the declarations it continues.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Before {
    Text,
    Pch,
    /// `import`, the module's text replayed.
    Replay,
    /// `import`, the module built from its declaration image.
    Image,
    /// An implementation unit of the module, each way.
    ReplayImpl,
    ImageImpl,
}

const BEFORE: [Before; 6] = [
    Before::Text,
    Before::Pch,
    Before::Replay,
    Before::Image,
    Before::ReplayImpl,
    Before::ImageImpl,
];

/// Parses `body` after `head`, checks the lists and runs `f`.
fn after<T: Send>(
    name: &str,
    how: Before,
    head: &str,
    body: &str,
    f: impl FnOnce(&Ast) -> T + Send,
) -> T {
    let checked_ast = |ast: &Ast| {
        assert_eq!(check_single_lexical_list(ast), Vec::<String>::new(), "{how:?}: {body}");
        f(ast)
    };
    let d = scratch::scratch(name);
    let image = match how {
        Before::Text => {
            return parse_cpp(&format!("{name}_text"), &format!("{head}{body}"), &[], checked_ast);
        }
        Before::Pch => {
            std::fs::write(d.join("h.h"), head).unwrap();
            return after_pch(&d, body, checked_ast);
        }
        Before::Replay | Before::ReplayImpl => "-fno-kiln-bmi-image",
        Before::Image | Before::ImageImpl => "-fkiln-bmi-image",
    };
    // The names of a module's own units are attached to it, those another
    // unit redeclares are not.
    let (open, close, unit) = match how {
        Before::ReplayImpl | Before::ImageImpl => ("export {", "}", "module m;"),
        _ => ("export extern \"C++\" {", "}", "import m;"),
    };
    std::fs::write(d.join("m.cppm"), format!("export module m;\n{open}\n{head}{close}\n")).unwrap();
    std::fs::write(d.join("u.cpp"), format!("{unit}\n{body}")).unwrap();
    let common = ["--target=x86_64-unknown-linux-gnu", "-std=c++23", "-w"];
    let out = kilnpp()
        .args(common)
        .args(["-v", "-fkiln-bmi-image", "--precompile", "m.cppm", "-o", "m.pcm"])
        .current_dir(&d)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    let builds_image = matches!(how, Before::Image | Before::ImageImpl);
    assert!(out.status.success(), "{err}");
    assert!(!builds_image || err.contains("with a declaration image of"), "{err}");
    let path = |f: &str| d.join(f).to_str().unwrap().to_owned();
    let mut args = common.map(str::to_owned).to_vec();
    args.extend([
        image.to_owned(),
        format!("-fmodule-file=m={}", path("m.pcm")),
        "-fsyntax-only".to_owned(),
        path("u.cpp"),
    ]);
    let rep = run_front_end("kiln++", &args, checked(), |fe| checked_ast(fe.ast)).unwrap();
    assert_eq!(rep.errors, 0, "{how:?}: {:?}", rep.first_error);
    rep.value.unwrap()
}

/// The `n`th declaration from the end of the namespace `name`.
fn block_from_end(ast: &Ast, name: &str, n: usize) -> DeclId {
    let is_block =
        |&d: &DeclId| ast.decls.get(d).kind() == DeclKind::Namespace && name_of(ast, d) == name;
    ast.decls.ids().filter(is_block).collect::<Vec<_>>().into_iter().rev().nth(n).unwrap()
}

const OUT_OF_LINE_HEAD: &str = "template<class T> struct Box { };\n\
    namespace n { struct S { struct I; static int x; enum E2 : int; \
    void f() noexcept(sizeof(int *) == 8); }; }\n";

/// The parts of an out-of-line declaration after the name it declares, where
/// lookup is in the member's scope and the text is not: an initializer, a base
/// clause, an enumerator and a `noexcept`.
const OUT_OF_LINE: &str = "int @S::x = sizeof(struct Q0 *);\n\
    struct @S::I : Box<struct Q1 *> { };\n\
    enum @S::E2 : int { e2 = sizeof(struct Q2 *) };\n\
    void @S::f() noexcept(sizeof(struct Q3 *) == 8) { }\n";

/// A class first declared in an out-of-line declaration is in the list of the
/// block the declaration is written in, with the namespace from this text, a
/// precompiled header, a replayed module and a declaration image, and in a
/// second block of the namespace.
#[test]
fn an_out_of_line_declaration_lists_its_classes_where_it_is_written() {
    let again = "namespace pad { int k; }\nnamespace n { struct Q4 *p4; void g(struct Q5 *); }\n";
    let names = ["Q0", "Q1", "Q2", "Q3", "Q4", "Q5", "x", "I", "E2", "f", "p4", "g"];
    for how in BEFORE {
        for second_block in [false, true] {
            let (open, qual, close) =
                if second_block { ("namespace n {\n", "", "}\n") } else { ("", "n::", "") };
            let body = format!("{open}{}{close}{again}", OUT_OF_LINE.replace('@', qual));
            after("out_of_line_wp5596", how, OUT_OF_LINE_HEAD, &body, |ast| {
                let at = if second_block { block_from_end(ast, "n", 1) } else { ast.tu };
                let last = block_from_end(ast, "n", 0);
                let written = |c| {
                    let mut l = names_of(ast, lexical(ast, c));
                    l.retain(|n| names.contains(&n.as_str()));
                    l
                };
                assert_eq!(written(at), ["x", "Q0", "I", "Q1", "E2", "Q2", "Q3", "f"], "{how:?}");
                assert_eq!(written(last), ["Q4", "p4", "Q5", "g"], "{how:?}");
                for (q, c) in [("Q0", at), ("Q1", at), ("Q2", at), ("Q3", at), ("Q4", last)] {
                    let d = find_decl(ast, DeclKind::CXXRecord, q);
                    assert_eq!(ast.lexical_owner(d), Ok(Some(c)), "{how:?}: {q}");
                }
            });
        }
    }
}

/// The attributes after the `}` of a class are not in its body, unlike in
/// clang's dump: a class they declare is listed around the class.
#[test]
fn a_trailing_attribute_lists_its_class_around_the_class() {
    let attr = "__attribute__((aligned(sizeof(struct Q0 *))))";
    let owner = |src: String, kind, name: &str| {
        parse_cpp("trailing_attr_wp5596", &src, &[], |ast| {
            let c = if name.is_empty() { ast.tu } else { find_decl(ast, kind, name) };
            let q = find_decl(ast, DeclKind::CXXRecord, "Q0");
            assert_eq!(ast.lexical_owner(q), Ok(Some(c)), "{src}");
            names_of(ast, lexical(ast, c).filter(|&d| !ast.decls.get(d).has(DeclFlags::IMPLICIT)))
        })
    };
    let unit = format!("struct S {{ int a; }} {attr}; int k;\n");
    assert_eq!(owner(unit, DeclKind::CXXRecord, ""), ["S", "Q0", "k"]);
    let block = format!("namespace n {{ struct S {{ int a; }} {attr} v; }}\n");
    assert_eq!(owner(block, DeclKind::Namespace, "n"), ["S", "Q0", "v"]);
    let nested = format!("struct O {{ struct S {{ int a; }} {attr}; int k; }};\n");
    assert_eq!(owner(nested, DeclKind::CXXRecord, "O"), ["S", "Q0", "k"]);
    let local = format!("void f() {{ struct S {{ int a; }} {attr} v; }}\n");
    parse_cpp("trailing_attr_local_wp5596", &local, &[], |ast| {
        let body = compound_children(ast, find_fn_body(ast, "f"));
        assert_eq!(decl_stmt_names(ast, body[0]), ["S", "Q0", "v"]);
    });
}

/// A misplaced class is found by the check of `KILN_VERIFY_LEXICAL_LISTS` in a
/// compile, and only with it: the verifier runs, at every kind of job.
#[test]
fn a_misplaced_class_fails_the_compile_that_is_checked() {
    let d = scratch::scratch("fault_wp5596");
    std::fs::write(d.join("t.cpp"), "struct S { struct Q *p; };\nstruct Q *q;\n").unwrap();
    std::fs::write(d.join("h.h"), "struct S { struct Q *p; };\n").unwrap();
    let run = |args: &[&str], vars: &[(&str, &str)]| {
        let out = kilnpp()
            .args(["--target=x86_64-unknown-linux-gnu", "-std=c++20"])
            .args(args)
            .env_remove("KILN_VERIFY_LEXICAL_LISTS")
            .envs(vars.iter().copied())
            .current_dir(&d)
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8(out.stderr).unwrap())
    };
    let (fault, verify) = (("KILN_FAULT_LEXICAL_LISTS", "Q"), ("KILN_VERIFY_LEXICAL_LISTS", "1"));
    let jobs: [&[&str]; 3] = [
        &["-fsyntax-only", "t.cpp"],
        &["-S", "-emit-llvm", "-o", "t.ll", "t.cpp"],
        &["-x", "c++-header", "h.h", "-o", "h.pch"],
    ];
    for job in jobs {
        for vars in [&[][..], &[verify], &[fault], &[("KILN_FAULT_LEXICAL_LISTS", "P"), verify]] {
            assert_eq!(run(job, vars), (true, String::new()), "{job:?} {vars:?}");
        }
        let (ok, err) = run(job, &[fault, verify]);
        assert!(!ok, "{job:?}");
        assert!(
            err.contains(":1:19: error: kiln internal check failed (lexical lists): CXXRecord ")
                && err.contains("'Q' is written directly in CXXRecord ")
                && err.contains("'S' and not listed there"),
            "{job:?}: {err}"
        );
        assert_eq!(err.matches("error:").count(), 1, "{job:?}: {err}");
    }
}

/// The lists of an included file are in the dump of all files only.
#[test]
fn the_dump_leaves_out_the_lists_of_an_included_file() {
    let d = scratch::scratch("dump_include_wp5596");
    std::fs::write(d.join("h.h"), "struct H { struct Q *p; };\n").unwrap();
    std::fs::write(d.join("t.cpp"), "#include \"h.h\"\nstruct S { struct R *p; };\n").unwrap();
    let lists = |opt: &str| {
        let out = kilnpp()
            .args(["--target=x86_64-unknown-linux-gnu", "-fsyntax-only", opt, "t.cpp"])
            .current_dir(&d)
            .output()
            .unwrap();
        assert!(out.status.success());
        let out = String::from_utf8(out.stdout).unwrap();
        let section = out.split_once("LexicalLists:\n").unwrap().1;
        section.lines().filter(|l| l.contains("members of ")).map(str::to_owned).collect::<Vec<_>>()
    };
    let all = lists("-fdump-ast=lexical,all-files");
    assert!(all.contains(&"  members of H: Q, H::p".to_owned()), "{all:?}");
    let main = lists("-fdump-ast=lexical");
    assert!(main.contains(&"  members of S: R, S::p".to_owned()), "{main:?}");
    assert!(!main.iter().any(|l| l.contains("of H:")), "{main:?}");
}

/// The declarations `Ast::is_written_out_of_line` is true for, sorted.
fn out_of_line(ast: &Ast) -> Vec<String> {
    let found = ast.decls.ids().filter(|&d| ast.is_written_out_of_line(d));
    let mut l: Vec<String> =
        found.map(|d| format!("{:?} {}", ast.decls.get(d).kind(), name_of(ast, d))).collect();
    l.sort();
    l
}

/// Checks the answers for `head` and `rest` parsed as text, from a precompiled
/// header, and from a module that exports `head`, replayed and (`image`) built
/// from its declaration image.
fn check_out_of_line(head: &str, rest: &str, image: bool, want: &[&str]) {
    let text = format!("{head}\n{rest}\n");
    let module = format!("{head}\n}} extern \"C++\" {{\n{rest}\n");
    for how in [Before::Text, Before::Pch, Before::Replay, Before::Image] {
        if how == Before::Image && !image {
            continue;
        }
        let src = if how == Before::Text || how == Before::Pch { &text } else { &module };
        let got = after("is_out_of_line_wp5596", how, src, "int z;\n", |ast| {
            for d in ast.decls.ids() {
                let placed = ast.is_lexically_placed_tag(d);
                assert!(!placed || !ast.is_written_out_of_line(d), "{how:?}: {src}");
                // A template carries the friend mark of its pattern.
                let friend = |d: DeclId| ast.decls.get(d).misc().friend();
                if let Some(pattern) = ast.template_info(d).and_then(|t| t.pattern) {
                    assert_eq!(friend(d), friend(pattern), "{how:?}: {src}");
                }
            }
            out_of_line(ast)
        });
        assert_eq!(got, want, "{how:?}: {src}");
    }
}

#[test]
fn a_reopened_namespace_is_not_out_of_line() {
    let src =
        "namespace b { inline namespace c { struct Z; } } namespace b { namespace c { int y; } }";
    check_out_of_line(src, "", true, &[]);
    check_out_of_line("extern \"C++\" { namespace a { } } namespace a { int x; }", "", true, &[]);
    check_out_of_line("namespace a::b { int x; } namespace a::b { int y; }", "", true, &[]);
}

/// A friend is declared in the class, with a qualified name too.
#[test]
fn a_friend_is_not_out_of_line() {
    let src = "namespace n { struct S { friend void ff(int); friend void hidden(S) { } \
               friend struct G; template<class T> friend void tf(T); \
               template<class T> friend struct TG; }; }";
    check_out_of_line(src, "", true, &[]);
    let decls = "namespace m { struct F; void qf(int); template<class T> void tf(T); \
                 template<class T> struct TG; }\n";
    for friend in [
        "friend void m::qf(int);",
        "template<class T> friend void m::tf(T);",
        "friend struct m::F;",
        "template<class T> friend struct m::TG;",
        "friend void m::tf<int>(int);",
    ] {
        let image = !friend.contains('<') || friend.starts_with("template");
        check_out_of_line(decls, &format!("struct S {{ {friend} }};"), image, &[]);
    }
}

/// Parses `src` as C17, checks the lists and runs `f`.
fn parse_c<T: Send>(name: &str, src: &str, f: impl FnOnce(&Ast) -> T + Send) -> T {
    let d = scratch::scratch(name);
    let path = d.join("t.c");
    std::fs::write(&path, src).unwrap();
    let args = ["--target=x86_64-unknown-linux-gnu", "-std=c17", "-fsyntax-only", "-w"];
    let args: Vec<String> =
        args.iter().copied().chain([path.to_str().unwrap()]).map(str::to_owned).collect();
    let rep = run_front_end("kiln", &args, checked(), |fe| {
        assert_eq!(check_single_lexical_list(fe.ast), Vec::<String>::new());
        f(fe.ast)
    })
    .unwrap();
    assert_eq!(rep.errors, 0, "{:?}", rep.first_error);
    rep.value.unwrap()
}

/// A tag in a C structure: the compiler's list of the structure has it.
#[test]
fn a_tag_in_a_c_structure_is_not_out_of_line() {
    let src = "struct S { struct P0 *p; enum E0 { e } k; };\n";
    parse_c("c_out_of_line_wp5596", src, |ast| {
        let p = find_decl(ast, DeclKind::CXXRecord, "P0");
        let s = find_decl(ast, DeclKind::CXXRecord, "S");
        assert_eq!(ast.lexical_owner(p), Ok(Some(s)));
        assert_ne!(ast.decls.get(p).ctx(), Some(s));
        assert!(!ast.is_lexically_placed_tag(p));
        assert_eq!(out_of_line(ast), Vec::<String>::new());
    });
}

/// The parts of a class defined after it, and what they first declare, which is
/// placed and not out of line.
#[test]
fn a_member_defined_after_its_class_is_out_of_line() {
    let rest = OUT_OF_LINE.replace('@', "n::");
    check_out_of_line(
        OUT_OF_LINE_HEAD,
        &rest,
        false,
        &["CXXMethod f", "CXXRecord I", "Enum E2", "Var x"],
    );
    let src = "struct C { template<class T> void t(T); template<class T> struct CT; };\n\
               template<class T> struct D { void m(); static int s; };";
    let rest = "template<class T> void C::t(T) { } template<class T> struct C::CT { };\n\
               template<class T> void D<T>::m() { } template<class T> int D<T>::s = 1;";
    let want = [
        "CXXMethod m",
        "CXXMethod t",
        "CXXRecord CT",
        "ClassTemplate CT",
        "FunctionTemplate t",
        "Var s",
    ];
    check_out_of_line(src, rest, true, &want);
}

#[test]
fn an_explicit_specialization_is_out_of_line_if_its_name_is_qualified() {
    let decls = "namespace n { template<class T> struct X; template<class T> void f(T); \
                 template<class T> int v = 0; }\n";
    let rest = "template<> struct n::X<int> { }; template<> void n::f(int) { } \
                template<> int n::v<int> = 1;";
    check_out_of_line(decls, rest, true, &["CXXRecord X", "Function f", "Var v"]);
    let rest = "namespace n { template<> struct X<int> { }; }";
    check_out_of_line(decls, rest, true, &[]);
    // An explicit instantiation is no declaration of its own; an image has none.
    let src = "namespace n { template<class T> struct X { }; }";
    check_out_of_line(src, "template struct n::X<int>;", false, &[]);
}

#[test]
fn a_block_scope_declaration_is_not_out_of_line() {
    check_out_of_line("void f() { void g(); extern int v; }", "", false, &[]);
}

#[test]
fn a_using_declaration_is_not_out_of_line() {
    let src = "namespace n { int x; enum E { e }; struct B { int k; }; } using n::x; \
               using enum n::E; struct D : n::B { using n::B::k; }; \
               template<class T> struct U : T { using T::a; using typename T::b; };";
    check_out_of_line(src, "", true, &[]);
}

/// The answer is about the name: true inside the namespace it names.
#[test]
fn a_qualified_name_in_its_own_namespace_is_out_of_line() {
    check_out_of_line("", "namespace n { void f(); void n::f() { } }", true, &["Function f"]);
    check_out_of_line("void g();", "void ::g() { }", true, &["Function g"]);
}

/// What recovery drops is no fault of the lists: a unit with an error has its
/// own diagnostics under the check and nothing else.
#[test]
fn a_unit_with_an_error_has_only_its_own_diagnostics() {
    let d = scratch::scratch("unit_errors_wp5596");
    for src in [
        "auto x = [cx = 1](int a) > int { return 0; };",
        "struct S { int x = [cx = 1](int a) > int { return 0; }; };",
        "int f() { template for (auto i : {1, 2}) { \
         []() { enum v14 : int { e15 = (int)decltype(i)::nope }; }(); } return 0; }",
    ] {
        std::fs::write(d.join("t.cpp"), src).unwrap();
        let errors = |verify: bool| {
            let mut c = kilnpp();
            c.args(["--target=x86_64-unknown-linux-gnu", "-std=c++26", "-fsyntax-only", "t.cpp"]);
            c.env_remove("KILN_VERIFY_LEXICAL_LISTS").current_dir(&d);
            if verify {
                c.env("KILN_VERIFY_LEXICAL_LISTS", "1");
            }
            let out = c.output().unwrap();
            assert_eq!(out.status.code(), Some(1), "{src}");
            String::from_utf8(out.stderr).unwrap()
        };
        let own = errors(false);
        assert!(own.contains("error:"), "{src}: {own}");
        assert_eq!(errors(true), own, "{src}");
    }
}

/// The body of an explicit specialization the module names and the importer
/// defines is the importer's text: all of its members are recorded, though an
/// image restored the class itself.
#[test]
fn a_specialization_the_importer_defines_is_recorded() {
    let head = "template<class T> struct X; extern X<int> *gp;\n";
    let body = "template<> struct X<int> { struct Q0 *p; int g(struct Q1 *) { return 0; } \
                struct N { struct Q2 *q; }; };\n";
    for how in BEFORE {
        after("importer_specialization_wp5596", how, head, body, |ast| {
            let class = ast.decls.ids().find(|&d| {
                ast.spec_info(d).is_some() && ast.decls.get(d).kind() == DeclKind::CXXRecord
            });
            let x = class.unwrap();
            let written = |c| {
                let l = ast.lexical_members(c).unwrap();
                names_of(ast, l.filter(|&d| !ast.decls.get(d).has(DeclFlags::IMPLICIT)))
            };
            assert_eq!(written(x), ["Q0", "p", "Q1", "g", "N"], "{how:?}");
            for (kind, name) in [
                (DeclKind::CXXRecord, "Q0"),
                (DeclKind::Field, "p"),
                (DeclKind::CXXRecord, "Q1"),
                (DeclKind::CXXMethod, "g"),
                (DeclKind::CXXRecord, "N"),
            ] {
                let owner = ast.lexical_owner(find_decl(ast, kind, name));
                assert_eq!(owner, Ok(Some(x)), "{how:?}: {name}");
            }
            assert_eq!(written(find_decl(ast, DeclKind::CXXRecord, "N")), ["Q2", "q"]);
            assert_eq!(ast.lexical_owner(x), Ok(Some(ast.tu)), "{how:?}");
            assert!(lexical(ast, ast.tu).any(|d| d == x), "{how:?}");
        });
    }
}

/// Each reason for which a class is not compared with the text, by a program
/// and the number of its classes.
#[test]
fn a_class_that_is_not_compared_with_the_text_is_counted() {
    let d = scratch::scratch("text_skips_wp5596");
    let run = |kiln: &str, args: &[&str]| {
        let out = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name(kiln))
            .args(["--target=x86_64-unknown-linux-gnu", "-w"])
            .args(args)
            .env("KILN_VERIFY_LEXICAL_LISTS", "1")
            .current_dir(&d)
            .output()
            .unwrap();
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(!err.contains("lexical lists"), "{args:?}: {err}");
        let out = String::from_utf8(out.stdout).unwrap();
        let lines = out.lines().filter(|l| l.contains("compared with the text"));
        lines.map(|l| l.trim().to_owned()).collect::<Vec<_>>()
    };
    let write = |name: &str, text: &str| std::fs::write(d.join(name), text).unwrap();
    let dump = ["-fsyntax-only", "-fdump-ast=lexical"];
    let of = |n: u32, skips: &[&str]| {
        let mut l = vec![format!("compared with the text: {n}")];
        l.extend(skips.iter().map(|s| format!("not compared with the text, {s}")));
        l
    };
    write("plain.cpp", "struct S { struct Q *p; }; void f() { struct R *r; }\n");
    assert_eq!(run("kiln++", &[&dump[..], &["plain.cpp"]].concat()), of(3, &[]));

    write("macro.cpp", "#define D struct S { struct Q *p; };\nD\nstruct T { struct R *p; };\n");
    let got = run("kiln++", &[&dump[..], &["macro.cpp"]].concat());
    assert_eq!(got, of(2, &["SameExpansion: 2"]));

    write("h.h", "struct H { struct P *p; };\n");
    run("kiln++", &["-x", "c++-header", "h.h", "-o", "h.pch"]);
    let got = run("kiln++", &[&dump[..], &["-include-pch", "h.pch", "plain.cpp"]].concat());
    assert_eq!(got, of(3, &["BeforeParse: 2"]));

    write("m.cppm", "export module m; export struct M { struct Q *p; };\n");
    write("import.cpp", "import m; struct S { struct R *p; };\n");
    let image = ["-std=c++20", "-fkiln-bmi-image"];
    run("kiln++", &[&image[..], &["--precompile", "m.cppm", "-o", "m.pcm"]].concat());
    let got =
        run("kiln++", &[&image[..], &dump, &["-fmodule-file=m=m.pcm", "import.cpp"]].concat());
    assert_eq!(got, of(2, &["Restored: 2"]));

    write("e.c", "struct S { struct P *p; }; enum E { A = sizeof(struct Q *) };\n");
    let got = run("kiln", &[&dump[..], &["e.c"]].concat());
    assert_eq!(got, of(3, &["CEnumerator: 1"]));

    write("error.cpp", "struct S { struct Q *p; }; int i = j;\n");
    let got = run("kiln++", &[&dump[..], &["error.cpp"]].concat());
    assert_eq!(got, of(0, &["UnitErrors: 2"]));
}

/// C: the attributes after the `}` of a structure are outside it, so the
/// compiler's list around the structure has a tag they first declare, and a
/// later use of the tag finds it.
#[test]
fn a_trailing_attribute_in_c_lists_its_tag_around_the_structure() {
    let src = "struct S { struct P0 *p; } __attribute__((aligned(sizeof(struct P1 *))));\n\
               struct P1 *q;\n\
               union U { int i; struct I { int j; } __attribute__((aligned(sizeof(struct P2 *)))) k; };\n\
               void f(void) {\n\
                 struct L { int i; } __attribute__((aligned(sizeof(struct P3 *)))) l;\n\
                 struct P3 *r;\n\
               }\n";
    parse_c("c_trailing_attribute_wp5596", src, |ast| {
        let of = |name| names_of(ast, ast.decls.members(find_decl(ast, DeclKind::CXXRecord, name)));
        let unit = ast.decls.members(ast.tu);
        let unit = names_of(ast, unit.filter(|&d| !ast.decls.get(d).has(DeclFlags::IMPLICIT)));
        assert_eq!(unit, ["S", "P1", "q", "U", "f"]);
        assert_eq!(of("S"), ["P0", "p"]);
        assert_eq!(of("U"), ["i", "I", "P2", "k"]);
        assert_eq!(of("I"), ["j"]);
        assert_eq!(of("L"), ["i"]);
        let stmts = compound_children(ast, find_fn_body(ast, "f"));
        // The class lists are the compiler's own; a statement's never is.
        assert_eq!(ast.changed_lexical_lists(), [LexicalList::DeclStmt(stmts[0])]);
        assert_eq!(decl_stmt_names(ast, stmts[0]), ["L", "P3", "l"]);
        assert_eq!(decl_stmt_names(ast, stmts[1]), ["r"]);
        // One declaration each: the later use found it.
        for name in ["P1", "P2", "P3"] {
            let n = ast.decls.ids().filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::CXXRecord && name_of(ast, d) == name
            });
            assert_eq!(n.count(), 1, "{name}");
        }
    });
    // A precompiled header restores the lists of the text.
    let d = scratch::scratch("c_trailing_attribute_pch_wp5596");
    std::fs::write(d.join("h.h"), src).unwrap();
    std::fs::write(d.join("t.c"), "struct P1 *last;\n").unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args(["--target=x86_64-unknown-linux-gnu", "-std=c17", "-w"])
            .args(args)
            .current_dir(&d)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let dump = "-fdump-ast=ids,implicit,all-files,lexical";
    run(&["-x", "c-header", "h.h", "-o", "h.pch"]);
    let text = run(&["-fsyntax-only", dump, "-include", "h.h", "t.c"]);
    assert!(text.contains("CXXRecordDecl") && text.contains(": L#"), "{text}");
    assert_eq!(run(&["-fsyntax-only", dump, "-include-pch", "h.pch", "t.c"]), text);
}

/// Text that is not plain braces of one file: thread-safety attributes, whose
/// arguments are parsed after the class; braces that an included file opens and
/// closes; the fragments of a module unit, which open no context. All of it is
/// compared with the text.
#[test]
fn delayed_attributes_includes_and_fragments_are_compared_with_the_text() {
    // The name of a list, and what is in it.
    type Want = (&'static str, &'static [&'static str]);
    let d = scratch::scratch("text_places_wp5596");
    let write = |name: &str, text: &str| std::fs::write(d.join(name), text).unwrap();
    write("member.inc", "struct Q9 *inner;\n");
    write("reopen.inc", "struct Q7 *w; }\nnamespace k {\n");
    let programs: [(&str, &str, &[Want]); 3] = [
        (
            "tsa.cpp",
            "struct __attribute__((capability(\"m\"))) M {};\n\
             struct S { M m; int x __attribute__((guarded_by(((void)sizeof(struct Q0 *), m))));\n\
               void f() __attribute__((requires_capability(((void)(struct Q1 *)0, m)))) {\n\
                 struct Q2 *z; } int last; };\n\
             M gm; int gx __attribute__((guarded_by(((void)sizeof(struct Q3 *), gm))));\n",
            &[
                ("", &["M", "S", "gm", "Q3", "gx"]),
                ("S", &["S::m", "S::x", "S::f", "S::last", "Q0", "Q1"]),
            ],
        ),
        (
            "inc.cpp",
            "struct S {\n#include \"member.inc\"\n};\nnamespace k {\n#include \"reopen.inc\"\n\
             struct Q8 *z; }\nnamespace a::b { struct Q6 *v; }\n",
            &[("S", &["Q9", "S::inner"])],
        ),
        (
            "fragments.cppm",
            "module;\nstruct G { struct Q0 *p; }; struct Q1 *q;\nexport module m;\n\
             struct Q2 *r; export struct X { struct Q3 *p; };\nmodule :private;\n\
             struct Q4 *s; struct Y { struct Q5 *p; };\n",
            &[
                ("", &["G", "Q1", "q", "Q2", "r", "(Export)", "Q4", "s", "Y"]),
                ("(Export)", &["X"]),
                ("Y", &["Q5", "Y::p"]),
            ],
        ),
    ];
    for (name, text, lists) in programs {
        write(name, text);
        let out = kilnpp()
            .args(["--target=x86_64-unknown-linux-gnu", "-std=c++26", "-w", "-fsyntax-only"])
            .args(["-fkiln-written-refs", "-fdump-ast=lexical", name])
            .env("KILN_VERIFY_LEXICAL_LISTS", "1")
            .current_dir(&d)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let out = String::from_utf8(out.stdout).unwrap();
        assert!(!out.contains("not compared with the text"), "{name}: {out}");
        for (of, list) in lists {
            let of = if of.is_empty() { "the translation unit" } else { of };
            let line = format!("  members of {of}: {}\n", list.join(", "));
            assert!(out.contains(&line), "{name}: {line}{out}");
        }
    }
}

/// An explicit instantiation of a class is counted, each one the text has: the
/// class has the place of its first mention only. Its members and the
/// instantiation of a function or variable are not counted.
#[test]
fn explicit_instantiations_of_classes_are_counted() {
    let src = "template<class T> struct A { struct I { struct Q0 *p; }; void f() { } };\n\
               template<class T> void g() { } template<class T> int v = 0;\n\
               namespace n { template<class T> struct B { }; }\n\
               A<int> *a;\n\
               template struct A<int>;\n\
               extern template struct A<long>;\n\
               namespace n { extern template struct B<int>; template struct B<int>; }\n\
               extern \"C++\" { template struct A<long>; template struct A<char>::I; }\n\
               template void g<int>(); template int v<int>; template void A<short>::f();\n";
    parse_cpp("explicit_inst_wp5596", src, &[], |ast| {
        let check = ast.lexical_text_check().unwrap();
        // `A`, `I`, `Q0` and `B`.
        assert_eq!(check.compared, 4);
        let skips: Vec<_> = check.skips.iter().map(|(&why, &n)| (why, n)).collect();
        assert_eq!(skips, [(TextSkip::ExplicitInstantiation, 6)]);
    });
}

/// The body of a `requires`-expression has members but no lexical ones: each
/// declaration of a statement expression in it is listed once, by its
/// statement, whether or not an elaborated-type-specifier made it (WP-5944).
#[test]
fn requires_body_lists_no_declaration_of_a_statement_expression() {
    let src = "int f() { return requires(int p) { ({ int m = 1, n = 2; typedef int I;\n\
               struct Q { int a; }; struct R *r = nullptr; m; }); } ? 7 : 2; }\n\
               int g() { return requires { [] { int k = 1; return k; }(); } ? 7 : 2; }\n\
               template<class T> int h() { return requires { ({ T t = 1; t; }); } ? 7 : 2; }\n\
               int x = h<int>();\n";
    parse_cpp("requires_body_wp5944", src, &[], |ast| {
        assert_eq!(check_single_lexical_list(ast), Vec::<String>::new());
        let bodies =
            ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == DeclKind::RequiresExprBody);
        let bodies: Vec<DeclId> = bodies.collect();
        assert!(bodies.len() >= 3);
        assert!(bodies.iter().all(|&b| lexical(ast, b).next().is_none()));
        let has = |s: &str| ast.members(bodies[0]).any(|d| name_of(ast, d) == s);
        assert!(["m", "n", "I", "Q"].into_iter().all(has));
        let listed: Vec<String> = stmt_ids(ast)
            .filter(|&s| ast.stmts.get(s).kind() == StmtKind::DeclStmt)
            .flat_map(|s| names_of(ast, ast.stmt_lexical_decls(s).unwrap()))
            .collect();
        for name in ["m", "n", "I", "Q", "R", "r", "k"] {
            assert_eq!(listed.iter().filter(|&l| l == name).count(), 1, "{name}: {listed:?}");
        }
    });
}
