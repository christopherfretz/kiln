//! Contract tests for `ParamData::DEFAULT_ARG_PENDING` and
//! `ParamData::default_arg` (spec/ast.md §16.10, spec/sema-templates.md §6.4;
//! WP-5474).
//!
//! Readers must inspect the pair `(param.default_arg, param.flags &
//! ParamData::DEFAULT_ARG_PENDING)` rather than the flag bit alone:
//! - `(None, true)` means the parameter has a default argument that has not
//!   been materialized yet (unparsed before class replay, or deferred under
//!   [temp.inst]/12 because no use needed it, or reset after a failed
//!   instantiation that reported an error diagnostic).
//! - `(Some(_), true)` means the default was parsed late or instantiated on
//!   demand; the flag bit persists once set.
//! - `(Some(_), false)` means the default was parsed in place (or imported
//!   already materialized from a module declaration image).
//! - `(None, false)` means the parameter carries no default on this
//!   declaration.
#![forbid(unsafe_code)]

mod scratch;

use std::io::Write;
use std::sync::{Arc, Mutex};

use kiln_ast::Ast;
use kiln_ast::decl::{DeclFlags, DeclKind, ParamData};
use kiln_ast::ids::DeclId;
use kiln_ast::templates::SpecKind;
use kiln_driver::front_end::{FrontEndOptions, FrontEndReport, run_front_end};

use scratch::scratch;

#[derive(Clone)]
struct SharedVec(Arc<Mutex<Vec<u8>>>);

impl Write for SharedVec {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn run_driver(args: &[String]) -> (i32, String, String) {
    let out = Arc::new(Mutex::new(Vec::<u8>::new()));
    let err = Arc::new(Mutex::new(Vec::<u8>::new()));
    let io = kiln_driver::Io {
        stdout: Box::new(SharedVec(Arc::clone(&out))),
        stderr: kiln_driver::SharedWriter::new(SharedVec(Arc::clone(&err))),
        stdin: Box::new(std::io::empty()),
    };
    let code = kiln_driver::run(args, io);
    let stdout = String::from_utf8_lossy(&out.lock().unwrap()).into_owned();
    let stderr = String::from_utf8_lossy(&err.lock().unwrap()).into_owned();
    (code, stdout, stderr)
}

/// The `(default_arg.is_some(), has_pending_bit)` pair for one `ParmVar`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ParamRow {
    fn_decl: DeclId,
    fn_kind: DeclKind,
    spec_kind: Option<SpecKind>,
    member_spec_kind: Option<SpecKind>,
    is_pattern: bool,
    idx: u16,
    name: String,
    pair: (bool, bool),
}

fn is_template_pattern(ast: &Ast, d: DeclId) -> bool {
    ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX)
        || ast.decls.ids().any(|t| {
            ast.decls.get(t).kind() == DeclKind::FunctionTemplate
                && ast.template_info(t).is_some_and(|ti| ti.pattern == Some(d))
        })
}

fn params_of_named_fn(ast: &Ast, fn_name: &str) -> Vec<ParamRow> {
    let mut out = Vec::new();
    for d in ast.decls.ids() {
        let node = ast.decls.get(d);
        if !node.kind().is_function() {
            continue;
        }
        if node.name().as_ident().is_none_or(|s| ast.symbols().as_str(s) != fn_name) {
            continue;
        }
        push_fn_params(ast, d, &mut out);
    }
    out
}

fn params_of_kind(ast: &Ast, kind: DeclKind) -> Vec<ParamRow> {
    let mut out = Vec::new();
    for d in ast.decls.ids() {
        if ast.decls.get(d).kind() == kind {
            push_fn_params(ast, d, &mut out);
        }
    }
    out
}

fn push_fn_params(ast: &Ast, d: DeclId, out: &mut Vec<ParamRow>) {
    let node = ast.decls.get(d);
    let Some(fd) = ast.decls.function(d) else { return };
    let spec_kind = ast.spec_info(d).map(|(_, i)| i.kind);
    let member_spec_kind = ast.member_spec_info(d).map(|(_, i)| i.kind);
    let is_pattern = is_template_pattern(ast, d);
    for p in ast.lists.iter::<DeclId>(fd.params) {
        let Some(pd) = ast.decls.param(p) else { continue };
        let name = ast
            .decls
            .get(p)
            .name()
            .as_ident()
            .map(|s| ast.symbols().as_str(s).to_owned())
            .unwrap_or_default();
        out.push(ParamRow {
            fn_decl: d,
            fn_kind: node.kind(),
            spec_kind,
            member_spec_kind,
            is_pattern,
            idx: pd.index,
            name,
            pair: (pd.default_arg.is_some(), pd.flags & ParamData::DEFAULT_ARG_PENDING != 0),
        });
    }
}

fn parse_unit_report<F, R>(tag: &str, src: &str, extra: &[&str], inspect: F) -> FrontEndReport<R>
where
    F: FnOnce(&Ast) -> R + Send,
    R: Send,
{
    let dir = scratch(tag);
    let path = dir.join("t.cpp");
    std::fs::write(&path, src).unwrap();
    let mut cl: Vec<String> = vec![
        "-fsyntax-only".into(),
        "--target=aarch64-unknown-linux-gnu".into(),
        "-std=c++20".into(),
    ];
    cl.extend(extra.iter().map(|s| (*s).to_owned()));
    cl.push(path.to_str().unwrap().to_owned());
    run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| inspect(fe.ast))
        .expect("run_front_end")
}

fn parse_unit<F, R>(tag: &str, src: &str, extra: &[&str], inspect: F) -> (u32, Vec<String>, R)
where
    F: FnOnce(&Ast) -> R + Send,
    R: Send,
{
    let rep = parse_unit_report(tag, src, extra, inspect);
    let msgs = rep.diagnostics.iter().map(|d| d.message.clone()).collect();
    (rep.errors, msgs, rep.value.expect("complete unit"))
}

/// Finds the single specialization parameter matching `(spec_kind, member_spec_kind, idx)`.
fn spec_param(
    rows: &[ParamRow],
    spec: Option<SpecKind>,
    mspec: Option<SpecKind>,
    idx: u16,
) -> &ParamRow {
    let matches: Vec<_> = rows
        .iter()
        .filter(|r| {
            !r.is_pattern && r.spec_kind == spec && r.member_spec_kind == mspec && r.idx == idx
        })
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected exactly 1 specialization param (spec={spec:?}, mspec={mspec:?}, idx={idx}), got {matches:?}\nall rows: {rows:?}"
    );
    matches[0]
}

// =========================================================================
// Core Contract 1a: Function template specializations, class template
// member functions, member function templates, and parameters after packs
// =========================================================================

#[test]
fn contract_1a_function_template_specializations() {
    let tmpl = "template <class T> int f(T a, int x = sizeof(T)) { return (int)a + x; }\n";

    // Unused default: all arguments supplied. Primary pattern carries (Some, false)
    // (parsed in place); specialization defers with (None, true).
    let (errs, _, rows) =
        parse_unit("1a-fn-unused", &format!("{tmpl}int u() {{ return f(1, 2); }}\n"), &[], |ast| {
            params_of_named_fn(ast, "f")
        });
    assert_eq!(errs, 0);
    let pat_x = rows.iter().find(|r| r.is_pattern && r.idx == 1).expect("pattern param x");
    assert_eq!(pat_x.pair, (true, false));
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 0).pair,
        (false, false)
    );
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, true)
    );

    // Used default: omitted argument materialized; pending bit persists.
    let (errs, _, rows) =
        parse_unit("1a-fn-used", &format!("{tmpl}int u() {{ return f(1); }}\n"), &[], |ast| {
            params_of_named_fn(ast, "f")
        });
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );
}

#[test]
fn contract_1a_class_member_and_member_template_and_pack() {
    // Member function of a class template specialization.
    let cls = "template <class T> struct S { int m(int x = sizeof(T)) { return x; } };\n";
    let (errs, _, rows) = parse_unit(
        "1a-cls-unused",
        &format!("{cls}int u() {{ S<int> s; return s.m(2); }}\n"),
        &[],
        |ast| params_of_named_fn(ast, "m"),
    );
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, None, Some(SpecKind::ImplicitInstantiation), 0).pair,
        (false, true)
    );

    let (errs, _, rows) = parse_unit(
        "1a-cls-used",
        &format!("{cls}int u() {{ S<int> s; return s.m(); }}\n"),
        &[],
        |ast| params_of_named_fn(ast, "m"),
    );
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, None, Some(SpecKind::ImplicitInstantiation), 0).pair,
        (true, true)
    );

    // Member function template.
    let mft =
        "struct S { template <class T> int m(T a, int x = sizeof(T)) { return (int)a + x; } };\n";
    let (errs, _, rows) = parse_unit(
        "1a-mft-unused",
        &format!("{mft}int u() {{ S s; return s.m(1, 2); }}\n"),
        &[],
        |ast| params_of_named_fn(ast, "m"),
    );
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, true)
    );

    let (errs, _, rows) = parse_unit(
        "1a-mft-used",
        &format!("{mft}int u() {{ S s; return s.m(1); }}\n"),
        &[],
        |ast| params_of_named_fn(ast, "m"),
    );
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    // Parameter after an expanded parameter pack (shifted index).
    let pack =
        "template <class... Ts> int f(Ts... ts, int x = 42) { (void)sizeof...(ts); return x; }\n";
    let (errs, _, rows) = parse_unit(
        "1a-pack-unused",
        &format!("{pack}int u() {{ return f<int, long>(1, 2L, 7); }}\n"),
        &[],
        |ast| params_of_named_fn(ast, "f"),
    );
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 0).pair,
        (false, false)
    );
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, false)
    );
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 2).pair,
        (false, true)
    );

    let (errs, _, rows) = parse_unit(
        "1a-pack-used",
        &format!("{pack}int u() {{ return f<int, long>(1, 2L); }}\n"),
        &[],
        |ast| params_of_named_fn(ast, "f"),
    );
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 2).pair,
        (true, true)
    );
}

// =========================================================================
// Core Contract 1b: Explicit specializations inheriting primary's defaults
// (explicit args, deduced empty <>, and out-of-line member specialization)
// =========================================================================

#[test]
fn contract_1b_explicit_specializations() {
    // Shape 1: explicit template argument list.
    let s1 = "struct R {}; struct X {};\n\
              template <class T> R f(T &&, bool a = false, bool b = false);\n\
              template <> inline R f<X>(X &&x, bool a, bool b) { (void)x; (void)a; (void)b; return {}; }\n";
    let (errs, _, rows) = parse_unit(
        "1b-s1-unused",
        &format!("{s1}R u() {{ return f(X{{}}, true, true); }}\n"),
        &[],
        |ast| params_of_named_fn(ast, "f"),
    );
    assert_eq!(errs, 0);
    let a = spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 1);
    let b = spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 2);
    assert_eq!((a.name.as_str(), a.pair), ("a", (false, true)));
    assert_eq!((b.name.as_str(), b.pair), ("b", (false, true)));

    let (errs, _, rows) =
        parse_unit("1b-s1-used", &format!("{s1}R u() {{ return f(X{{}}); }}\n"), &[], |ast| {
            params_of_named_fn(ast, "f")
        });
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 1).pair,
        (true, true)
    );
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 2).pair,
        (true, true)
    );

    // Shape 2: deduced explicit arguments (`g<>`).
    let s2 = "struct R {}; struct E {};\n\
              template <class T> R &g(R &o, const T &e, bool s = false, const char *t = \"\");\n\
              template <> R &g<>(R &o, const E &e, bool s, const char *t) { (void)e; (void)s; (void)t; return o; }\n";
    let (errs, _, rows) = parse_unit(
        "1b-s2-unused",
        &format!("{s2}R &u(R &r, const E &e) {{ return g(r, e, true, \"x\"); }}\n"),
        &[],
        |ast| params_of_named_fn(ast, "g"),
    );
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 2).pair,
        (false, true)
    );
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 3).pair,
        (false, true)
    );

    let (errs, _, rows) = parse_unit(
        "1b-s2-used",
        &format!("{s2}R &u(R &r, const E &e) {{ return g(r, e); }}\n"),
        &[],
        |ast| params_of_named_fn(ast, "g"),
    );
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 2).pair,
        (true, true)
    );
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 3).pair,
        (true, true)
    );

    // Shape 3: out-of-line explicit specialization of a class template member.
    // The in-class member declaration carries the inherited default; the
    // out-of-line definition redecl carries none on its own parameter.
    let s3 = "template <class T> struct S { int m(int x = sizeof(T)); };\n\
              template <> int S<int>::m(int x) { return x; }\n";
    let (errs, _, rows) = parse_unit(
        "1b-s3-unused",
        &format!("{s3}int u() {{ S<int> s; return s.m(7); }}\n"),
        &[],
        |ast| params_of_named_fn(ast, "m"),
    );
    assert_eq!(errs, 0);
    let specs: Vec<_> = rows
        .iter()
        .filter(|r| !r.is_pattern && r.member_spec_kind == Some(SpecKind::ExplicitSpecialization))
        .collect();
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].pair, (false, true));
    assert_eq!(specs[1].pair, (false, false));

    let (errs, _, rows) = parse_unit(
        "1b-s3-used",
        &format!("{s3}int u() {{ S<int> s; return s.m(); }}\n"),
        &[],
        |ast| params_of_named_fn(ast, "m"),
    );
    assert_eq!(errs, 0);
    let specs: Vec<_> = rows
        .iter()
        .filter(|r| !r.is_pattern && r.member_spec_kind == Some(SpecKind::ExplicitSpecialization))
        .collect();
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].pair, (true, true));
    assert_eq!(specs[1].pair, (false, false));
}

// =========================================================================
// Core Contract 1c: Non-template class in-class default (late parsed)
// =========================================================================

#[test]
fn contract_1c_nontemplate_class_late_parsed_default() {
    let src = "struct S { int m(int x = k) { return x; } static constexpr int k = 5; };\n";
    let (errs, _, rows) =
        parse_unit("1c-nontemplate", src, &[], |ast| params_of_named_fn(ast, "m"));
    assert_eq!(errs, 0);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].pair, (true, true));
}

// =========================================================================
// Core Contract 1e: Failed default argument instantiation (including SFINAE)
// =========================================================================

#[test]
fn contract_1e_failed_default_arg_instantiation() {
    let base = "template <class T> int f(T, T v = T::nope()) { return v; }\n";

    // Single call omitting v: error reported and pair restored to (None, true).
    let (errs, msgs, rows) =
        parse_unit("1e-once", &format!("{base}int u() {{ return f(1); }}\n"), &[], |ast| {
            params_of_named_fn(ast, "f")
        });
    assert_eq!(errs, 1, "msgs={msgs:?}");
    assert!(msgs.iter().any(|m| m.contains("type 'int' cannot be used prior to '::'")));
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, true)
    );

    // Second call omitting v: re-instantiated and re-reported.
    let (errs, _, rows) =
        parse_unit("1e-twice", &format!("{base}int u() {{ return f(1) + f(2); }}\n"), &[], |ast| {
            params_of_named_fn(ast, "f")
        });
    assert_eq!(errs, 2);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, true)
    );

    // Inside SFINAE `decltype`: [temp.deduct]/8 hard error (NOT silent SFINAE).
    let sfinae_decltype = format!(
        "{base}\
         template <class T> auto probe(int) -> decltype(f(T{{}}));\n\
         template <class T> int probe(...) {{ return 0; }}\n\
         int r = probe<int>(0);\n"
    );
    let (errs, msgs, rows) =
        parse_unit("1e-sfinae-decltype", &sfinae_decltype, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 1, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, true)
    );

    // Inside `requires`-expression: hard error (NOT silent SFINAE).
    let sfinae_req = format!(
        "{base}\
         template <class T> concept CanCall = requires(T t) {{ f(t); }};\n\
         constexpr bool b = CanCall<int>;\n"
    );
    let (errs, msgs, rows) =
        parse_unit("1e-sfinae-requires", &sfinae_req, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 1, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, true)
    );

    // Non-template overload wins: template default never instantiated, 0 errors.
    let non_selected = format!("{base}int f(long) {{ return 1; }}\nint r = f(0L);\n");
    let (errs, _, rows) =
        parse_unit("1e-non-selected", &non_selected, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0);
    assert!(rows.iter().all(|r| r.spec_kind.is_none()));
}

// =========================================================================
// Shapes A–E (reduced from real code)
// =========================================================================

#[test]
fn shapes_a_through_d() {
    // Shape A: explicit specialization, default never used.
    let shape_ab = "template <class T> int f(T t, bool b = false) { (void)t; return b ? 1 : 0; }\n\
                    template <> int f<int>(int t, bool b) { (void)t; return b ? 2 : 3; }\n";
    let (errs, _, rows) =
        parse_unit("shape-a", &format!("{shape_ab}int use() {{ return 0; }}\n"), &[], |ast| {
            params_of_named_fn(ast, "f")
        });
    assert_eq!(errs, 0);
    let b = spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 1);
    assert_eq!((b.name.as_str(), b.pair), ("b", (false, true)));

    // Shape B: explicit specialization, default used.
    let (errs, _, rows) =
        parse_unit("shape-b", &format!("{shape_ab}int use() {{ return f(1); }}\n"), &[], |ast| {
            params_of_named_fn(ast, "f")
        });
    assert_eq!(errs, 0);
    let b = spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 1);
    assert_eq!((b.name.as_str(), b.pair), ("b", (true, true)));

    // Shape C: implicit instantiation, every argument passed.
    let shape_c = "template <class T> int f(T t, bool b = false) { (void)t; return b ? 1 : 0; }\n\
                   int use() { return f(1, true); }\n";
    let (errs, _, rows) = parse_unit("shape-c", shape_c, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0);
    let b = spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1);
    assert_eq!((b.name.as_str(), b.pair), ("b", (false, true)));

    // Shape D: failed default on explicit specialization.
    let shape_d = "template <class T> int f(T t, int b = T::value) { (void)t; return b; }\n\
                   template <> int f<int>(int t, int b) { (void)t; return b; }\n\
                   int use() { return f(1); }\n";
    let (errs, msgs, rows) =
        parse_unit("shape-d", shape_d, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 1, "msgs={msgs:?}");
    assert!(
        msgs.iter().any(|m| m.contains("type 'int' cannot be used prior to '::'")),
        "expected '::' error, got {msgs:?}"
    );
    let b = spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 1);
    assert_eq!((b.name.as_str(), b.pair), ("b", (false, true)));
}

#[test]
fn shape_e_two_enable_if_overloads() {
    // Shape E: two enable_if-constrained primary overloads + explicit specialization.
    let shape_e_base = "\
        template <bool B, class T = void> struct my_enable_if {};\n\
        template <class T> struct my_enable_if<true, T> { using type = T; };\n\
        template <bool B, class T = void> using my_enable_if_t = typename my_enable_if<B, T>::type;\n\
        struct R {};\n\
        struct X { static constexpr bool flag = true; };\n\
        template <class T, my_enable_if_t<T::flag, int> = 0>\n\
        R make(T &&x, bool a = false, bool b = false) { (void)x; (void)a; (void)b; return {}; }\n\
        template <class T, my_enable_if_t<!T::flag, int> = 0>\n\
        R make(T &&x, bool a = false, bool b = false) { (void)x; (void)a; (void)b; return {}; }\n\
        template <> inline R make<X>(X &&x, bool a, bool b) { (void)x; (void)a; (void)b; return {}; }\n";

    // Shape E unused: rejected overload leaves no specialization behind.
    let (errs, _, (rows, spec_fns)) = parse_unit(
        "shape-e-unused",
        &format!("{shape_e_base}int use() {{ return 0; }}\n"),
        &[],
        |ast| {
            let rows = params_of_named_fn(ast, "make");
            let spec_fns: Vec<DeclId> = ast
                .decls
                .ids()
                .filter(|&d| {
                    ast.decls.get(d).kind().is_function()
                        && ast
                            .decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == "make")
                        && ast.spec_info(d).is_some()
                })
                .collect();
            (rows, spec_fns)
        },
    );
    assert_eq!(errs, 0);
    assert_eq!(spec_fns.len(), 1, "rejected primary overload must leave no specialization");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 1).pair,
        (false, true)
    );
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 2).pair,
        (false, true)
    );

    // Shape E used.
    let (errs, _, (rows, spec_fns)) = parse_unit(
        "shape-e-used",
        &format!("{shape_e_base}R use() {{ return make(X{{}}); }}\n"),
        &[],
        |ast| {
            let rows = params_of_named_fn(ast, "make");
            let spec_fns: Vec<DeclId> = ast
                .decls
                .ids()
                .filter(|&d| {
                    ast.decls.get(d).kind().is_function()
                        && ast
                            .decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == "make")
                        && ast.spec_info(d).is_some()
                })
                .collect();
            (rows, spec_fns)
        },
    );
    assert_eq!(errs, 0);
    assert_eq!(spec_fns.len(), 1);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 1).pair,
        (true, true)
    );
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 2).pair,
        (true, true)
    );
}

// =========================================================================
// Silent-Path Hunt Candidates #1–#13 and clang-matching nuances
// =========================================================================

#[test]
fn hunt_1_redeclarations_and_member_template_pattern_and_local_class() {
    // Explicit specialization redeclared: first decl owns the deferred default.
    let src = "template <class T> int f(T, int x = sizeof(T));\n\
               template <> int f<int>(int, int x);\n\
               template <> int f<int>(int, int x) { return x; }\n\
               int u() { return f(1); }\n";
    let (errs, _, rows) =
        parse_unit("hunt1-redecl-used", src, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0);
    let specs: Vec<_> = rows
        .iter()
        .filter(|r| {
            !r.is_pattern && r.spec_kind == Some(SpecKind::ExplicitSpecialization) && r.idx == 1
        })
        .collect();
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].pair, (true, true));
    assert_eq!(specs[1].pair, (false, false));

    // Explicit instantiation declaration/definition without a call omitting x: stays deferred.
    let eid = "template <class T> int f(T, int x = sizeof(T)) { return x; }\n\
               template int f<int>(int, int);\n";
    let (errs, _, rows) = parse_unit("hunt1-eid", eid, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitInstantiationDefinition), None, 1).pair,
        (false, true)
    );

    // Using-declaration calling explicit specialization.
    let udecl = "namespace n {\n\
                   template <class T> int f(T, int x = sizeof(T));\n\
                   template <> inline int f<int>(int, int x) { return x; }\n\
                 }\n\
                 using n::f;\n\
                 int u() { return f(1); }\n";
    let (errs, _, rows) = parse_unit("hunt1-using", udecl, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 1).pair,
        (true, true)
    );

    // Nuance: instantiated member function template pattern `S<int>::m<U>`
    // keeps (None, true) because only its specialization `S<int>::m<long>` is called.
    let mem_tmpl = "template <class T> struct S { template <class U> int m(U, int x = sizeof(T) + sizeof(U)); };\n\
                    template <class T> template <class U> int S<T>::m(U, int x) { return x; }\n\
                    int u() { S<int> s; return s.m(1L); }\n";
    let (errs, _, rows) =
        parse_unit("hunt1-mem-tmpl-pat", mem_tmpl, &[], |ast| params_of_named_fn(ast, "m"));
    assert_eq!(errs, 0);
    let pat_x: Vec<_> = rows.iter().filter(|r| r.is_pattern && r.idx == 1).collect();
    assert!(
        pat_x.iter().any(|r| r.pair == (false, true)),
        "expected instantiated member template pattern S<int>::m<U> to stay (None, true): {pat_x:?}"
    );
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    // Nuance (matches clang 19/22): local class member inside a function template
    // instantiates its default eagerly at local-class completion even when every
    // argument is passed.
    let local_cls = "template <class T> int f(T) {\n\
                       struct L { int m(int x = sizeof(T)) { return x; } };\n\
                       L l;\n\
                       return l.m(1);\n\
                     }\n\
                     int r = f(1);\n";
    let (errs, _, rows) =
        parse_unit("hunt1-local-cls", local_cls, &[], |ast| params_of_named_fn(ast, "m"));
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, None, Some(SpecKind::ImplicitInstantiation), 0).pair,
        (true, true)
    );
}

#[test]
fn hunt_2_to_6_sfinae_unevaluated_requires_if_constexpr_uninstantiated() {
    // #2: SFINAE trial whose call to f(x) succeeds before a later failure (matches clang 19/22).
    let sfinae_trial = "template <class T> int f(T, int v = sizeof(T)) { return v; }\n\
                        template <class T> auto h(T x) -> decltype(f(x), typename T::missing{}) { return {}; }\n\
                        int h(...) { return 0; }\n\
                        int r = h(1);\n";
    let (errs, _, rows) =
        parse_unit("hunt2-sfinae", sfinae_trial, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    // #3: Unevaluated operands (decltype, noexcept, sizeof).
    for (tag, use_line) in [
        ("hunt3-decltype", "using R = decltype(f(1));\n"),
        ("hunt3-noexcept", "constexpr bool b = noexcept(f(1));\n"),
        ("hunt3-sizeof", "constexpr unsigned long n = sizeof(f(1));\n"),
    ] {
        let src =
            format!("template <class T> int f(T, int v = sizeof(T)) {{ return v; }}\n{use_line}");
        let (errs, _, rows) = parse_unit(tag, &src, &[], |ast| params_of_named_fn(ast, "f"));
        assert_eq!(errs, 0);
        assert_eq!(
            spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
            (true, true)
        );
    }

    // #4: requires-expression.
    let req = "template <class T> int f(T, int v = sizeof(T)) { return v; }\n\
               constexpr bool b = requires { f(1); };\n";
    let (errs, _, rows) =
        parse_unit("hunt4-requires", req, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    // #5: discarded vs taken `if constexpr` branch.
    let ifc_disc = "template <class T> int f(T, int v = sizeof(T)) { return v; }\n\
                    template <class T> int h(T x) { if constexpr (false) { return f(x); } return 0; }\n\
                    int r = h(1);\n";
    let (errs, _, rows) =
        parse_unit("hunt5-discarded", ifc_disc, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0);
    assert!(rows.iter().all(|r| r.spec_kind.is_none()));

    let ifc_taken = "template <class T> int f(T, int v = sizeof(T)) { return v; }\n\
                     template <class T> int h(T x) { if constexpr (true) { return f(x); } return 0; }\n\
                     int r = h(1);\n";
    let (errs, _, rows) =
        parse_unit("hunt5-taken", ifc_taken, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    // #6: uninstantiated template body (non-dependent resolves at definition; dependent does not).
    let body_nondep = "template <class T> int f(T, int v = sizeof(T)) { return v; }\n\
                       template <class U> int h() { return f(1); }\n";
    let (errs, _, rows) =
        parse_unit("hunt6-nondep", body_nondep, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    let body_dep = "template <class T> int f(T, int v = sizeof(T)) { return v; }\n\
                    template <class U> int h(U u) { return f(u); }\n";
    let (errs, _, rows) =
        parse_unit("hunt6-dep", body_dep, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0);
    assert!(rows.iter().all(|r| r.spec_kind.is_none()));
}

#[test]
fn hunt_7_8_10_11_ctad_inhctor_new_constexpr() {
    // #7: CTAD guide specialization keeps (None, true) (placeholder never evaluated,
    // matching clang 19/22), while the instantiated constructor gets (Some, true).
    let ctad = "template <class T> struct C { C(T, int x = sizeof(T)) : v(x) {} int v; };\n\
                C c(1);\n";
    let (errs, _, (guides, ctors)) = parse_unit("hunt7-ctad", ctad, &[], |ast| {
        (
            params_of_kind(ast, DeclKind::CXXDeductionGuide),
            params_of_kind(ast, DeclKind::CXXConstructor),
        )
    });
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&guides, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, true)
    );
    assert_eq!(
        spec_param(&ctors, None, Some(SpecKind::ImplicitInstantiation), 1).pair,
        (true, true)
    );

    // #8: Inheriting constructors (1-param and 2-param, used vs unused, and failed).
    let inh_base = "template <class T> struct B { B(int a, int x = sizeof(T)) : v(a + x) {} int v; };\n\
                    struct D : B<int> { using B<int>::B; };\n";
    let (errs, _, ctors) = parse_unit("hunt8-used", &format!("{inh_base}D d(1);\n"), &[], |ast| {
        params_of_kind(ast, DeclKind::CXXConstructor)
    });
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&ctors, None, Some(SpecKind::ImplicitInstantiation), 1).pair,
        (true, true)
    );

    let (errs, _, ctors) =
        parse_unit("hunt8-unused", &format!("{inh_base}D d(1, 2);\n"), &[], |ast| {
            params_of_kind(ast, DeclKind::CXXConstructor)
        });
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&ctors, None, Some(SpecKind::ImplicitInstantiation), 1).pair,
        (false, true)
    );

    let inh_fail = "template <class T> struct B { B(int x = T::nope()) : v(x) {} int v; };\n\
                    B<int> b;\n";
    let (errs, _, ctors) = parse_unit("hunt8-fail", inh_fail, &[], |ast| {
        params_of_kind(ast, DeclKind::CXXConstructor)
    });
    assert_eq!(errs, 1);
    assert_eq!(
        spec_param(&ctors, None, Some(SpecKind::ImplicitInstantiation), 0).pair,
        (false, true)
    );

    // #10: Allocation function (`operator new`) lookup (used, unused, failed).
    let op_new = "template <class T> struct A {\n\
                    static void *operator new(__SIZE_TYPE__ n, int tag = sizeof(T)) noexcept { (void)n; (void)tag; return nullptr; }\n\
                  };\n";
    let (errs, _, methods) =
        parse_unit("hunt10-used", &format!("{op_new}A<int> *p = new A<int>;\n"), &[], |ast| {
            params_of_kind(ast, DeclKind::CXXMethod)
        });
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&methods, None, Some(SpecKind::ImplicitInstantiation), 1).pair,
        (true, true)
    );

    let (errs, _, methods) = parse_unit(
        "hunt10-unused",
        &format!("{op_new}A<int> *p = new (99) A<int>;\n"),
        &[],
        |ast| params_of_kind(ast, DeclKind::CXXMethod),
    );
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&methods, None, Some(SpecKind::ImplicitInstantiation), 1).pair,
        (false, true)
    );

    let op_new_fail = "template <class T> struct A {\n\
                         static void *operator new(__SIZE_TYPE__ n, int tag = T::nope()) noexcept { (void)n; (void)tag; return nullptr; }\n\
                       };\n\
                       A<int> *p = new A<int>;\n";
    let (errs, _, methods) =
        parse_unit("hunt10-fail", op_new_fail, &[], |ast| params_of_kind(ast, DeclKind::CXXMethod));
    assert_eq!(errs, 1);
    assert_eq!(
        spec_param(&methods, None, Some(SpecKind::ImplicitInstantiation), 1).pair,
        (false, true)
    );

    // #11: Constant-evaluated calls (constexpr and consteval).
    for (tag, kw) in [("hunt11-constexpr", "constexpr"), ("hunt11-consteval", "consteval")] {
        let src = format!(
            "template <class T> {kw} int f(T, int x = sizeof(T)) {{ return x; }}\n\
             constexpr int r = f(1);\n"
        );
        let (errs, _, rows) = parse_unit(tag, &src, &[], |ast| params_of_named_fn(ast, "f"));
        assert_eq!(errs, 0);
        assert_eq!(
            spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
            (true, true)
        );
    }
}

#[test]
fn hunt_9_enable_if_with_deferred_defaults() {
    // 1. Candidate with fallback `f(...)`: instantiates default, selects `f<int>` (r == 1),
    //    pair (Some, true), 0 errors (matches clang 19/22).
    let fallback = "template <class T>\n\
                    constexpr int f(T, int x = 1) __attribute__((enable_if(x == 1, \"x must be 1\"))) { return 1; }\n\
                    constexpr int f(...) { return 2; }\n\
                    constexpr int r = f(0);\n\
                    static_assert(r == 1, \"expected template overload\");\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-1-fallback", fallback, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    // 2 & 3. Candidate without fallback + `x = sizeof(T)` (matches clang 19/22).
    let no_fallback = "template <class T>\n\
                       constexpr int f(T, int x = sizeof(T)) __attribute__((enable_if(x == 4, \"x must be 4\"))) { return x; }\n\
                       static_assert(f(0) == 4);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-23-sizeof", no_fallback, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    // 4. Default naming an earlier parameter (`sizeof(a)`, unevaluated; matches clang 19/22).
    let earlier_param = "template <class T>\n\
                         constexpr int f(T a, int x = sizeof(a)) __attribute__((enable_if(x == 4, \"cond\"))) { return 1; }\n\
                         constexpr int f(...) { return 2; }\n\
                         static_assert(f(0) == 1);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-4-earlier", earlier_param, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    // 5. Member function of a class template specialization (matches clang 19/22).
    let cls_member = "template <class T> struct S {\n\
                        constexpr int m(int x = sizeof(T)) const __attribute__((enable_if(x == 4, \"cond\"))) { return 1; }\n\
                        constexpr int m(...) const { return 2; }\n\
                      };\n\
                      constexpr S<int> s;\n\
                      static_assert(s.m() == 1);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-5-member", cls_member, &[], |ast| params_of_named_fn(ast, "m"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, None, Some(SpecKind::ImplicitInstantiation), 0).pair,
        (true, true)
    );

    // 6. Explicit specialization inheriting the primary's default (matches clang 19/22).
    let explicit_spec = "template <class T>\n\
                         constexpr int f(T, int x = sizeof(T)) __attribute__((enable_if(x == 4, \"cond\"))) { return 1; }\n\
                         template <>\n\
                         constexpr int f<int>(int, int x) __attribute__((enable_if(x == 4, \"cond\"))) { return 10; }\n\
                         static_assert(f(0) == 10);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-6-explicit", explicit_spec, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 1).pair,
        (true, true)
    );

    // 7. `diagnose_if` with a deferred default argument (emits warning, 0 errors, pair (Some, true)).
    let diag_if = "template <class T>\n\
                   int f(T, int x = sizeof(T)) __attribute__((diagnose_if(x == 4, \"warn4\", \"warning\"))) { return x; }\n\
                   int r = f(0);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-7-diagnose-if", diag_if, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert!(msgs.iter().any(|m| m.contains("warn4")), "expected diagnose_if warning, got {msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    // 8. Two calls: second call reuses already-materialized default.
    let two_calls = "template <class T>\n\
                     constexpr int f(T, int x = sizeof(T)) __attribute__((enable_if(x == 4, \"cond\"))) { return x; }\n\
                     static_assert(f(0) + f(1) == 8);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-8-two-calls", two_calls, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );
}

#[test]
fn hunt_9_enable_if_losing_failing_and_sfinae() {
    // 9. Losing-candidate cases:
    //    9a: exact-match non-template overload wins without instantiating the template (matches clang 22).
    let losing_exact = "template <class T>\n\
                        constexpr int f(T, int x = sizeof(T)) __attribute__((enable_if(x == 4, \"cond\"))) { return 1; }\n\
                        constexpr int f(int) { return 2; }\n\
                        static_assert(f(0) == 2);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-9a-losing-exact", losing_exact, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert!(rows.iter().all(|r| r.spec_kind.is_none()));

    //    9b: `enable_if` evaluates false after instantiating the default, losing to `f(...)`;
    //        default stays (Some, true) (matches clang 19/22).
    let losing_false = "template <class T>\n\
                        constexpr int f(T, int x = sizeof(T)) __attribute__((enable_if(x == 8, \"cond\"))) { return 1; }\n\
                        constexpr int f(...) { return 2; }\n\
                        static_assert(f(0) == 2);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-9b-losing-false", losing_false, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    //    9c: `enable_if` evaluates true after instantiating the default, then candidate loses
    //        by partial ordering to a more specialized template `f(T*)`; default stays (Some, true)
    //        (matches clang 19/22).
    let losing_more_spec = "template <class T>\n\
                            constexpr int f(T, int x = sizeof(T)) __attribute__((enable_if(x == sizeof(void *), \"cond\"))) { return 1; }\n\
                            template <class T>\n\
                            constexpr int f(T *) { return 2; }\n\
                            static_assert(f((int *)nullptr) == 2);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-9c-losing-more-spec", losing_more_spec, &[], |ast| {
            params_of_named_fn(ast, "f")
        });
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    // 10. Failing default instantiation while checking `enable_if`: hard error and
    //     pair restored to (None, true); candidate disabled with its first attribute.
    let fail_no_fb = "template <class T>\n\
                      int f(T, int x = T::value) __attribute__((enable_if(x == 1, \"cond\"))) { return x; }\n\
                      int r = f(0);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-10a-fail-nofb", fail_no_fb, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 2, "expected hard default error + no matching function: {msgs:?}");
    assert!(msgs.iter().any(|m| m.contains("type 'int' cannot be used prior to '::'")));
    assert!(msgs.iter().any(|m| m.contains("no matching function for call to 'f'")));
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, true)
    );

    let fail_fb = "template <class T>\n\
                   int f(T, int x = T::value) __attribute__((enable_if(x == 1, \"cond\"))) { return x; }\n\
                   int f(...) { return 2; }\n\
                   int r = f(0);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-10b-fail-fb", fail_fb, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 1, "expected 1 hard default error with fallback: {msgs:?}");
    assert!(msgs.iter().any(|m| m.contains("type 'int' cannot be used prior to '::'")));
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, true)
    );

    // 11. SFINAE trial around the whole call: default instantiated before later SFINAE failure,
    //     pair (Some, true), 0 errors (matches clang 19/22).
    let sfinae_call = "template <class T>\n\
                       constexpr int f(T, int x = sizeof(T)) __attribute__((enable_if(x == 4, \"cond\"))) { return 1; }\n\
                       template <class T>\n\
                       auto probe(T v) -> decltype(f(v), typename T::missing{}) { return {}; }\n\
                       int probe(...) { return 0; }\n\
                       int r = probe(0);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-11-sfinae", sfinae_call, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );
}

#[test]
fn hunt_9_enable_if_written_refs_and_other_param() {
    // 12. Written-refs: default argument's rows and substitution keys appear for
    //     the specialization as they do for an ordinary call, with ZERO `spec-miss`,
    //     both with `-fkiln-written-ref-keys` ON and OFF.
    let dir = scratch("hunt9-12-wrefs");
    let wref_src = "struct Tag { static constexpr int k = 7; };\n\
                    template <class T>\n\
                    constexpr int f(T, int x = T::k) __attribute__((enable_if(x == 7, \"cond\"))) { return x; }\n\
                    constexpr int r = f(Tag{});\n\
                    static_assert(r == 7);\n";
    let plain_src = "struct Tag { static constexpr int k = 7; };\n\
                     template <class T>\n\
                     constexpr int f(T, int x = T::k) { return x; }\n\
                     constexpr int r = f(Tag{});\n\
                     static_assert(r == 7);\n";
    let wref_path = dir.join("w.cpp");
    let plain_path = dir.join("p.cpp");
    std::fs::write(&wref_path, wref_src).unwrap();
    std::fs::write(&plain_path, plain_src).unwrap();
    for (tag, extra) in [
        ("keys-off", &["-fkiln-dump-written-refs"][..]),
        ("keys-on", &["-fkiln-written-ref-keys", "-fkiln-dump-written-refs"][..]),
    ] {
        let run_dump = |path: &std::path::Path| {
            let mut argv: Vec<String> = vec![
                "-fsyntax-only".into(),
                "--target=aarch64-unknown-linux-gnu".into(),
                "-std=c++20".into(),
            ];
            argv.extend(extra.iter().map(|s| (*s).to_owned()));
            argv.push(path.to_str().unwrap().to_owned());
            let (code, stdout, stderr) = run_driver(&argv);
            assert_eq!(code, 0, "{tag} {}:\n{stderr}", path.display());
            assert!(
                !stdout.contains("spec-miss"),
                "{tag} {}: unexpected spec-miss:\n{stdout}",
                path.display()
            );
            stdout
        };
        let en_out = run_dump(&wref_path);
        let pl_out = run_dump(&plain_path);
        let default_rows = |out: &str| -> Vec<String> {
            out.lines()
                .filter(|l| l.contains("spec=f<Tag>") && l.contains("Tag::k"))
                .map(|l| l.replace("w.cpp", "F.cpp").replace("p.cpp", "F.cpp"))
                .collect()
        };
        let en_rows = default_rows(&en_out);
        let pl_rows = default_rows(&pl_out);
        assert!(
            !en_rows.is_empty(),
            "{tag}: expected default argument written-ref row for f<Tag>:\n{en_out}"
        );
        assert_eq!(
            en_rows, pl_rows,
            "{tag}: enable_if default-arg rows should match ordinary call rows"
        );
    }

    // When `enable_if` inspects a non-defaulted parameter, the deferred default
    // is instantiated normally once the candidate is selected.
    let other_param = "template <class T>\n\
                       int f(T a, int x = sizeof(T)) __attribute__((enable_if(a == 1, \"a must be 1\"))) { return x; }\n\
                       int r = f(1);\n";
    let (errs, _, rows) =
        parse_unit("hunt9-other-param", other_param, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0);
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );
}

#[test]
fn enable_if_control_shapes_without_default_arg() {
    // Control 1: constructor template with `enable_if(__builtin_strlen(s) == N - 1, ...)`.
    let lit_def = "struct Lit {\n\
                     template <unsigned long N>\n\
                     constexpr Lit(const char (&s)[N])\n\
                       __attribute__((enable_if(__builtin_strlen(s) == N - 1, \"invalid string literal\")))\n\
                       : n(N - 1) {}\n\
                     unsigned long n;\n\
                   };\n";
    let lit_ok = format!("{lit_def}constexpr Lit ok(\"abc\");\nstatic_assert(ok.n == 3);\n");
    let (errs, msgs, (ctors, refs)) = parse_unit("ctrl1-lit-ok", &lit_ok, &[], |ast| {
        (params_of_kind(ast, DeclKind::CXXConstructor), ast.written_refs.len())
    });
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&ctors, Some(SpecKind::ImplicitInstantiation), None, 0).pair,
        (false, false)
    );
    assert_eq!(refs, 0);

    // Same with written-refs enabled: verify the call and constructor specialization record cleanly.
    let dir = scratch("ctrl1-lit-bad");
    let bad_path = dir.join("bad.cpp");
    std::fs::write(&bad_path, format!("{lit_def}constexpr Lit bad(\"a\\0b\");\n")).unwrap();
    let cl: Vec<String> = vec![
        "-fsyntax-only".into(),
        "--target=aarch64-unknown-linux-gnu".into(),
        "-std=c++20".into(),
        bad_path.to_str().unwrap().to_owned(),
    ];
    let rep = run_front_end("kiln++", &cl, FrontEndOptions::default(), |_| ()).unwrap();
    assert_eq!(rep.errors, 1);
    assert!(
        rep.diagnostics.iter().any(|d| d
            .message
            .contains("no matching constructor for initialization of 'const Lit'")),
        "expected no matching constructor diag, got {:?}",
        rep.diagnostics
    );
    assert!(
        rep.diagnostics
            .iter()
            .flat_map(|d| d.notes.iter())
            .any(|n| n.message.contains("candidate disabled: invalid string literal")),
        "expected enable_if disabled note, got {:?}",
        rep.diagnostics
    );

    // Control 2: fortify-style `__attribute__((enable_if(1, "")))` overload next to plain overload.
    let fortify = "constexpr int copy_fn(int x) __attribute__((enable_if(1, \"\"))) { return x + 10; }\n\
                   constexpr int copy_fn(int x) { return x + 1; }\n\
                   static_assert(copy_fn(5) == 15);\n";
    let dir2 = scratch("ctrl2-fortify");
    let fpath = dir2.join("f.cpp");
    std::fs::write(&fpath, fortify).unwrap();
    let cl2: Vec<String> = vec![
        "-fsyntax-only".into(),
        "--target=aarch64-unknown-linux-gnu".into(),
        "-std=c++20".into(),
        fpath.to_str().unwrap().to_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = true;
    let rep2 = run_front_end("kiln++", &cl2, opts, |fe| {
        (params_of_named_fn(fe.ast, "copy_fn"), fe.ast.written_refs.len())
    })
    .unwrap();
    assert_eq!(rep2.errors, 0, "diags={:?}", rep2.diagnostics);
    let (rows, wrefs) = rep2.value.unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.pair == (false, false)));
    assert!(wrefs > 0);
}

#[test]
fn hunt_12_pch_snapshot_restore() {
    let dir = scratch("hunt12-pch");
    let hdr = "\
template <class T> int f(T a, int x = sizeof(T)) { return (int)a + x; }
template <> inline int f<long>(long a, int x) { return (int)a + x; }
template <class T> struct S { int m(int x = sizeof(T)) { return x; } };
inline int touch_pch() { S<int> s; return f(1, 2) + s.m(3); }
";
    std::fs::write(dir.join("p.h"), hdr).unwrap();
    std::fs::write(dir.join("used.cpp"), "int u() { S<int> s; return f(1) + f(1L) + s.m(); }\n")
        .unwrap();
    std::fs::write(
        dir.join("unused.cpp"),
        "int u() { S<int> s; return f(1, 9) + f(1L, 9) + s.m(9); }\n",
    )
    .unwrap();

    let wd = dir.to_string_lossy().into_owned();
    let prod: Vec<String> = vec![
        "-working-directory".into(),
        wd.clone(),
        "--target=aarch64-unknown-linux-gnu".into(),
        "-std=c++20".into(),
        "-fkiln-pch-snapshot=write".into(),
        "-v".into(),
        "-x".into(),
        "c++-header".into(),
        "p.h".into(),
        "-o".into(),
        "p.pch".into(),
    ];
    let (code, _, err) = run_driver(&prod);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("snapshot written"), "{err}");

    for (file, expect_sizeof) in [("used.cpp", true), ("unused.cpp", false)] {
        // Restore-vs-replay equivalence check.
        let check: Vec<String> = vec![
            "-working-directory".into(),
            wd.clone(),
            "--target=aarch64-unknown-linux-gnu".into(),
            "-std=c++20".into(),
            "-include-pch".into(),
            "p.pch".into(),
            "-fkiln-pch-snapshot=check".into(),
            "-v".into(),
            "-fsyntax-only".into(),
            file.into(),
        ];
        let (code, _, err) = run_driver(&check);
        assert_eq!(code, 0, "{file}:\n{err}");
        assert!(err.contains("snapshot matches; restoring it"), "{file}:\n{err}");

        // Restored AST dump confirms defaults are instantiated iff used.
        let dump: Vec<String> = vec![
            "-working-directory".into(),
            wd.clone(),
            "--target=aarch64-unknown-linux-gnu".into(),
            "-std=c++20".into(),
            "-include-pch".into(),
            "p.pch".into(),
            "-fkiln-pch-snapshot=load".into(),
            "-v".into(),
            "-fsyntax-only".into(),
            "-fdump-ast".into(),
            file.into(),
        ];
        let (code, out, err) = run_driver(&dump);
        assert_eq!(code, 0, "{file}:\n{err}");
        assert!(err.contains("snapshot matches; restoring it"), "{file}:\n{err}");
        assert_eq!(out.contains("sizeof 'int'"), expect_sizeof, "{file}:\n{out}");
        assert_eq!(out.contains("sizeof 'long'"), expect_sizeof, "{file}:\n{out}");
    }
}

#[test]
fn hunt_13_module_import_replay_and_declaration_image() {
    let dir = scratch("hunt13-mod");
    let unit = "\
export module mo;
export template <class T> int f(T a, int x = sizeof(T)) { return (int)a + x; }
export template <> inline int f<long>(long a, int x) { return (int)a + x; }
export template <class T> struct S { int m(int x = sizeof(T)) { return x; } };
export inline int touch_mod() { S<int> s; return f(1, 2) + s.m(3); }
";
    std::fs::write(dir.join("mo.cppm"), unit).unwrap();
    std::fs::write(
        dir.join("used.cpp"),
        "import mo;\nint u() { S<int> s; return f(1) + f(1L) + s.m(); }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("unused.cpp"),
        "import mo;\nint u() { S<int> s; return f(1, 9) + f(1L, 9) + s.m(9); }\n",
    )
    .unwrap();

    let wd = dir.to_string_lossy().into_owned();
    let build: Vec<String> = vec![
        "-working-directory".into(),
        wd,
        "--target=aarch64-unknown-linux-gnu".into(),
        "-std=c++20".into(),
        "-v".into(),
        "-fkiln-bmi-image".into(),
        "--precompile".into(),
        "-x".into(),
        "c++-module".into(),
        "mo.cppm".into(),
        "-o".into(),
        "mo.pcm".into(),
    ];
    let (code, _, err) = run_driver(&build);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("with a declaration image of "), "{err}");

    let mod_img = format!("-fmodule-file=mo={}", dir.join("mo.pcm").to_str().unwrap());
    let mod_src = format!("-fmodule-file=mo={}", dir.join("mo.cppm").to_str().unwrap());

    for (mode, extra) in [
        ("bmi-image", vec!["-fkiln-bmi-image", mod_img.as_str()]),
        ("capsule-replay", vec![mod_src.as_str()]),
    ] {
        for (file, want) in [("used.cpp", true), ("unused.cpp", false)] {
            let mut cl: Vec<String> = vec![
                "-fsyntax-only".into(),
                "--target=aarch64-unknown-linux-gnu".into(),
                "-std=c++20".into(),
            ];
            cl.extend(extra.iter().map(|s| (*s).to_owned()));
            cl.push(dir.join(file).to_str().unwrap().to_owned());
            let rep = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
                (params_of_named_fn(fe.ast, "f"), params_of_named_fn(fe.ast, "m"))
            })
            .expect("module run_front_end");
            assert_eq!(rep.errors, 0, "{mode} {file}");
            let (f_rows, m_rows) = rep.value.unwrap();
            assert_eq!(
                spec_param(&f_rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
                (want, true),
                "{mode} {file} f<int>"
            );
            assert_eq!(
                spec_param(&f_rows, Some(SpecKind::ExplicitSpecialization), None, 1).pair,
                (want, true),
                "{mode} {file} f<long>"
            );
            assert_eq!(
                spec_param(&m_rows, None, Some(SpecKind::ImplicitInstantiation), 0).pair,
                (want, true),
                "{mode} {file} S<int>::m"
            );
            if mode == "bmi-image" {
                let pat_m = m_rows.iter().find(|r| r.is_pattern && r.idx == 0).expect("pattern m");
                assert_eq!(pat_m.pair, (true, false), "{mode} {file} BMI pattern S<T>::m");
            }
        }
    }
}

#[test]
fn hunt_13_module_import_carried_body() {
    // Carried body in BMI image using both implicit and explicit specialization defaults.
    let dir2 = scratch("hunt13-carried");
    let unit2 = "\
export module mo2;
export template <class T> int f(T a, int x = sizeof(T)) { return (int)a + x; }
export template <> inline int f<long>(long a, int x) { return (int)a + x; }
export inline int call_in_mod() { return f(1) + f(1L); }
";
    std::fs::write(dir2.join("mo2.cppm"), unit2).unwrap();
    std::fs::write(dir2.join("u.cpp"), "import mo2;\nint u() { return call_in_mod(); }\n").unwrap();
    let build2: Vec<String> = vec![
        "-working-directory".into(),
        dir2.to_string_lossy().into_owned(),
        "--target=aarch64-unknown-linux-gnu".into(),
        "-std=c++20".into(),
        "-v".into(),
        "-fkiln-bmi-image".into(),
        "--precompile".into(),
        "-x".into(),
        "c++-module".into(),
        "mo2.cppm".into(),
        "-o".into(),
        "mo2.pcm".into(),
    ];
    let (code, _, err) = run_driver(&build2);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("with a declaration image of "), "{err}");
    let mod_img2 = format!("-fmodule-file=mo2={}", dir2.join("mo2.pcm").to_str().unwrap());
    let cl2: Vec<String> = vec![
        "-fsyntax-only".into(),
        "--target=aarch64-unknown-linux-gnu".into(),
        "-std=c++20".into(),
        "-fkiln-bmi-image".into(),
        mod_img2,
        dir2.join("u.cpp").to_str().unwrap().to_owned(),
    ];
    let rep2 = run_front_end("kiln++", &cl2, FrontEndOptions::default(), |fe| {
        params_of_named_fn(fe.ast, "f")
    })
    .expect("carried body run_front_end");
    assert_eq!(rep2.errors, 0);
    let f_rows = rep2.value.unwrap();
    assert_eq!(
        spec_param(&f_rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );
    assert_eq!(
        spec_param(&f_rows, Some(SpecKind::ExplicitSpecialization), None, 1).pair,
        (true, true)
    );
}

#[test]
fn enable_if_default_arg_point_of_instantiation() {
    let inst_note_locs = |rep: &FrontEndReport<Vec<ParamRow>>| -> Vec<(u32, u32)> {
        rep.diagnostics
            .iter()
            .flat_map(|d| d.notes.iter())
            .filter(|n| n.message.contains("in instantiation of default function argument"))
            .map(|n| {
                let loc = n.location.as_ref().expect("instantiation note must carry a location");
                (loc.line, loc.column)
            })
            .collect()
    };

    // 1. Valid implicit conversion with deprecated default argument:
    //    instantiation note points at the converted argument `1` (line 4, col 17), 0 errors.
    let valid_conv = "\
struct D { [[deprecated]] static constexpr int old = 1; };
template <class T> struct S { constexpr S(int a, int x = T::old) __attribute__((enable_if(a == 1, \"\"))) {} };
constexpr int g(S<D>) { return 1; }
static_assert(g(1) == 1);
";
    let rep = parse_unit_report("poi-valid-conv", valid_conv, &[], |ast| {
        params_of_kind(ast, DeclKind::CXXConstructor)
    });
    assert_eq!(rep.errors, 0, "diags={:?}", rep.diagnostics);
    assert_eq!(inst_note_locs(&rep), vec![(4, 17)], "diags={:?}", rep.diagnostics);
    let ctors = rep.value.unwrap();
    assert_eq!(
        spec_param(&ctors, None, Some(SpecKind::ImplicitInstantiation), 1).pair,
        (true, true)
    );

    // 2. Valid special-member / deleted-member check on `A a;`:
    //    0 errors (no spurious implicitly-deleted error), note points at `S` (line 2, col 27).
    let valid_special = "\
struct D { [[deprecated]] static constexpr int old = 1; };
template <class T> struct S { constexpr S(int x = T::old) __attribute__((enable_if(x == 1, \"\"))) {} };
struct A { S<D> s; };
A a;
";
    let rep = parse_unit_report("poi-valid-special", valid_special, &[], |ast| {
        params_of_kind(ast, DeclKind::CXXConstructor)
    });
    assert_eq!(rep.errors, 0, "diags={:?}", rep.diagnostics);
    assert_eq!(inst_note_locs(&rep), vec![(2, 27)], "diags={:?}", rep.diagnostics);
    let ctors = rep.value.unwrap();
    assert_eq!(
        spec_param(&ctors, None, Some(SpecKind::ImplicitInstantiation), 0).pair,
        (true, true)
    );

    // 3. Invalid implicit conversion with failing default argument:
    //    exactly 1 error (not duplicated) with instantiation note at `1` (line 4, col 22).
    let invalid_conv = "\
template <class T> struct S { S(int a, int x = T::nope) __attribute__((enable_if(a == 1, \"\"))) {} };
int g(S<int>) __attribute__((enable_if(true, \"\")));
long g(...);
using R = decltype(g(1));
";
    let rep = parse_unit_report("poi-invalid-conv", invalid_conv, &[], |ast| {
        params_of_kind(ast, DeclKind::CXXConstructor)
    });
    assert_eq!(rep.errors, 1, "diags={:?}", rep.diagnostics);
    assert_eq!(inst_note_locs(&rep), vec![(4, 22)], "diags={:?}", rep.diagnostics);
    let ctors = rep.value.unwrap();
    assert_eq!(
        spec_param(&ctors, None, Some(SpecKind::ImplicitInstantiation), 1).pair,
        (false, true)
    );

    // 4. `__is_constructible(A)` with a failing default on `S<T>`'s `enable_if` ctor:
    //    1 hard error matching clang 19/22, note points at `S` (line 1, col 27).
    let is_ctor = "\
template <class T> struct S { S(int x = T::nope) __attribute__((enable_if(x == 1, \"\"))) {} };
struct A { S<int> s; };
constexpr bool b = __is_constructible(A);
";
    let rep = parse_unit_report("poi-is-constructible", is_ctor, &[], |ast| {
        params_of_kind(ast, DeclKind::CXXConstructor)
    });
    assert_eq!(rep.errors, 1, "diags={:?}", rep.diagnostics);
    assert_eq!(inst_note_locs(&rep), vec![(1, 27)], "diags={:?}", rep.diagnostics);
    let ctors = rep.value.unwrap();
    assert_eq!(
        spec_param(&ctors, None, Some(SpecKind::ImplicitInstantiation), 0).pair,
        (false, true)
    );
}

#[test]
fn enable_if_failed_default_disables_candidate() {
    // Single candidate whose `enable_if` condition does NOT read the failing
    // defaulted parameter: still disables the candidate with its first `enable_if`
    // attribute, reporting 2 errors (hard default error + no matching function).
    let single = "\
template <class T>
int f(T a, int x = T::value) __attribute__((enable_if(a == 0, \"a must be 0\"))) { return x; }
int r = f(0);
";
    let rep =
        parse_unit_report("fail-disables-single", single, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(rep.errors, 2, "diags={:?}", rep.diagnostics);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.message.contains("type 'int' cannot be used prior to '::'")),
        "diags={:?}",
        rep.diagnostics
    );
    assert!(
        rep.diagnostics.iter().any(|d| d.message.contains("no matching function for call to 'f'")),
        "diags={:?}",
        rep.diagnostics
    );
    assert!(
        rep.diagnostics
            .iter()
            .flat_map(|d| d.notes.iter())
            .any(|n| n.message.contains("candidate disabled: a must be 0")),
        "diags={:?}",
        rep.diagnostics
    );
    let rows = rep.value.unwrap();
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, true)
    );

    // Candidate with fallback `long f(...)`: disabling the failed template candidate
    // lets `f(...)` win cleanly with only the 1 default-instantiation error (no cascade).
    let with_fallback = "\
template <class T>
int f(T a, int x = T::value) __attribute__((enable_if(a == 0, \"a\"))) { return x; }
long f(...);
using R = decltype(f(0));
static_assert(sizeof(R) == sizeof(long));
";
    let rep = parse_unit_report("fail-disables-fallback", with_fallback, &[], |ast| {
        params_of_named_fn(ast, "f")
    });
    assert_eq!(rep.errors, 1, "diags={:?}", rep.diagnostics);
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.message.contains("type 'int' cannot be used prior to '::'")),
        "diags={:?}",
        rep.diagnostics
    );
    let rows = rep.value.unwrap();
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, true)
    );

    // Candidate with two `enable_if` attributes: failure disables using the FIRST attribute.
    let two_attrs = "\
template <class T>
int f(T a, int x = T::value)
  __attribute__((enable_if(a == 0, \"first attr\")))
  __attribute__((enable_if(a == 1, \"second attr\"))) { return x; }
int r = f(0);
";
    let rep = parse_unit_report("fail-disables-first-attr", two_attrs, &[], |ast| {
        params_of_named_fn(ast, "f")
    });
    assert_eq!(rep.errors, 2, "diags={:?}", rep.diagnostics);
    assert!(
        rep.diagnostics
            .iter()
            .flat_map(|d| d.notes.iter())
            .any(|n| n.message.contains("candidate disabled: first attr")),
        "diags={:?}",
        rep.diagnostics
    );
}

#[test]
fn generic_lambda_closure_scopes() {
    // Generic lambda call-operator default instantiation splits by whether the
    // closure is enclosed in a function (`decl_in_local_scope`):
    // - Non-function-scoped closures (namespace scope, in-class default member
    //   initializer, variable template initializer) defer lazily: (None, true)
    //   when unused and (Some, true) when used (matching clang 19/22).
    // - Function-scoped closures (block scope in a non-template function, or
    //   inside a function template body) instantiate eagerly: (Some, false)
    //   both unused and used (differs from clang 19/22, which is lazy in all 5).
    for (tag, src, expect) in [
        (
            "lam-ns-unused",
            "auto lam = [](auto a, int x = sizeof(a)) { return x; };\nint u() { return lam(1, 2); }\n",
            (false, true),
        ),
        (
            "lam-ns-used",
            "auto lam = [](auto a, int x = sizeof(a)) { return x; };\nint u() { return lam(1); }\n",
            (true, true),
        ),
        (
            "lam-block-unused",
            "int u() { auto lam = [](auto a, int x = sizeof(a)) { return x; }; return lam(1, 2); }\n",
            (true, false),
        ),
        (
            "lam-block-used",
            "int u() { auto lam = [](auto a, int x = sizeof(a)) { return x; }; return lam(1); }\n",
            (true, false),
        ),
        (
            "lam-dmi-type-unused",
            "struct S { decltype([](auto a, int x = sizeof(a)) { return x; }) lam = {}; };\nint u() { S s; return s.lam(1, 2); }\n",
            (false, true),
        ),
        (
            "lam-dmi-type-used",
            "struct S { decltype([](auto a, int x = sizeof(a)) { return x; }) lam = {}; };\nint u() { S s; return s.lam(1); }\n",
            (true, true),
        ),
        (
            "lam-dmi-call-unused",
            "struct S { int v = [](auto a, int x = sizeof(a)) { return x; }(1, 2); };\nint u() { S s; return s.v; }\n",
            (false, true),
        ),
        (
            "lam-dmi-call-used",
            "struct S { int v = [](auto a, int x = sizeof(a)) { return x; }(1); };\nint u() { S s; return s.v; }\n",
            (true, true),
        ),
        (
            "lam-vartmpl-unused",
            "template <class T> auto vlam = [](auto a, int x = sizeof(a) + sizeof(T)) { return x; };\nint u() { return vlam<int>(1, 2); }\n",
            (false, true),
        ),
        (
            "lam-vartmpl-used",
            "template <class T> auto vlam = [](auto a, int x = sizeof(a) + sizeof(T)) { return x; };\nint u() { return vlam<int>(1); }\n",
            (true, true),
        ),
        (
            "lam-fntmpl-unused",
            "template <class T> int f(T t) { auto lam = [](auto a, int x = sizeof(a) + sizeof(T)) { return x; }; return lam(t, 2); }\nint u() { return f(1); }\n",
            (true, false),
        ),
        (
            "lam-fntmpl-used",
            "template <class T> int f(T t) { auto lam = [](auto a, int x = sizeof(a) + sizeof(T)) { return x; }; return lam(t); }\nint u() { return f(1); }\n",
            (true, false),
        ),
    ] {
        let (errs, msgs, rows) =
            parse_unit(tag, src, &[], |ast| params_of_kind(ast, DeclKind::CXXMethod));
        assert_eq!(errs, 0, "{tag}: msgs={msgs:?}");
        assert_eq!(
            spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
            expect,
            "{tag}"
        );
    }
}

#[test]
fn explicit_spec_after_unevaluated_use_and_later_redecls() {
    // Explicit specialization written after an unevaluated use materialized the
    // default on the implicit match: `carry_function_spec_params` copies
    // `default_arg` without setting `DEFAULT_ARG_PENDING` -> (Some, false).
    let after_uneval = "template <class T> int f(T, int x = sizeof(T));\n\
                        using R = decltype(f(1));\n\
                        template <> int f<int>(int, int x) { return x; }\n";
    let (errs, msgs, rows) =
        parse_unit("exp-after-uneval", after_uneval, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 1).pair,
        (true, false)
    );

    // Function explicit specialization with a later redeclaration (separate definition):
    // only the first declaration carries the inherited default; the later redeclaration
    // reads (None, false) both when uncalled and when called (differs from clang 19/22).
    let redecl_base = "template <class T> int f(T, int x = sizeof(T));\n\
                       template <> int f<int>(int, int x);\n\
                       template <> int f<int>(int, int x) { return x; }\n";

    let (errs, msgs, rows) =
        parse_unit("exp-redecl-uncalled", redecl_base, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    let specs: Vec<_> = rows
        .iter()
        .filter(|r| {
            !r.is_pattern && r.spec_kind == Some(SpecKind::ExplicitSpecialization) && r.idx == 1
        })
        .collect();
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].pair, (false, true));
    assert_eq!(specs[1].pair, (false, false));

    let (errs, msgs, rows) =
        parse_unit("exp-redecl-called", &format!("{redecl_base}int a = f(1);\n"), &[], |ast| {
            params_of_named_fn(ast, "f")
        });
    assert_eq!(errs, 0, "msgs={msgs:?}");
    let specs: Vec<_> = rows
        .iter()
        .filter(|r| {
            !r.is_pattern && r.spec_kind == Some(SpecKind::ExplicitSpecialization) && r.idx == 1
        })
        .collect();
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].pair, (true, true));
    assert_eq!(specs[1].pair, (false, false));
}
