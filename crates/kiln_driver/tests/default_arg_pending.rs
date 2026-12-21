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
fn hunt_9_enable_if_deferred_default_instantiated() {
    // WP-5494: during `__attribute__((enable_if(...)))` candidate checking
    // (`Sema::check_enable_if`, matching clang 19/22's `CheckEnableIf` /
    // `convertArgsForAvailabilityChecks`), every omitted parameter carrying a
    // deferred default is instantiated once earlier arguments convert —
    // whether or not the condition reads that parameter, evaluates to false,
    // or the candidate later loses overload resolution — leaving `(Some, true)`
    // on success or restoring `(None, true)` with an error on failure.
    let src = "template <class T>\n\
               constexpr int f(T, int x = 1) __attribute__((enable_if(x == 1, \"\"))) { return x; }\n\
               constexpr int f(...) { return 2; }\n\
               constexpr int r = f(0);\n\
               static_assert(r == 1);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-enable-if-instantiated", src, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    // Dependent `sizeof(T)` default without fallback.
    let sizeof_src = "template <class T>\n\
                      constexpr int f(T, int x = sizeof(T)) __attribute__((enable_if(x == 4, \"x must be 4\"))) { return x; }\n\
                      static_assert(f(0) == 4);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-sizeof", sizeof_src, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    // Default naming an earlier parameter (`sizeof(a)`, unevaluated).
    let earlier_param = "template <class T>\n\
                         constexpr int f(T a, int x = sizeof(a)) __attribute__((enable_if(x == 4, \"cond\"))) { return 1; }\n\
                         constexpr int f(...) { return 2; }\n\
                         static_assert(f(0) == 1);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-earlier", earlier_param, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    // Member function of a class template specialization.
    let cls_member = "template <class T> struct S {\n\
                        constexpr int m(int x = sizeof(T)) const __attribute__((enable_if(x == 4, \"cond\"))) { return 1; }\n\
                        constexpr int m(...) const { return 2; }\n\
                      };\n\
                      constexpr S<int> s;\n\
                      static_assert(s.m() == 1);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-member", cls_member, &[], |ast| params_of_named_fn(ast, "m"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, None, Some(SpecKind::ImplicitInstantiation), 0).pair,
        (true, true)
    );

    // Explicit specialization inheriting the primary's deferred default.
    let explicit_spec = "template <class T>\n\
                         constexpr int f(T, int x = sizeof(T)) __attribute__((enable_if(x == 4, \"cond\"))) { return 1; }\n\
                         template <>\n\
                         constexpr int f<int>(int, int x) __attribute__((enable_if(x == 4, \"cond\"))) { return 10; }\n\
                         static_assert(f(0) == 10);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-explicit", explicit_spec, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ExplicitSpecialization), None, 1).pair,
        (true, true)
    );

    // Second call reuses the already-materialized default.
    let two_calls = "template <class T>\n\
                     constexpr int f(T, int x = sizeof(T)) __attribute__((enable_if(x == 4, \"cond\"))) { return x; }\n\
                     static_assert(f(0) + f(1) == 8);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-two-calls", two_calls, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );
}

#[test]
fn enable_if_losing_candidate_sfinae_and_unevaluated() {
    // Candidate that instantiates its default during `enable_if` checking and
    // then LOSES overload resolution (both via false condition and via a more
    // specialized template): pair remains `(Some, true)`.
    let loses_false = "template <class T>\n\
                       constexpr int f(T, int x = sizeof(T)) __attribute__((enable_if(x == 99, \"\"))) { return 1; }\n\
                       constexpr int f(...) { return 2; }\n\
                       static_assert(f(0) == 2);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-loses-false", loses_false, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    let loses_better = "template <class T>\n\
                        constexpr int f(T, int x = sizeof(T)) __attribute__((enable_if(x == sizeof(int*), \"\"))) { return 1; }\n\
                        template <class T>\n\
                        constexpr int f(T*) { return 2; }\n\
                        constexpr int *p = nullptr;\n\
                        static_assert(f(p) == 2);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-loses-better", loses_better, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    let loser_x: Vec<_> = rows
        .iter()
        .filter(|r| {
            !r.is_pattern && r.spec_kind == Some(SpecKind::ImplicitInstantiation) && r.idx == 1
        })
        .collect();
    assert_eq!(loser_x.len(), 1, "rows={rows:?}");
    assert_eq!(loser_x[0].pair, (true, true));

    // SFINAE trial and unevaluated operands (`decltype`, `noexcept`, `sizeof`).
    let sfinae = "template <class T>\n\
                  int f(T, int x = sizeof(T)) __attribute__((enable_if(x == 4, \"\"))) { return x; }\n\
                  template <class T>\n\
                  auto probe(T t) -> decltype(f(t), typename T::missing{});\n\
                  int probe(...) { return 0; }\n\
                  int r = probe(1);\n";
    let (errs, msgs, rows) =
        parse_unit("hunt9-sfinae", sfinae, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (true, true)
    );

    for (tag, use_line) in [
        ("hunt9-decltype", "using R = decltype(f(1));\n"),
        ("hunt9-noexcept", "constexpr bool b = noexcept(f(1));\n"),
        ("hunt9-sizeof-op", "constexpr unsigned long n = sizeof(f(1));\n"),
    ] {
        let uneval = format!(
            "template <class T>\n\
             int f(T, int x = sizeof(T)) __attribute__((enable_if(x == 4, \"\"))) {{ return x; }}\n\
             {use_line}"
        );
        let (errs, msgs, rows) = parse_unit(tag, &uneval, &[], |ast| params_of_named_fn(ast, "f"));
        assert_eq!(errs, 0, "{tag}: msgs={msgs:?}");
        assert_eq!(
            spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1).pair,
            (true, true),
            "{tag}"
        );
    }
}

#[test]
fn enable_if_constructor_init_poi_shapes() {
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

    let hdr = "\
struct D { [[deprecated]] static constexpr int old = 1; };
template <class T> struct S {
  constexpr S(int a, int x = T::old) __attribute__((enable_if(a == 1, \"\"))) {}
};
";

    // All 9 constructor initialization shapes + direct-paren, verified against
    // both clang++-19 and clang++-22.
    for (tag, body, want_loc) in [
        ("poi-ctor-1-direct-list", "S<D> s{1};\n", (5, 6)),
        ("poi-ctor-2-temp-copy", "S<D> s = S<D>(1);\n", (5, 10)),
        ("poi-ctor-3-return-list", "S<D> h() { return {1}; }\n", (5, 19)),
        ("poi-ctor-4-agg-nested", "struct Q { S<D> s; }; Q q = {{1}};\n", (5, 30)),
        ("poi-ctor-5-param-list", "void k(const S<D>&); void m() { k({1}); }\n", (5, 35)),
        ("poi-ctor-6-copy-list", "S<D> s = {1};\n", (5, 6)),
        ("poi-ctor-7-agg-elide", "struct Q { S<D> s; }; Q q = {1};\n", (5, 30)),
        ("poi-ctor-8-param-conv", "void k(const S<D>&); void m() { k(1); }\n", (5, 35)),
        ("poi-ctor-9-copy-init", "S<D> s = 1;\n", (5, 6)),
        ("poi-ctor-direct-paren", "S<D> s(1);\n", (5, 6)),
    ] {
        let src = format!("{hdr}{body}");
        let rep =
            parse_unit_report(tag, &src, &[], |ast| params_of_kind(ast, DeclKind::CXXConstructor));
        assert_eq!(rep.errors, 0, "{tag}: diags={:?}", rep.diagnostics);
        assert!(
            rep.diagnostics.iter().any(|d| d.message.contains("'old' is deprecated")),
            "{tag}: expected deprecation warning, got {:?}",
            rep.diagnostics
        );
        assert_eq!(inst_note_locs(&rep), vec![want_loc], "{tag}: diags={:?}", rep.diagnostics);
        let ctors = rep.value.unwrap();
        assert_eq!(
            spec_param(&ctors, None, Some(SpecKind::ImplicitInstantiation), 1).pair,
            (true, true),
            "{tag}"
        );
    }

    // Default initialization `S<D> s;` -> note at `s` (5:6), matching clang 19/22.
    let def_init = "\
struct D { [[deprecated]] static constexpr int old = 1; };
template <class T> struct S {
  constexpr S(int x = T::old) __attribute__((enable_if(x == 1, \"\"))) {}
};
S<D> s;
";
    let rep = parse_unit_report("poi-ctor-default-init", def_init, &[], |ast| {
        params_of_kind(ast, DeclKind::CXXConstructor)
    });
    assert_eq!(rep.errors, 0, "diags={:?}", rep.diagnostics);
    assert_eq!(inst_note_locs(&rep), vec![(5, 6)], "diags={:?}", rep.diagnostics);
    assert_eq!(
        spec_param(&rep.value.unwrap(), None, Some(SpecKind::ImplicitInstantiation), 0).pair,
        (true, true)
    );
}

#[test]
fn enable_if_function_and_member_poi_shapes() {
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

    // Free function, member of class template spec, member template, explicit-object member.
    let free_fn = "\
struct D { [[deprecated]] static constexpr int old = 1; };
template <class T> int f(int a, int x = T::old) __attribute__((enable_if(a == 1, \"\"))) { return x; }
int r = f<D>(1);
";
    let rep = parse_unit_report("poi-free-fn", free_fn, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(rep.errors, 0, "diags={:?}", rep.diagnostics);
    assert_eq!(inst_note_locs(&rep), vec![(3, 9)], "diags={:?}", rep.diagnostics);

    let mem_fn = "\
struct D { [[deprecated]] static constexpr int old = 1; };
template <class T> struct S {
  int f(int a, int x = T::old) __attribute__((enable_if(a == 1, \"\"))) { return x; }
};
int r = S<D>().f(1);
";
    let rep19 = parse_unit_report("poi-mem-fn-19", mem_fn, &["-fclang-compat=19"], |ast| {
        params_of_named_fn(ast, "f")
    });
    assert_eq!(rep19.errors, 0, "diags={:?}", rep19.diagnostics);
    assert_eq!(inst_note_locs(&rep19), vec![(5, 9)], "diags={:?}", rep19.diagnostics);
    let rep22 = parse_unit_report("poi-mem-fn-22", mem_fn, &["-fclang-compat=22"], |ast| {
        params_of_named_fn(ast, "f")
    });
    assert_eq!(rep22.errors, 0, "diags={:?}", rep22.diagnostics);
    assert_eq!(inst_note_locs(&rep22), vec![(5, 16)], "diags={:?}", rep22.diagnostics);

    let mem_tmpl = "\
struct D { [[deprecated]] static constexpr int old = 1; };
struct S {
  template <class T> int f(int a, int x = T::old) __attribute__((enable_if(a == 1, \"\"))) { return x; }
};
int r = S().f<D>(1);
";
    let rep = parse_unit_report("poi-mem-tmpl", mem_tmpl, &[], |ast| params_of_named_fn(ast, "f"));
    assert_eq!(rep.errors, 0, "diags={:?}", rep.diagnostics);
    assert_eq!(inst_note_locs(&rep), vec![(5, 13)], "diags={:?}", rep.diagnostics);

    let exp_obj = "\
struct D { [[deprecated]] static constexpr int old = 1; };
template <class T> struct S {
  int f(this S, int a, int x = T::old) __attribute__((enable_if(a == 1, \"\"))) { return x; }
};
int r = S<D>().f(1);
";
    let rep = parse_unit_report("poi-exp-obj", exp_obj, &["-std=c++23"], |ast| {
        params_of_named_fn(ast, "f")
    });
    assert_eq!(rep.errors, 0, "diags={:?}", rep.diagnostics);
    assert_eq!(inst_note_locs(&rep), vec![(5, 16)], "diags={:?}", rep.diagnostics);
}

#[test]
fn enable_if_failed_arg_conversion_stops_before_default() {
    // 1. Strict path (explicit-object member in class template, C++23):
    //    shifted argument fails to convert to `this C self`, stopping before
    //    `T::value` is instantiated -> 0 errors, fallback chosen, `(None, true)`.
    let strict_cls = "\
template <class T> struct C {
  int f(this C self, int a, int x = T::value) __attribute__((enable_if(a == 0, \"a\"))) { return x; }
  long f(...) { return 2; }
};
long r = C<int>().f(0);
static_assert(sizeof(C<int>().f(0)) == sizeof(long));
";
    let (errs, msgs, rows) = parse_unit("argconv-strict-cls", strict_cls, &["-std=c++23"], |ast| {
        params_of_named_fn(ast, "f")
    });
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, None, Some(SpecKind::ImplicitInstantiation), 2).pair,
        (false, true)
    );

    // 2. Strict path (explicit-object member template, C++23).
    let strict_mft = "\
struct C {
  template <class T> int f(this C self, T a, int x = T::value) __attribute__((enable_if(a == 0, \"a\"))) { return x; }
  long f(...) { return 2; }
};
long r = C().f(0);
static_assert(sizeof(C().f(0)) == sizeof(long));
";
    let (errs, msgs, rows) = parse_unit("argconv-strict-mft", strict_mft, &["-std=c++23"], |ast| {
        params_of_named_fn(ast, "f")
    });
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 2).pair,
        (false, true)
    );

    // Strict path where shifted 1st arg converts to `C` but 2nd param has no
    // arg and no default: stops before 3rd param's ill-formed default.
    let strict_missing = "\
template <class T> struct C {
  int f(this C self, int a, int x = T::value) __attribute__((enable_if(a == 0, \"a\"))) { return x; }
  long f(...) { return 2; }
};
long r = C<int>().f(C<int>{});
";
    let (errs, msgs, rows) =
        parse_unit("argconv-strict-missing", strict_missing, &["-std=c++23"], |ast| {
            params_of_named_fn(ast, "f")
        });
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, None, Some(SpecKind::ImplicitInstantiation), 2).pair,
        (false, true)
    );

    // 3. Non-strict path (deleted converting constructor, well-formed default):
    //    conversion of `1` to `P` fails -> stops before instantiating `x`,
    //    disables candidate -> `f(...)` wins with 0 errors, `(None, true)`.
    let nonstrict_ok_def = "\
struct P { P(int) = delete; };
template <class T> int f(T t, P p, int x = sizeof(T)) __attribute__((enable_if(true, \"\"))) { return 1; }
long f(...) { return 2; }
static_assert(sizeof(f(0, 1)) == sizeof(long));
";
    let (errs, msgs, rows) = parse_unit("argconv-nonstrict-ok", nonstrict_ok_def, &[], |ast| {
        params_of_named_fn(ast, "f")
    });
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 2).pair,
        (false, true)
    );

    // 4. Non-strict path with ill-formed deferred default `T::nope`:
    //    stops before instantiating `T::nope` -> 0 errors, `(None, true)`.
    let nonstrict_bad_def = "\
struct P { P(int) = delete; };
template <class T> int f(T t, P p, int x = T::nope) __attribute__((enable_if(true, \"\"))) { return 1; }
long f(...) { return 2; }
static_assert(sizeof(f(0, 1)) == sizeof(long));
";
    let (errs, msgs, rows) = parse_unit("argconv-nonstrict-bad", nonstrict_bad_def, &[], |ast| {
        params_of_named_fn(ast, "f")
    });
    assert_eq!(errs, 0, "msgs={msgs:?}");
    assert_eq!(
        spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 2).pair,
        (false, true)
    );
}

#[test]
fn enable_if_failed_default_disables_candidate() {
    // Single candidate: 2 errors (hard default error + no matching function),
    // candidate disabled with its `enable_if` message, pair restored to `(None, true)`.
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
    assert_eq!(
        spec_param(&rep.value.unwrap(), Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, true)
    );

    // Fallback overload `long f(...)`: 1 hard default error, fallback wins, `(None, true)`.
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
    assert_eq!(
        spec_param(&rep.value.unwrap(), Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, true)
    );

    // Multiple `enable_if` attributes: failure disables by the FIRST attribute.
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
    assert_eq!(
        spec_param(&rep.value.unwrap(), Some(SpecKind::ImplicitInstantiation), None, 1).pair,
        (false, true)
    );
}

#[test]
fn enable_if_failed_default_member_functions() {
    // Member functions (both single non-overloaded and overloaded with fallback).
    let mem_single = "\
template <class T> struct S {
  int f(int a, int x = T::value) __attribute__((enable_if(a == 0, \"m\"))) { return x; }
};
int r = S<int>().f(0);
";
    let rep = parse_unit_report("fail-disables-mem-single", mem_single, &[], |ast| {
        params_of_named_fn(ast, "f")
    });
    assert_eq!(rep.errors, 1, "diags={:?}", rep.diagnostics);
    assert_eq!(
        spec_param(&rep.value.unwrap(), None, Some(SpecKind::ImplicitInstantiation), 1).pair,
        (false, true)
    );

    let mem_overloaded = "\
template <class T> struct S {
  int f(int a, int x = T::value) __attribute__((enable_if(a == 0, \"m\"))) { return x; }
  long f(...) { return 2; }
};
long r = S<int>().f(0);
static_assert(sizeof(S<int>().f(0)) == sizeof(long));
";
    let rep = parse_unit_report("fail-disables-mem-ovl", mem_overloaded, &[], |ast| {
        params_of_named_fn(ast, "f")
    });
    // Two calls omitting `x`: each re-instantiates and reports the failed default once.
    assert_eq!(rep.errors, 2, "diags={:?}", rep.diagnostics);
    assert_eq!(
        spec_param(&rep.value.unwrap(), None, Some(SpecKind::ImplicitInstantiation), 1).pair,
        (false, true)
    );
}

#[test]
fn enable_if_is_constructible_no_spurious_constraint_note() {
    let all_notes = |rep: &FrontEndReport<Vec<ParamRow>>| -> Vec<(u32, u32, String)> {
        rep.diagnostics
            .iter()
            .flat_map(|d| d.notes.iter())
            .map(|n| {
                let loc = n.location.as_ref().expect("note location");
                (loc.line, loc.column, n.message.clone())
            })
            .collect()
    };

    // Direct `__is_constructible(S<int>)`: no spurious constraint-substitution note;
    // note points at `__is_constructible` (4:20); pair restored to `(None, true)`.
    let direct = "\
template <class T> struct S {
  S(int x = T::nope) __attribute__((enable_if(x == 1, \"\"))) {}
};
constexpr bool b = __is_constructible(S<int>);
";
    let rep = parse_unit_report("is-ctor-direct", direct, &[], |ast| {
        params_of_kind(ast, DeclKind::CXXConstructor)
    });
    assert_eq!(rep.errors, 1, "diags={:?}", rep.diagnostics);
    let notes = all_notes(&rep);
    assert!(
        !notes.iter().any(|(_, _, m)| m.contains("constraint expression")),
        "unexpected constraint note: {notes:?}"
    );
    assert_eq!(notes.len(), 1, "notes={notes:?}");
    assert_eq!((notes[0].0, notes[0].1), (4, 20), "notes={notes:?}");
    assert!(notes[0].2.contains("in instantiation of default function argument"));
    assert_eq!(
        spec_param(&rep.value.unwrap(), None, Some(SpecKind::ImplicitInstantiation), 0).pair,
        (false, true)
    );

    // Subobject `__is_constructible(A)` where `A` has member `S<int> s;`:
    // matches clang 19/22 exactly: 1 error, note at `S` (1:27) followed by
    // implicit default constructor note at `A` (4:8), no constraint note.
    let subobj = "\
template <class T> struct S {
  S(int x = T::nope) __attribute__((enable_if(x == 1, \"\"))) {}
};
struct A { S<int> s; };
constexpr bool b = __is_constructible(A);
";
    let rep = parse_unit_report("is-ctor-subobj", subobj, &[], |ast| {
        params_of_kind(ast, DeclKind::CXXConstructor)
    });
    assert_eq!(rep.errors, 1, "diags={:?}", rep.diagnostics);
    let notes = all_notes(&rep);
    assert!(
        !notes.iter().any(|(_, _, m)| m.contains("constraint expression")),
        "unexpected constraint note: {notes:?}"
    );
    assert_eq!(notes.len(), 2, "notes={notes:?}");
    assert_eq!((notes[0].0, notes[0].1), (1, 27), "notes={notes:?}");
    assert!(notes[0].2.contains("in instantiation of default function argument"));
    assert_eq!((notes[1].0, notes[1].1), (4, 8), "notes={notes:?}");
    assert!(notes[1].2.contains("while declaring the implicit default constructor for 'A'"));
    assert_eq!(
        spec_param(&rep.value.unwrap(), None, Some(SpecKind::ImplicitInstantiation), 0).pair,
        (false, true)
    );
}

#[test]
fn enable_if_written_refs_parity() {
    // Written-ref rows and keys of a default instantiated via `enable_if`
    // match the ordinary first-use path with keys ON and OFF and 0 `spec-miss`.
    let dir = scratch("enable-if-wrefs");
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
}

#[test]
fn enable_if_pch_snapshot() {
    // PCH snapshot write/check/load with deferred default instantiated via `enable_if`.
    let pdir = scratch("enable-if-pch");
    let hdr = "\
template <class T>
constexpr int f(T, int x = sizeof(T)) __attribute__((enable_if(x == 4, \"\"))) { return 1; }
constexpr int f(...) { return 2; }
inline int touch_pch() { return f(1, 4); }
";
    std::fs::write(pdir.join("p.h"), hdr).unwrap();
    std::fs::write(pdir.join("used.cpp"), "static_assert(f(0) == 1);\n").unwrap();
    std::fs::write(pdir.join("unused.cpp"), "static_assert(f(0, 4) == 1);\n").unwrap();
    let wd = pdir.to_string_lossy().into_owned();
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
        assert_eq!(out.contains("sizeof 'int'"), expect_sizeof, "{file}:\n{out}");
    }
}

#[test]
fn enable_if_module_image() {
    // C++20 module declaration image with deferred default instantiated via `enable_if`.
    let mdir = scratch("enable-if-mod");
    let munit = "\
export module mo_eif;
export template <class T>
constexpr int f(T, int x = sizeof(T)) __attribute__((enable_if(x == 4, \"\"))) { return 1; }
export constexpr int f(...) { return 2; }
export inline int touch_mod() { return f(1, 4); }
";
    std::fs::write(mdir.join("mo_eif.cppm"), munit).unwrap();
    std::fs::write(mdir.join("used.cpp"), "import mo_eif;\nstatic_assert(f(0) == 1);\n").unwrap();
    std::fs::write(mdir.join("unused.cpp"), "import mo_eif;\nstatic_assert(f(0, 4) == 1);\n")
        .unwrap();
    let mbuild: Vec<String> = vec![
        "-working-directory".into(),
        mdir.to_string_lossy().into_owned(),
        "--target=aarch64-unknown-linux-gnu".into(),
        "-std=c++20".into(),
        "-v".into(),
        "-fkiln-bmi-image".into(),
        "--precompile".into(),
        "-x".into(),
        "c++-module".into(),
        "mo_eif.cppm".into(),
        "-o".into(),
        "mo_eif.pcm".into(),
    ];
    let (code, _, err) = run_driver(&mbuild);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("with a declaration image of "), "{err}");
    let mod_img = format!("-fmodule-file=mo_eif={}", mdir.join("mo_eif.pcm").to_str().unwrap());
    for (file, want) in [("used.cpp", true), ("unused.cpp", false)] {
        let cl: Vec<String> = vec![
            "-fsyntax-only".into(),
            "--target=aarch64-unknown-linux-gnu".into(),
            "-std=c++20".into(),
            "-fkiln-bmi-image".into(),
            mod_img.clone(),
            mdir.join(file).to_str().unwrap().to_owned(),
        ];
        let rep = run_front_end("kiln++", &cl, FrontEndOptions::default(), |fe| {
            params_of_named_fn(fe.ast, "f")
        })
        .expect("module run_front_end");
        assert_eq!(rep.errors, 0, "{file}: diags={:?}", rep.diagnostics);
        assert_eq!(
            spec_param(&rep.value.unwrap(), Some(SpecKind::ImplicitInstantiation), None, 1).pair,
            (want, true),
            "{file}"
        );
    }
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

/// Runs `src` at both `-fclang-compat=19` and `-fclang-compat=22` under C++20
/// and returns `(default_arg_notes, disabled_notes)` as `(line, col, message)`
/// tuples for each compat level, asserting they match `expected_default` and
/// `expected_disabled`.
fn assert_enable_if_scoping_notes(
    tag: &str,
    src: &str,
    expected_default: &[(u32, u32, &str)],
    expected_disabled: &[(u32, u32, &str)],
) {
    for compat in [19u32, 22u32] {
        let compat_flag = format!("-fclang-compat={compat}");
        let rep = parse_unit_report(
            &format!("{tag}-c{compat}"),
            src,
            &["-std=c++20", &compat_flag],
            |_| (),
        );
        let default_notes: Vec<(u32, u32, String)> = rep
            .diagnostics
            .iter()
            .flat_map(|d| d.notes.iter())
            .filter(|n| n.message.contains("in instantiation of default function argument"))
            .map(|n| {
                let loc = n.location.as_ref().expect("default-arg note location");
                (loc.line, loc.column, n.message.clone())
            })
            .collect();
        let disabled_notes: Vec<(u32, u32, String)> = rep
            .diagnostics
            .iter()
            .flat_map(|d| d.notes.iter())
            .filter(|n| n.message.contains("candidate disabled:"))
            .map(|n| {
                let loc = n.location.as_ref().expect("disabled note location");
                (loc.line, loc.column, n.message.clone())
            })
            .collect();
        assert_eq!(
            default_notes.len(),
            expected_default.len(),
            "{tag} compat={compat}: default_notes={default_notes:?} diags={:?}",
            rep.diagnostics
        );
        for (got, &(line, col, sub)) in default_notes.iter().zip(expected_default) {
            assert_eq!(
                (got.0, got.1),
                (line, col),
                "{tag} compat={compat}: wrong default-arg note loc: got={got:?}"
            );
            assert!(got.2.contains(sub), "{tag} compat={compat}: expected `{sub}` in `{}`", got.2);
        }
        assert_eq!(
            disabled_notes.len(),
            expected_disabled.len(),
            "{tag} compat={compat}: disabled_notes={disabled_notes:?} diags={:?}",
            rep.diagnostics
        );
        for (got, &(line, col, sub)) in disabled_notes.iter().zip(expected_disabled) {
            assert_eq!(
                (got.0, got.1),
                (line, col),
                "{tag} compat={compat}: wrong disabled note loc: got={got:?}"
            );
            assert!(got.2.contains(sub), "{tag} compat={compat}: expected `{sub}` in `{}`", got.2);
        }
    }
}

#[test]
#[allow(clippy::too_many_lines, reason = "pins nested arg conversion enable_if_loc scoping")]
fn enable_if_scoping_no_inheritance_across_arg_conversions() {
    // 1. Converting constructor inside an enable_if-constrained callee:
    //    inner note points at arg `1` (12:9), never outer call `k` (11:5).
    let conv_ctor = "\
template <class T> struct BadInner { static constexpr int v = T::missing_inner; };
template <class T> struct BadOuter { static constexpr int v = T::missing_outer; };
template <class T> struct Inner {
    Inner(int x, int d = BadInner<T>::v) __attribute__((enable_if(d > 0, \"inner\")));
};
template <class T> struct Outer {
    static void k(Inner<T> a, int d = BadOuter<T>::v) __attribute__((enable_if(d > 0, \"outer\")));
    static void k(double);
};
void use() {
    Outer<int>::k(
        1
    );
}
";
    assert_enable_if_scoping_notes(
        "scope-inherit-conv-ctor",
        conv_ctor,
        &[(12, 9, "'Inner<int>'")],
        &[],
    );

    // 2. Conversion function feeding an enable_if-constrained callee:
    //    outer default note points at `k` (10:5) and disables `outer`.
    let conv_fn_outer = "\
template <class T> struct BadOuter { static constexpr int v = T::missing_outer; };
struct Src {
    operator int() const { return 1; }
};
template <class T> struct Callee {
    static void k(int, int d = BadOuter<T>::v) __attribute__((enable_if(d > 0, \"outer\")));
};
void use() {
    Src s;
    Callee<int>::k(
        s
    );
}
";
    assert_enable_if_scoping_notes(
        "scope-inherit-conv-fn-outer",
        conv_fn_outer,
        &[(10, 5, "'k<int>'")],
        &[(6, 17, "candidate disabled: outer")],
    );

    // 3. Conversion function template whose enable_if invokes a helper with a
    //    deferred default during argument conversion: inner default notes point
    //    at `ok(1)` (8:49), never at outer `k` (17:5).
    let conv_fn_tmpl = "\
template <class U> struct BadInner { static constexpr int v = U::missing_inner; };
template <class U> struct Helper {
    static constexpr bool ok(int, int d = BadInner<U>::v) __attribute__((enable_if(d > 0, \"inner\")));
    static constexpr bool ok(double) { return false; }
};
struct Src {
    template <class U>
    operator U() const __attribute__((enable_if(Helper<U>::ok(1), \"conv\")));
};
template <class T> struct BadOuter { static constexpr int v = T::missing_outer; };
template <class T> struct Callee {
    static void k(int, int d = BadOuter<T>::v) __attribute__((enable_if(d > 0, \"outer\")));
    static void k(double);
};
void use() {
    Src s;
    Callee<int>::k(
        s
    );
}
";
    assert_enable_if_scoping_notes(
        "scope-inherit-conv-fn-tmpl",
        conv_fn_tmpl,
        &[(8, 49, "'ok<int>'"), (8, 49, "'ok<double>'")],
        &[(8, 5, "candidate disabled: conv")],
    );

    // 4. Nested braced init `Host<int>::k({ { 1 } })` at all three levels:
    //    - Inner fails -> `{ 1 }` (17:13)
    //    - Mid fails   -> `{ { 1 } }` (13:9)
    //    - Outer fails -> `k` (9:5)
    let nested_inner = "\
template <class T> struct BadInner { static constexpr int v = T::missing_inner; };
template <class T> struct BadMid { static constexpr int v = T::missing_mid; };
template <class T> struct BadOuter { static constexpr int v = T::missing_outer; };
template <class T> struct Inner {
    Inner(int, int d = BadInner<T>::v) __attribute__((enable_if(d > 0, \"inner\")));
};
template <class T> struct Mid {
    Mid(Inner<T>, int d = BadMid<T>::v) __attribute__((enable_if(d > 0, \"mid\")));
};
template <class T> struct Host {
    static void k(Mid<T>, int d = BadOuter<T>::v) __attribute__((enable_if(d > 0, \"outer\")));
    static void k(double);
};
void use() {
    Host<int>::k(
        {
            { 1 }
        }
    );
}
";
    assert_enable_if_scoping_notes(
        "scope-inherit-nested-braced-inner",
        nested_inner,
        &[(17, 13, "'Inner<int>'")],
        &[],
    );

    let nested_mid = "\
template <class T> struct BadMid { static constexpr int v = T::missing_mid; };
template <class T> struct BadOuter { static constexpr int v = T::missing_outer; };
template <class T> struct Inner { Inner(int); };
template <class T> struct Mid {
    Mid(Inner<T>, int d = BadMid<T>::v) __attribute__((enable_if(d > 0, \"mid\")));
};
template <class T> struct Host {
    static void k(Mid<T>, int d = BadOuter<T>::v) __attribute__((enable_if(d > 0, \"outer\")));
    static void k(double);
};
void use() {
    Host<int>::k(
        {
            { 1 }
        }
    );
}
";
    assert_enable_if_scoping_notes(
        "scope-inherit-nested-braced-mid",
        nested_mid,
        &[(13, 9, "'Mid<int>'")],
        &[],
    );

    let nested_outer = "\
template <class T> struct BadOuter { static constexpr int v = T::missing_outer; };
template <class T> struct Inner { Inner(int); };
template <class T> struct Mid { Mid(Inner<T>); };
template <class T> struct Host {
    static void k(Mid<T>, int d = BadOuter<T>::v) __attribute__((enable_if(d > 0, \"outer\")));
    static void k(double);
};
void use() {
    Host<int>::k(
        {
            { 1 }
        }
    );
}
";
    assert_enable_if_scoping_notes(
        "scope-inherit-nested-braced-outer",
        nested_outer,
        &[(9, 5, "'k<int>'")],
        &[(5, 17, "candidate disabled: outer")],
    );
}

#[test]
#[allow(clippy::too_many_lines, reason = "pins enable_if_loc retention across all candidate paths")]
fn enable_if_scoping_no_loss_across_candidate_paths() {
    // 1. Two candidates of ONE set each with enable_if + deferred default:
    //    both direct call (8:5) and copy-init (10:9) preserve loc for candidate 2.
    let two_cands_call = "\
template <class T> struct Bad1 { static constexpr int v = T::missing1; };
template <class T> struct Bad2 { static constexpr int v = T::missing2; };
template <class T> struct S {
    static int f(int x, int d = Bad1<T>::v) __attribute__((enable_if(d > 0, \"c1\")));
    static int f(long x, int d = Bad2<T>::v) __attribute__((enable_if(d > 0, \"c2\")));
};
void use() {
    S<int>::f(1);
}
";
    assert_enable_if_scoping_notes(
        "scope-loss-two-cands-call",
        two_cands_call,
        &[(8, 5, "'f<int>'"), (8, 5, "'f<int>'")],
        &[(4, 16, "candidate disabled: c1"), (5, 16, "candidate disabled: c2")],
    );

    let two_cands_copy = "\
template <class T> struct Bad1 { static constexpr int v = T::missing1; };
template <class T> struct Bad2 { static constexpr int v = T::missing2; };
template <class T> struct Box {
    Box(int, int d = Bad1<T>::v) __attribute__((enable_if(d > 0, \"c1\")));
    Box(long, int d = Bad2<T>::v) __attribute__((enable_if(d > 0, \"c2\")));
};
void sink(Box<int>);
void use() {
    sink(
        1
    );
}
";
    assert_enable_if_scoping_notes(
        "scope-loss-two-cands-copy",
        two_cands_copy,
        &[(10, 9, "'Box<int>'"), (10, 9, "'Box<int>'")],
        &[],
    );

    // 2. Deferred template candidate injected by `defer.rs` (compat 22 two-phase
    //    and compat 19 eager): both copy-init (10:9) and free call (6:5).
    let deferred_copy = "\
template <class T> struct Bad { static constexpr int v = T::missing; };
template <class T> struct Box {
    Box(double);
    template <class U>
    Box(U, int d = Bad<T>::v) __attribute__((enable_if(d > 0, \"deferred_tmpl\")));
};
void sink(Box<int>);
void use() {
    sink(
        1
    );
}
";
    assert_enable_if_scoping_notes(
        "scope-loss-deferred-copy",
        deferred_copy,
        &[(10, 9, "'Box<int>'")],
        &[],
    );

    let deferred_call = "\
template <class T> struct Bad { static constexpr int v = T::missing; };
void f(double);
template <class U>
void f(U, int d = Bad<U>::v) __attribute__((enable_if(d > 0, \"deferred_call\")));
void use() {
    f(
        1
    );
}
";
    assert_enable_if_scoping_notes(
        "scope-loss-deferred-call",
        deferred_call,
        &[(6, 5, "'f<int>'")],
        &[],
    );

    // 3. Template candidate whose deduction ran first in copy-init (`ics.rs`):
    //    `deduce_call` clears enable_if_loc and restores it for `add_candidate_body`.
    let tmpl_deduce_copy = "\
template <class T> struct Bad { static constexpr int v = T::missing; };
template <class T> struct Box {
    template <class U>
    Box(U, int d = Bad<T>::v) __attribute__((enable_if(d > 0, \"tmpl_ctor\")));
};
void sink(Box<int>);
void use() {
    sink(
        1
    );
}
";
    assert_enable_if_scoping_notes(
        "scope-loss-tmpl-deduce-copy",
        tmpl_deduce_copy,
        &[(9, 9, "'Box<int>'")],
        &[],
    );

    // 4. Inherited constructors (2-arg direct at `d` 12:18 + copy-init at `2L` 14:9)
    //    plus explicit copy-ctor-before-converting-ctor control (at `1` 7:17).
    let inherited = "\
template <class T> struct Bad1 { static constexpr int v = T::missing1; };
template <class T> struct Bad2 { static constexpr int v = T::missing2; };
template <class T> struct Base {
    Base(int, int, int d = Bad1<T>::v) __attribute__((enable_if(d > 0, \"inh2\")));
    Base(long, int d = Bad2<T>::v) __attribute__((enable_if(d > 0, \"inh1\")));
};
template <class T> struct Derived : Base<T> {
    using Base<T>::Base;
};
void sink(Derived<int>);
void use() {
    Derived<int> d(1, 2);
    sink(
        2L
    );
}
";
    assert_enable_if_scoping_notes(
        "scope-loss-inherited-ctor",
        inherited,
        &[(12, 18, "'Base<int>'"), (14, 9, "'Base<int>'")],
        &[],
    );

    let copy_ctor_first = "\
template <class T> struct Bad { static constexpr int v = T::missing; };
template <class T> struct Base {
    Base(const Base&) = default;
    Base(int, int d = Bad<T>::v) __attribute__((enable_if(d > 0, \"b\")));
};
void use() {
    Base<int> b(1);
}
";
    assert_enable_if_scoping_notes(
        "scope-loss-copy-ctor-first",
        copy_ctor_first,
        &[(7, 17, "'Base<int>'")],
        &[(4, 5, "candidate disabled: b")],
    );

    // 5. CTAD implicit guide from enable_if constructor (`Box b(1)` at 6:9).
    let ctad = "\
template <class T> struct Bad { static constexpr int v = T::missing; };
template <class T> struct Box {
    Box(T, int d = Bad<T>::v) __attribute__((enable_if(d > 0, \"ctad\")));
};
void use() {
    Box b(
        1
    );
}
";
    assert_enable_if_scoping_notes(
        "scope-loss-ctad",
        ctad,
        &[(6, 9, "'Box<int>'")],
        &[(3, 5, "candidate disabled: ctad")],
    );

    // 6. Both phases of list-initialization: direct (`L<int> a{ 1 }` at 15:12)
    //    and copy-list-init (`sink({ 1 })` at 17:9).
    let list_direct = "\
namespace std {
template <class E> class initializer_list {
    const E *p; __SIZE_TYPE__ n;
public:
    constexpr initializer_list() : p(nullptr), n(0) {}
};
}
template <class T> struct Bad1 { static constexpr int v = T::missing1; };
template <class T> struct Bad2 { static constexpr int v = T::missing2; };
template <class T> struct L {
    L(std::initializer_list<int>, int d = Bad1<T>::v) __attribute__((enable_if(d > 0, \"p1\")));
    L(int, int d = Bad2<T>::v) __attribute__((enable_if(d > 0, \"p2\")));
};
void use() {
    L<int> a{ 1 };
}
";
    assert_enable_if_scoping_notes(
        "scope-loss-list-direct",
        list_direct,
        &[(15, 12, "'L<int>'"), (15, 12, "'L<int>'")],
        &[(12, 5, "candidate disabled: p2")],
    );

    let list_copy = "\
namespace std {
template <class E> class initializer_list {
    const E *p; __SIZE_TYPE__ n;
public:
    constexpr initializer_list() : p(nullptr), n(0) {}
};
}
template <class T> struct Bad1 { static constexpr int v = T::missing1; };
template <class T> struct Bad2 { static constexpr int v = T::missing2; };
template <class T> struct L {
    L(std::initializer_list<int>, int d = Bad1<T>::v) __attribute__((enable_if(d > 0, \"p1\")));
    L(int, int d = Bad2<T>::v) __attribute__((enable_if(d > 0, \"p2\")));
};
void sink(L<int>);
void use() {
    sink(
        { 1 }
    );
}
";
    assert_enable_if_scoping_notes(
        "scope-loss-list-copy",
        list_copy,
        &[(17, 9, "'L<int>'"), (17, 9, "'L<int>'")],
        &[],
    );

    // 7. Rewritten (`!=`) and reversed (`1 == e`) operator candidates with
    //    enable_if: both converting-ctor argument (13:9) and template enable_if
    //    condition calling a deferred-default helper (8:55).
    let oper_arg_conv = "\
template <class T> struct Bad { static constexpr int v = T::missing; };
template <class T> struct Arg {
    Arg(int, int d = Bad<T>::v) __attribute__((enable_if(d > 0, \"arg\")));
};
template <class T> struct Eq {
    bool operator==(Arg<T>) const __attribute__((enable_if(true, \"eq\")));
    bool operator==(double) const { return true; }
};
void use() {
    Eq<int> e;
    bool b1 = (
        e !=
        1
    );
    bool b2 = (
        1
        == e
    );
}
";
    assert_enable_if_scoping_notes(
        "scope-loss-oper-arg-conv",
        oper_arg_conv,
        &[(13, 9, "'Arg<int>'")],
        &[],
    );

    let oper_tmpl = "\
template <class U> struct Bad { static constexpr int v = U::missing; };
template <class U> struct Helper {
    static constexpr bool ok(int, int d = Bad<U>::v) __attribute__((enable_if(d > 0, \"inner\")));
    static constexpr bool ok(double) { return false; }
};
struct Eq {
    template <class U>
    bool operator==(U) const __attribute__((enable_if(Helper<U>::ok(1), \"eq\")));
};
void use() {
    Eq e;
    bool b1 = (e != 1);
    bool b2 = (1 == e);
}
";
    assert_enable_if_scoping_notes(
        "scope-loss-oper-tmpl",
        oper_tmpl,
        &[(8, 55, "'ok<int>'")],
        &[(8, 10, "candidate disabled: eq"), (8, 10, "candidate disabled: eq")],
    );
}

#[test]
fn enable_if_scoping_no_stale_loc_inside_check() {
    // 1. Class instantiation (`Helper<int>::val`) triggered inside the outer
    //    enable_if deferred default: inner `pick(1)` gets its own call site
    //    (5:32), while outer `f(1)` gets (11:5).
    let class_inst_inside = "\
template <class T> struct BadInner { static constexpr int v = T::missing_inner; };
template <class T> struct Helper {
    static constexpr int pick(int, int d = BadInner<T>::v) __attribute__((enable_if(d > 0, \"hi\")));
    static constexpr int pick(double) { return 1; }
    static constexpr int val = pick(1);
};
template <class T> struct Outer {
    static int f(int, int d = Helper<T>::val) __attribute__((enable_if(d > 0, \"ho\")));
};
void use() {
    Outer<int>::f(1);
}
";
    assert_enable_if_scoping_notes(
        "scope-stale-class-inst",
        class_inst_inside,
        &[(5, 32, "'pick<int>'"), (11, 5, "'f<int>'")],
        &[],
    );

    // 2. Default-argument instantiation (`Inner<int>::g(1)`) triggered inside
    //    the outer enable_if deferred default: inner `g(1)` gets its own call
    //    site (7:31), while outer `f(1)` gets (10:5).
    let default_inst_inside = "\
template <class T> struct BadInner { static constexpr int v = T::missing_inner; };
template <class T> struct Inner {
    static constexpr int g(int, int d = BadInner<T>::v) __attribute__((enable_if(d > 0, \"gi\")));
    static constexpr int g(double) { return 1; }
};
template <class T> struct Outer {
    static int f(int, int d = Inner<T>::g(1)) __attribute__((enable_if(d > 0, \"fo\")));
};
void use() {
    Outer<int>::f(1);
}
";
    assert_enable_if_scoping_notes(
        "scope-stale-default-inst",
        default_inst_inside,
        &[(7, 31, "'g<int>'"), (10, 5, "'f<int>'")],
        &[],
    );
}

#[test]
#[allow(clippy::too_many_lines, reason = "pins all four unread-default enable_if candidate shapes")]
fn enable_if_instantiates_unread_omitted_defaults_for_every_candidate() {
    // WP-5494: `Sema::check_enable_if` (mirroring clang's `CheckEnableIf` /
    // `convertArgsForAvailabilityChecks`) instantiates every omitted deferred
    // default of an `enable_if` candidate once earlier arguments convert —
    // even when no `enable_if` condition reads that parameter, when the
    // condition evaluates to `false`, or when the candidate later loses
    // overload resolution.
    //
    // Four shapes, each pinned at both `-fclang-compat=19` and `22` for exact
    // diagnostics (line:col) and `(default_arg.is_some(), DEFAULT_ARG_PENDING)`:
    // 1. Unread failing default on a candidate that loses overload resolution.
    // 2. Unread deprecated default on a candidate that loses overload resolution.
    // 3. Unread failing default when the `enable_if` condition evaluates to false.
    // 4. Unread deprecated default when the `enable_if` condition evaluates to false.
    struct Case<'a> {
        tag: &'a str,
        src: &'a str,
        param_idx: u16,
        expected_errors: u32,
        primary_loc: (u32, u32),
        primary_substr: &'a str,
        inst_note_loc: (u32, u32),
        inst_note_substr: &'a str,
        extra_note: Option<(u32, u32, &'a str)>,
        expected_pair: (bool, bool),
    }

    let losing_err = "\
template <class T> int f(T a, long b, int x = T::nope) __attribute__((enable_if(a == 0, \"a\"))) { return x; }
int f(int a, int b) { return 1; }
int r = f(0, (short)1);
";
    let losing_dep = "\
struct D { [[deprecated]] static constexpr int old = 1; constexpr D() {} };
template <class T> int f(T a, long b, int x = T::old) __attribute__((enable_if(true, \"\"))) { return x; }
int f(D a, int b) { return 1; }
int r = f(D(), (short)1);
";
    let false_cond_err = "\
template <class T> int f(T a, int x = T::nope) __attribute__((enable_if(a == 1, \"a\"))) { return x; }
long f(...) { return 2; }
static_assert(sizeof(f(0)) == sizeof(long));
";
    let false_cond_dep = "\
struct D { [[deprecated]] static constexpr int old = 1; constexpr D() {} };
template <class T> int f(T a, int x = T::old) __attribute__((enable_if(false, \"no\"))) { return x; }
long f(...) { return 2; }
long r = f(D());
";

    let cases = [
        Case {
            tag: "unread-losing-err",
            src: losing_err,
            param_idx: 2,
            expected_errors: 1,
            primary_loc: (1, 47),
            primary_substr: "cannot be used prior to '::'",
            inst_note_loc: (3, 9),
            inst_note_substr: "in instantiation of default function argument expression for 'f<int>'",
            extra_note: None,
            expected_pair: (false, true),
        },
        Case {
            tag: "unread-losing-dep",
            src: losing_dep,
            param_idx: 2,
            expected_errors: 0,
            primary_loc: (2, 50),
            primary_substr: "'old' is deprecated",
            inst_note_loc: (4, 9),
            inst_note_substr: "in instantiation of default function argument expression for 'f<D>'",
            extra_note: Some((1, 14, "'old' has been explicitly marked deprecated here")),
            expected_pair: (true, true),
        },
        Case {
            tag: "unread-false-cond-err",
            src: false_cond_err,
            param_idx: 1,
            expected_errors: 1,
            primary_loc: (1, 39),
            primary_substr: "cannot be used prior to '::'",
            inst_note_loc: (3, 22),
            inst_note_substr: "in instantiation of default function argument expression for 'f<int>'",
            extra_note: None,
            expected_pair: (false, true),
        },
        Case {
            tag: "unread-false-cond-dep",
            src: false_cond_dep,
            param_idx: 1,
            expected_errors: 0,
            primary_loc: (2, 42),
            primary_substr: "'old' is deprecated",
            inst_note_loc: (4, 10),
            inst_note_substr: "in instantiation of default function argument expression for 'f<D>'",
            extra_note: Some((1, 14, "'old' has been explicitly marked deprecated here")),
            expected_pair: (true, true),
        },
    ];

    for c in &cases {
        for compat in [19u32, 22u32] {
            let compat_flag = format!("-fclang-compat={compat}");
            let rep = parse_unit_report(
                &format!("{}-c{compat}", c.tag),
                c.src,
                &["-std=c++20", &compat_flag],
                |ast| params_of_named_fn(ast, "f"),
            );
            assert_eq!(
                rep.errors, c.expected_errors,
                "{} compat={compat}: diags={:?}",
                c.tag, rep.diagnostics
            );
            assert_eq!(
                rep.diagnostics.len(),
                1,
                "{} compat={compat}: expected 1 primary diagnostic, got {:?}",
                c.tag,
                rep.diagnostics
            );
            let diag = &rep.diagnostics[0];
            let loc = diag.location.as_ref().expect("primary diagnostic location");
            assert_eq!(
                (loc.line, loc.column),
                c.primary_loc,
                "{} compat={compat}: primary loc mismatch: diag={diag:?}",
                c.tag
            );
            assert!(
                diag.message.contains(c.primary_substr),
                "{} compat={compat}: expected `{}` in `{}`",
                c.tag,
                c.primary_substr,
                diag.message
            );
            let expected_notes = if c.extra_note.is_some() { 2 } else { 1 };
            assert_eq!(
                diag.notes.len(),
                expected_notes,
                "{} compat={compat}: notes={:?}",
                c.tag,
                diag.notes
            );
            let inst_note = &diag.notes[0];
            let inst_loc = inst_note.location.as_ref().expect("inst note location");
            assert_eq!(
                (inst_loc.line, inst_loc.column),
                c.inst_note_loc,
                "{} compat={compat}: inst note loc mismatch: note={inst_note:?}",
                c.tag
            );
            assert!(
                inst_note.message.contains(c.inst_note_substr),
                "{} compat={compat}: expected `{}` in `{}`",
                c.tag,
                c.inst_note_substr,
                inst_note.message
            );
            if let Some((eline, ecol, esub)) = c.extra_note {
                let extra = &diag.notes[1];
                let eloc = extra.location.as_ref().expect("extra note location");
                assert_eq!(
                    (eloc.line, eloc.column),
                    (eline, ecol),
                    "{} compat={compat}: extra note loc mismatch: note={extra:?}",
                    c.tag
                );
                assert!(
                    extra.message.contains(esub),
                    "{} compat={compat}: expected `{esub}` in `{}`",
                    c.tag,
                    extra.message
                );
            }
            let rows = rep.value.as_ref().expect("AST rows");
            let p = spec_param(rows, Some(SpecKind::ImplicitInstantiation), None, c.param_idx);
            assert_eq!(
                p.pair, c.expected_pair,
                "{} compat={compat}: wrong (default_arg, DEFAULT_ARG_PENDING) pair",
                c.tag
            );
        }
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins four ADL enable_if default-arg variants across compat 19/22"
)]
fn enable_if_adl_default_arg_selection_and_ir_parity() {
    // Reduced from real code (WP-5494): an `enable_if` condition reads a
    // deferred default whose `sizeof(fresh(T{}))` changes under ADL from
    // `M::fresh(long)` (size 1, enabling the template) to `::fresh(int)`
    // (size 4, disabling the template in favor of `M::f(...)`). Pin both
    // dependent and plain return types at compat 19 and 22 for:
    // (a) selected callee of `M::f(PM{})` in written-refs and emitted LLVM IR,
    // (b) instantiated default's `fresh` written-refs row (including when the
    //     template candidate ends disabled), and
    // (c) `(Some, true)` on specialization parameter `x`.
    let variants = [
        (
            "dep-ret",
            "template<class T> struct id { using type = int; };\n\
             template<class T> typename id<T>::type f(T, int x = sizeof(fresh(T{})))\n\
                 __attribute__((enable_if(x == 1, \"\"))) { return 1; }\n",
            "M::f@8:12",
            "_ZN1M1fI2PMEEUa9enable_ifIXeqfL0p0_Li1EEENS_2idIT_E4typeES3_i",
        ),
        (
            "plain-ret",
            "template<class T> int f(T, int x = sizeof(fresh(T{})))\n\
                 __attribute__((enable_if(x == 1, \"\"))) { return 1; }\n",
            "M::f@7:12",
            "_ZN1M1fI2PMEEUa9enable_ifIXeqfL0p0_Li1EEEiT_i",
        ),
    ];

    for (vtag, fn_decl, fallback_loc, mangled_tmpl) in variants {
        for (with_global_fresh, mtag) in [(false, "local-fresh"), (true, "adl-fresh")] {
            let decl = if with_global_fresh {
                "extern \"C\" int fresh(int x) { return x; }\n"
            } else {
                "extern \"C\" int old(int x) { return x; }\n"
            };
            let src = format!(
                "{decl}\
                 struct PM {{ operator int() const {{ return 0; }} }};\n\
                 namespace M {{\n\
                   char fresh(long) {{ return 0; }}\n\
                   {fn_decl}\
                   inline int f(...) {{ return 2; }}\n\
                 }}\n\
                 int use() {{ return M::f(PM{{}}); }}\n"
            );
            for compat in [19u32, 22u32] {
                let tag = format!("adl-enable-if-{vtag}-{mtag}-c{compat}");
                let compat_flag = format!("-fclang-compat={compat}");
                let dir = scratch(&tag);
                let path = dir.join("t.cpp");
                std::fs::write(&path, &src).unwrap();
                let path_s = path.to_str().unwrap().to_owned();

                // (a) written-refs callee + (b) default-arg `fresh` row + (c) pair on `x`.
                let mut opts = FrontEndOptions::default();
                opts.written_refs = true;
                opts.written_ref_keys = true;
                let cl = vec![
                    "-fsyntax-only".into(),
                    "--target=aarch64-unknown-linux-gnu".into(),
                    "-std=c++20".into(),
                    compat_flag.clone(),
                    path_s.clone(),
                ];
                let rep = run_front_end("kiln++", &cl, opts, |fe| {
                    let dump = fe.ast.written_refs.dump(fe.ast, fe.sm, fe.main_file);
                    let rows = params_of_named_fn(fe.ast, "f");
                    (dump, rows)
                })
                .expect("run_front_end");
                assert_eq!(rep.errors, 0, "{tag}: diags={:?}", rep.diagnostics);
                let (dump, rows) = rep.value.expect("complete unit");

                let p = spec_param(&rows, Some(SpecKind::ImplicitInstantiation), None, 1);
                assert_eq!(p.name, "x", "{tag}");
                assert_eq!(p.pair, (true, true), "{tag}: x must be materialized (Some, true)");

                if with_global_fresh {
                    assert!(
                        dump.lines().any(|l| {
                            l.contains("expr  'f' -> ")
                                && l.contains(fallback_loc)
                                && !l.contains("M::f<PM>")
                        }),
                        "{tag}: expected fallback `{fallback_loc}` in dump:\n{dump}"
                    );
                    assert!(
                        dump.lines().any(|l| {
                            l.contains("expr  'fresh' -> fresh@1:16 spec=M::f<PM>@")
                                && l.contains("how=adl")
                                && l.contains("routes=adl-ns(::->fresh@1:16)")
                        }),
                        "{tag}: expected ADL `::fresh` default-arg row in dump:\n{dump}"
                    );
                } else {
                    assert!(
                        dump.lines().any(|l| {
                            l.contains("expr  'f' -> M::f<PM>@") && l.contains("in=use@")
                        }),
                        "{tag}: expected template `M::f<PM>` in dump:\n{dump}"
                    );
                    assert!(
                        dump.lines().any(|l| {
                            l.contains("expr  'fresh' -> M::fresh@4:6 spec=M::f<PM>@")
                                && l.contains("routes=ord(M@3:11->M::fresh@4:6)")
                        }),
                        "{tag}: expected `M::fresh` default-arg row in dump:\n{dump}"
                    );
                }

                // (a) LLVM IR call target in `use()`.
                let ir_args = vec![
                    "--target=aarch64-unknown-linux-gnu".into(),
                    "-std=c++20".into(),
                    compat_flag,
                    "-S".into(),
                    "-emit-llvm".into(),
                    "-o".into(),
                    "-".into(),
                    path_s,
                ];
                let (code, ir, stderr) = run_driver(&ir_args);
                assert_eq!(code, 0, "{tag}: IR emit failed: {stderr}");
                let expected_callee = if with_global_fresh { "@_ZN1M1fEz" } else { mangled_tmpl };
                assert!(
                    ir.contains(expected_callee),
                    "{tag}: expected IR call to `{expected_callee}`:\n{ir}"
                );
            }
        }
    }
}

/// WP-5494: C-variadic `enable_if` candidates push no default arguments during
/// the check (matching clang's `!Function->isVariadic()` gate), leaving omitted
/// deferred defaults unmaterialized as `(None, set)`; candidates dropped before
/// the `enable_if` check (unsatisfied `requires`-clause, arity mismatch) also
/// keep `(None, set)` in zero-error units (spec/ast.md §16.10).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins C-variadic and pre-check dropped enable_if shapes at compat 19 and 22"
)]
fn enable_if_c_variadic_skips_defaults_and_pre_check_dropped_candidates_keep_pending() {
    let var_a = "\
template <class T> constexpr int f(T, int x = sizeof(T), ...) __attribute__((enable_if(x == 4, \"\"))) { return 1; }
constexpr long f(...) { return 2; }
static_assert(sizeof(f(0)) == sizeof(long));
";
    let var_b = "\
template <class T> int f(T, int x = T::nope, ...) __attribute__((enable_if(true, \"\")));
long f(int);
long r = f(0);
";
    let var_c = "\
struct D { [[deprecated]] static constexpr int old = 1; };
template <class T> constexpr int f(T, int x = T::old, ...) __attribute__((enable_if(x == 1, \"\"))) { return 1; }
constexpr long f(...) { return 2; }
static_assert(sizeof(f(D{})) == sizeof(long));
";
    let var_non_tmpl = "\
constexpr int g(int, int x = 4, ...) __attribute__((enable_if(x == 4, \"\"))) { return 1; }
constexpr long g(...) { return 2; }
static_assert(sizeof(g(0)) == sizeof(long));
";
    let pre_drop_req = "\
template <class T> struct S {
  int f(int a, int x = T::nope) requires (sizeof(T) == 1) __attribute__((enable_if(true, \"\"))) { return 1; }
  long f(long) { return 2; }
};
long r = S<int>().f(0);
";
    let pre_drop_arity = "\
template <class T> struct S {
  int f(int a, int x = T::nope) __attribute__((enable_if(true, \"\"))) { return 1; }
  long f(int, int, int) { return 2; }
};
long r = S<int>().f(0, 1, 2);
";

    for compat in [19, 22] {
        let compat_flag = format!("-fclang-compat={compat}");
        for (tag, src) in [("var-a", var_a), ("var-b", var_b), ("var-c", var_c)] {
            let rep = parse_unit_report(
                &format!("wp5494-{tag}-c{compat}"),
                src,
                &["-std=c++26", &compat_flag],
                |ast| params_of_named_fn(ast, "f"),
            );
            assert_eq!(rep.errors, 0, "{tag} compat {compat}: diags={:?}", rep.diagnostics);
            assert!(
                rep.diagnostics.is_empty(),
                "{tag} compat {compat}: expected 0 diagnostics, got {:?}",
                rep.diagnostics
            );
            let rows = rep.value.unwrap();
            let specs: Vec<_> = rows
                .iter()
                .filter(|r| r.spec_kind == Some(SpecKind::ImplicitInstantiation) && r.idx == 1)
                .collect();
            if tag == "var-b" && compat == 22 {
                // Compat 22 skips the template by perfect match and never deduces f<int>.
                assert!(
                    specs.is_empty(),
                    "{tag} compat 22: expected no f<int> specialization, got rows={rows:?}"
                );
            } else {
                assert_eq!(specs.len(), 1, "{tag} compat {compat}: rows={rows:?}");
                assert_eq!(
                    specs[0].pair,
                    (false, true),
                    "{tag} compat {compat}: C-variadic deferred default must stay (None, set)"
                );
            }
        }

        let rep_g = parse_unit_report(
            &format!("wp5494-var-nontmpl-c{compat}"),
            var_non_tmpl,
            &["-std=c++26", &compat_flag],
            |_| (),
        );
        assert_eq!(rep_g.errors, 0, "var-nontmpl compat {compat}: diags={:?}", rep_g.diagnostics);
        assert!(
            rep_g.diagnostics.is_empty(),
            "var-nontmpl compat {compat}: expected 0 diagnostics, got {:?}",
            rep_g.diagnostics
        );

        for (tag, src) in [("pre-drop-req", pre_drop_req), ("pre-drop-arity", pre_drop_arity)] {
            let rep = parse_unit_report(
                &format!("wp5494-{tag}-c{compat}"),
                src,
                &["-std=c++26", &compat_flag],
                |ast| params_of_named_fn(ast, "f"),
            );
            assert_eq!(rep.errors, 0, "{tag} compat {compat}: diags={:?}", rep.diagnostics);
            assert!(
                rep.diagnostics.is_empty(),
                "{tag} compat {compat}: expected 0 diagnostics, got {:?}",
                rep.diagnostics
            );
            let rows = rep.value.unwrap();
            let matching: Vec<_> = rows
                .iter()
                .filter(|r| {
                    r.spec_kind.is_none()
                        && r.member_spec_kind == Some(SpecKind::ImplicitInstantiation)
                        && r.idx == 1
                        && r.name == "x"
                })
                .collect();
            assert_eq!(matching.len(), 1, "{tag} compat {compat}: rows={rows:?}");
            assert_eq!(
                matching[0].pair,
                (false, true),
                "{tag} compat {compat}: pre-check dropped candidate must keep (None, set)"
            );
        }
    }
}

/// WP-5513: on the strict explicit-object `enable_if` path, a missing
/// non-defaulted parameter stops checking before reaching later omitted
/// deferred defaults, leaving `self`/`a`/`b` as `(None, clear)` and `x` as
/// `(None, set)` in a zero-error unit at both compat 19 and 22 (for both
/// `T::nope` and `sizeof(T)`; spec/ast.md §16.10).
#[test]
fn enable_if_strict_explicit_object_missing_non_defaulted_keeps_pending() {
    let cases = [
        (
            "strict-eo-nope",
            "\
template <class T> struct C {
  operator int() const { return 0; }
  int f(this C self, int a, int b, int x = T::nope) __attribute__((enable_if(true, \"\"))) { return 1; }
  long f(...) { return 2; }
};
static_assert(sizeof(C<int>().f(C<int>(), 2)) == sizeof(long));
",
        ),
        (
            "strict-eo-sizeof",
            "\
template <class T> struct C {
  operator int() const { return 0; }
  int f(this C self, int a, int b, int x = sizeof(T)) __attribute__((enable_if(true, \"\"))) { return 1; }
  long f(...) { return 2; }
};
static_assert(sizeof(C<int>().f(C<int>(), 2)) == sizeof(long));
",
        ),
    ];

    for compat in [19, 22] {
        let compat_flag = format!("-fclang-compat={compat}");
        for (tag, src) in cases {
            let rep = parse_unit_report(
                &format!("wp5513-{tag}-c{compat}"),
                src,
                &["-std=c++26", &compat_flag],
                |ast| params_of_named_fn(ast, "f"),
            );
            assert_eq!(rep.errors, 0, "{tag} compat {compat}: diags={:?}", rep.diagnostics);
            assert!(
                rep.diagnostics.is_empty(),
                "{tag} compat {compat}: expected 0 diagnostics, got {:?}",
                rep.diagnostics
            );
            let rows = rep.value.unwrap();
            let inst_params: Vec<_> = rows
                .iter()
                .filter(|r| {
                    r.spec_kind.is_none()
                        && r.member_spec_kind == Some(SpecKind::ImplicitInstantiation)
                })
                .collect();
            assert_eq!(inst_params.len(), 4, "{tag} compat {compat}: rows={rows:?}");
            let expected = [
                (0usize, "self", (false, false)),
                (1usize, "a", (false, false)),
                (2usize, "b", (false, false)),
                (3usize, "x", (false, true)),
            ];
            for (idx, name, want_pair) in expected {
                let row = inst_params
                    .iter()
                    .find(|r| r.idx == idx)
                    .unwrap_or_else(|| panic!("{tag} compat {compat}: missing param {idx} ({name}) in {inst_params:?}"));
                assert_eq!(row.name, name, "{tag} compat {compat} param {idx}");
                assert_eq!(row.pair, want_pair, "{tag} compat {compat} param {idx} ({name})");
            }
        }
    }
}
