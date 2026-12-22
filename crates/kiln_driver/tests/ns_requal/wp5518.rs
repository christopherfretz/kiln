//! WP-5518 / WP-5524. Unit-wide aggregate stringized-literal holder enumeration
//! (`stringized_literal_holders`, `stringized_literal_holders_at`), exactness
//! causes (`HoldersInexactReason`), `DeclId` holder order, and whole-literal
//! verdict ([cpp.stringize], [temp.dep.expr], [conv.array], [over.match]).
//!
//! Reduced from real code.

use std::sync::Arc;

use kiln_ast::decl::{DeclKind, TemplLinkKind};
use kiln_ast::dump::AstNames;
use kiln_ast::expr::ExprKind;
use kiln_ast::{Ast, DeclId, ExprId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::front_end::{FrontEnd, run_front_end};
use kiln_driver::{
    HoldersInexactReason, Io, SharedWriter, StringizedHolders, StringizedKind,
    stringized_literal_holders, stringized_literal_holders_at, stringized_literal_kind,
    stringized_literal_kind_in,
};
use kiln_lex::Std;
use kiln_parse::{ConstexprLimits, ParseOptions};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::target::Target;
use kiln_source::symbol::Interner;
use kiln_source::{Loc, SourceManager};

use super::{RequalSession, Scratch, ns, options};

const TARGET: &str = "--target=aarch64-unknown-linux-gnu";

#[derive(Debug, PartialEq, Eq)]
struct HoldersSnap {
    holders: Vec<(String, StringizedKind)>,
    exact: bool,
    inexact_reason: Option<HoldersInexactReason>,
    verdict: StringizedKind,
}

fn snap(
    holders: &[(&str, StringizedKind)],
    exact: bool,
    inexact_reason: Option<HoldersInexactReason>,
    verdict: StringizedKind,
) -> HoldersSnap {
    HoldersSnap {
        holders: holders.iter().map(|&(name, kind)| (name.to_owned(), kind)).collect(),
        exact,
        inexact_reason,
        verdict,
    }
}

fn holders_snap(ast: &Ast, r: &StringizedHolders) -> HoldersSnap {
    let names = AstNames::new(ast);
    let holders = r
        .holders
        .iter()
        .map(|h| {
            let suffix = if is_pattern_fn(ast, h.holder) { " [pattern]" } else { "" };
            (format!("{}{suffix}", names.decl_key(h.holder)), h.kind)
        })
        .collect();
    HoldersSnap { holders, exact: r.exact, inexact_reason: r.inexact_reason, verdict: r.verdict }
}

fn parse_pinned<T: Send>(
    src: &str,
    compat: u8,
    keys: bool,
    allow_errors: bool,
    check: impl FnOnce(&FrontEnd<'_, '_>, &RequalSession<'_, '_>) -> T + Send,
) -> T {
    let full = format!("namespace wp5518_dummy {{}}\n{src}");
    let scratch = Scratch::new();
    let path = scratch.write("probe.cpp", &full);
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        TARGET.to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let mut opts = options();
    opts.written_ref_keys = keys;
    let report = run_front_end("kiln++", &args, opts, |fe| {
        let opening = ns(fe.ast, &["wp5518_dummy"]);
        let session = RequalSession::with_retained_openings(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &[opening],
            fe.ast.symbols().intern("acme"),
            &[],
        )
        .unwrap();
        super::assert_all_holders_agree_with_kind_in(
            fe.ast,
            &session,
            &format!("wp5518 parse_pinned compat {compat} keys {keys}"),
        );
        check(fe, &session)
    })
    .unwrap();
    if !allow_errors {
        assert_eq!(
            report.errors, 0,
            "compat {compat} keys {keys}: {:?}\n{full}",
            report.first_error
        );
    }
    report.value.expect("no translation unit")
}

fn find_macro_literal_containing(ast: &Ast, needle: &str) -> ExprId {
    let reachable = ast.reachable_exprs();
    let mut found = Vec::new();
    for (idx, &is_reach) in reachable.iter().enumerate().take(ast.exprs.len() + 1).skip(1) {
        if !is_reach {
            continue;
        }
        let lit = ExprId::new(u32::try_from(idx).unwrap());
        if ast.exprs.get(lit).kind() == ExprKind::StringLiteral
            && ast.string_token_locs(lit).any(|l| !l.is_file())
        {
            let (_, bytes) = ast.strings.get(ast.exprs.string_lit(lit));
            let text = String::from_utf8_lossy(bytes);
            if text.contains(needle) {
                found.push(lit);
            }
        }
    }
    assert_eq!(
        found.len(),
        1,
        "expected 1 reachable macro StringLiteral containing {needle:?}, got {found:?}"
    );
    found[0]
}

fn find_macro_literal_eq(ast: &Ast, exact_text: &str) -> ExprId {
    let reachable = ast.reachable_exprs();
    let mut found = Vec::new();
    for (idx, &is_reach) in reachable.iter().enumerate().take(ast.exprs.len() + 1).skip(1) {
        if !is_reach {
            continue;
        }
        let lit = ExprId::new(u32::try_from(idx).unwrap());
        if ast.exprs.get(lit).kind() == ExprKind::StringLiteral
            && ast.string_token_locs(lit).any(|l| !l.is_file())
        {
            let (_, bytes) = ast.strings.get(ast.exprs.string_lit(lit));
            let text = String::from_utf8_lossy(bytes);
            if text == exact_text {
                found.push(lit);
            }
        }
    }
    assert_eq!(
        found.len(),
        1,
        "expected 1 reachable macro StringLiteral equal to {exact_text:?}, got {found:?}"
    );
    found[0]
}

fn first_macro_loc(ast: &Ast, lit: ExprId) -> Loc {
    ast.string_token_locs(lit).find(|l| !l.is_file()).expect("macro token loc")
}

fn find_fn_decls(ast: &Ast, name: &str) -> Vec<DeclId> {
    let sym = ast.symbols().intern(name);
    let want = kiln_ast::names::DeclName::ident(sym);
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.function(d).is_some_and(|f| f.body.is_some())
                && ast.decls.get(d).name() == want
        })
        .collect()
}

fn is_pattern_fn(ast: &Ast, d: DeclId) -> bool {
    let mut cur = Some(d);
    while let Some(c) = cur {
        if ast.decls.function(c).is_some_and(|f| {
            matches!(
                f.templ.get(),
                Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
            )
        }) || ast.decls.get(c).kind() == DeclKind::ClassTemplatePartialSpecialization
            || ast.decls.record(c).is_some_and(|r| {
                matches!(
                    r.templ.get(),
                    Some((TemplLinkKind::Pattern | TemplLinkKind::PartialSpecialization, _))
                )
            })
        {
            return true;
        }
        cur = ast.decls.get(c).ctx();
    }
    false
}

fn assert_holders_eq(
    ast: &Ast,
    session: &RequalSession<'_, '_>,
    lit: ExprId,
    expected: &HoldersSnap,
    ctx: &str,
) {
    let by_id = stringized_literal_holders(session, lit);
    let by_loc = stringized_literal_holders_at(session, first_macro_loc(ast, lit));
    assert_eq!(by_id, by_loc, "{ctx}: holders_at must match holders for unique delivered loc");
    assert_eq!(holders_snap(ast, &by_id), *expected, "{ctx}");
}

/// Builds a PCH snapshot from `header_body`, restores it, parses `consumer`,
/// and returns the [`HoldersSnap`] for each exact-match literal needle.
#[allow(clippy::too_many_lines, reason = "full PCH build and snapshot restore pipeline")]
fn pch_restore_snaps(
    header_body: &str,
    consumer: &str,
    compat: u8,
    keys: bool,
    needles: &[&str],
) -> Vec<HoldersSnap> {
    let scratch = Scratch::new();
    let hdr_path = scratch.write("wp5518.h", header_body);
    let pch_path = scratch.0.join("wp5518.pch");
    let main_path = scratch.write("use.cpp", consumer);
    let mut pch_args = vec![
        "-std=c++20".to_owned(),
        TARGET.to_owned(),
        format!("-fclang-compat={compat}"),
        "-fkiln-written-refs".to_owned(),
        "-fkiln-decl-extents".to_owned(),
        "-fkiln-pch-snapshot".to_owned(),
    ];
    if keys {
        pch_args.push("-fkiln-written-ref-keys".to_owned());
    }
    pch_args.extend([
        "-x".to_owned(),
        "c++-header".to_owned(),
        hdr_path.to_str().unwrap().to_owned(),
        "-o".to_owned(),
        pch_path.to_str().unwrap().to_owned(),
    ]);
    let code = kiln_driver::run(
        &pch_args,
        Io {
            stdout: Box::new(std::io::sink()),
            stderr: SharedWriter::new(std::io::sink()),
            stdin: Box::new(std::io::empty()),
        },
    );
    assert_eq!(code, 0, "compat {compat} keys {keys} PCH build failed");

    let pch_bytes = std::fs::read(&pch_path).unwrap();
    let lay = kiln_driver::pch_fuzz::layout(&pch_bytes).expect("pch layout");
    let section = &pch_bytes[lay.snapshot().expect("snapshot section")];
    let roots_start =
        kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;
    let mut reader = kiln_snap::Reader::new(&section[roots_start..]);
    let sm: SourceManager = reader.get().expect("SourceManager");
    let interner: Arc<Interner> = reader.get().expect("Interner");
    let mut engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    engine.snap_restore(&mut reader).expect("DiagEngine");
    let mut pp_opts = PpOptions::new(Std::Cxx20);
    pp_opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, pp_opts);
    pp.snap_restore(&mut reader).expect("Preprocessor");
    let mut popts = ParseOptions {
        std: Std::Cxx20,
        written_refs: true,
        written_ref_keys: keys,
        decl_extents: true,
        ..ParseOptions::default()
    };
    popts.clang_compat = u32::from(compat);
    let target = Target::from_triple("aarch64-unknown-linux-gnu").expect("aarch64 target");
    let mut sema = kiln_parse::new_sema(
        Arc::clone(&interner),
        &engine,
        target.clone(),
        &popts,
        ConstexprLimits::default(),
    );
    sema.snap_restore(&mut reader).expect("Sema");
    sema.ast.written_refs.begin_ns_layout();
    let main_id =
        sm.add_virtual(&main_path.to_string_lossy(), consumer.to_owned()).expect("main file");
    pp.enter_next_main_file(main_id).expect("enter main file");
    pp.record_directive_sites();
    let (tu, pp) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
    assert_eq!(engine.error_count(), 0, "compat {compat} keys {keys}: PCH consumer errors");

    let opening = ns(&tu.ast, &["wp5518_consumer_ns"]);
    let session = RequalSession::with_retained_openings(
        &tu.ast,
        &sm,
        pp.record().expect("pp record"),
        &[opening],
        tu.ast.symbols().intern("acme"),
        &[],
    )
    .unwrap();
    super::assert_all_holders_agree_with_kind_in(
        &tu.ast,
        &session,
        &format!("wp5518 pch compat {compat} keys {keys}"),
    );
    needles
        .iter()
        .map(|&needle| {
            let lit = find_macro_literal_containing(&tu.ast, needle);
            let r = stringized_literal_holders(&session, lit);
            let r_loc = stringized_literal_holders_at(&session, first_macro_loc(&tu.ast, lit));
            assert_eq!(r, r_loc, "pch compat {compat} keys {keys} {needle}: holders_at mismatch");
            holders_snap(&tu.ast, &r)
        })
        .collect()
}

/// Direct-parse twin of [`pch_restore_snaps`] using `-include` of the same
/// header and consumer source.
fn direct_include_snaps(
    header_body: &str,
    consumer: &str,
    compat: u8,
    keys: bool,
    needles: &[&str],
) -> Vec<HoldersSnap> {
    let scratch = Scratch::new();
    let hdr_path = scratch.write("wp5518.h", header_body);
    let main_path = scratch.write("use.cpp", consumer);
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        TARGET.to_owned(),
        format!("-fclang-compat={compat}"),
        "-include".to_owned(),
        hdr_path.to_str().unwrap().to_owned(),
        main_path.to_str().unwrap().to_owned(),
    ];
    let mut opts = options();
    opts.written_ref_keys = keys;
    let rep = run_front_end("kiln++", &args, opts, |fe| {
        let opening = ns(fe.ast, &["wp5518_consumer_ns"]);
        let session = RequalSession::with_retained_openings(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &[opening],
            fe.ast.symbols().intern("acme"),
            &[],
        )
        .unwrap();
        super::assert_all_holders_agree_with_kind_in(
            fe.ast,
            &session,
            &format!("wp5518 direct compat {compat} keys {keys}"),
        );
        needles
            .iter()
            .map(|&needle| {
                let lit = find_macro_literal_containing(fe.ast, needle);
                let r = stringized_literal_holders(&session, lit);
                let r_loc = stringized_literal_holders_at(&session, first_macro_loc(fe.ast, lit));
                assert_eq!(
                    r, r_loc,
                    "direct compat {compat} keys {keys} {needle}: holders_at mismatch"
                );
                holders_snap(fe.ast, &r)
            })
            .collect::<Vec<_>>()
    })
    .unwrap();
    assert_eq!(rep.errors, 0, "direct compat {compat} keys {keys}: {:?}", rep.first_error);
    rep.value.unwrap()
}

#[test]
fn repro_and_length_observed_twin_across_compat_and_keys() {
    let src = r#"
namespace lib { struct S { const char *p; S(const char *q) : p(q) {} }; }
int rep(const char *, int x) { return x; }
template <unsigned long N> int rep_arr(const char (&)[N], int x) { return int(N) + x; }
#define ONE(x) rep(#x, x)
#define TWIN(x) rep_arr(#x, x)
template <class HE> int hw(lib::S s) { return s.p[0]; }
template <class T> struct P { int run() { return ONE(hw<T>(lib::S("123"))); } };
template <class T> struct PTwin { int run_twin() { return TWIN(hw<T>(lib::S("456"))); } };
int use() { return P<int>().run() + PTwin<int>().run_twin(); }
"#;
    let exp_repro = snap(
        &[
            ("P::run() [pattern]", StringizedKind::Deferred),
            ("P<int>::run()", StringizedKind::Decays),
        ],
        true,
        None,
        StringizedKind::Deferred,
    );
    let exp_twin = snap(
        &[
            ("PTwin::run_twin() [pattern]", StringizedKind::Deferred),
            ("PTwin<int>::run_twin()", StringizedKind::LengthObserved),
        ],
        true,
        None,
        StringizedKind::LengthObserved,
    );
    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            parse_pinned(src, compat, keys, false, |fe, session| {
                let ctx = format!("compat {compat} keys {keys}");
                let lit = find_macro_literal_containing(fe.ast, "hw<T>(lib::S(\"123\"))");
                assert_holders_eq(fe.ast, session, lit, &exp_repro, &format!("{ctx} repro"));

                // Existing queries unchanged.
                let runs = find_fn_decls(fe.ast, "run");
                let pat = *runs.iter().find(|&&d| is_pattern_fn(fe.ast, d)).unwrap();
                let inst = *runs.iter().find(|&&d| !is_pattern_fn(fe.ast, d)).unwrap();
                assert_eq!(
                    stringized_literal_kind(session, first_macro_loc(fe.ast, lit)),
                    StringizedKind::Unknown
                );
                assert_eq!(stringized_literal_kind_in(session, pat, lit), StringizedKind::Deferred);
                assert_eq!(stringized_literal_kind_in(session, inst, lit), StringizedKind::Decays);

                let lit_twin = find_macro_literal_containing(fe.ast, "hw<T>(lib::S(\"456\"))");
                assert_holders_eq(fe.ast, session, lit_twin, &exp_twin, &format!("{ctx} twin"));
            });
        }
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "pins exact holder lists for all ordinary and template shapes"
)]
#[test]
fn ordinary_uninstantiated_explicit_spec_and_multi_instantiations() {
    let src = r"
int rep(const char *, int x) { return x; }
int rep_ovl(const char *, int x) { return x; }
template <unsigned long N> int rep_ovl(const char (&)[N], long x) { return int(N) + int(x); }
int rep_mix(const char *, int x) { return x; }
template <class U> int rep_mix(const char *, U x) { return int(x); }
#define ONE(x) rep(#x, x)
#define OVL(x) rep_ovl(#x, x)
#define MIX(x) rep_mix(#x, x)

// Ordinary function: single holder, Decays.
int ord_fn(int ord_v) { return ONE(ord_v); }

// Uninstantiated pattern: [pattern Deferred], exact, Deferred.
template <class T> int uninst_fn(T uninst_v) { return ONE(uninst_v); }

// Two instantiations with different answers: overloaded rep_ovl gives Unknown + LengthObserved -> LengthObserved.
template <class T> int two_obs(T obs_v) { return OVL(obs_v); }

// Two instantiations with Unknown (overloaded rep_mix) -> Unknown.
template <class T> int two_unk(T unk_v) { return MIX(unk_v); }

// Explicit specialization has its own literal (not primary's).
template <class T> int with_expl(T expl_prim_v) { return ONE(expl_prim_v); }
template <> int with_expl<double>(double expl_spec_v) { return ONE(expl_spec_v); }

// Class template member instantiated for two args + member function template.
template <class T> struct Box {
    int mem(T box_mem_v) { return ONE(box_mem_v); }
    template <class U> int mfn(T box_mfn_a, U box_mfn_b) { return ONE(box_mfn_a + box_mfn_b); }
};

int driver() {
    Box<int> bi;
    Box<long> bl;
    return ord_fn(1)
        + two_obs(1) + two_obs(1L)
        + two_unk(1) + two_unk(1.0)
        + with_expl(1) + with_expl(1.0)
        + bi.mem(1) + bl.mem(2L)
        + bi.mfn(1, 2) + bi.mfn(1, 2L);
}
";
    let cases = [
        (
            "ord_v",
            snap(&[("ord_fn(int)", StringizedKind::Decays)], true, None, StringizedKind::Decays),
        ),
        (
            "uninst_v",
            snap(
                &[("uninst_fn(type-parameter-0-0) [pattern]", StringizedKind::Deferred)],
                true,
                None,
                StringizedKind::Deferred,
            ),
        ),
        (
            "obs_v",
            snap(
                &[
                    ("two_obs(type-parameter-0-0) [pattern]", StringizedKind::Deferred),
                    ("two_obs<int>(int)", StringizedKind::Unknown),
                    ("two_obs<long>(long)", StringizedKind::LengthObserved),
                ],
                true,
                None,
                StringizedKind::LengthObserved,
            ),
        ),
        (
            "unk_v",
            snap(
                &[
                    ("two_unk(type-parameter-0-0) [pattern]", StringizedKind::Deferred),
                    ("two_unk<int>(int)", StringizedKind::Unknown),
                    ("two_unk<double>(double)", StringizedKind::Unknown),
                ],
                true,
                None,
                StringizedKind::Unknown,
            ),
        ),
        (
            "expl_prim_v",
            snap(
                &[
                    ("with_expl(type-parameter-0-0) [pattern]", StringizedKind::Deferred),
                    ("with_expl<int>(int)", StringizedKind::Decays),
                ],
                true,
                None,
                StringizedKind::Deferred,
            ),
        ),
        (
            "expl_spec_v",
            snap(
                &[("with_expl<double>(double)", StringizedKind::Decays)],
                true,
                None,
                StringizedKind::Decays,
            ),
        ),
        (
            "box_mem_v",
            snap(
                &[
                    ("Box::mem(type-parameter-0-0) [pattern]", StringizedKind::Deferred),
                    ("Box<int>::mem(int)", StringizedKind::Decays),
                    ("Box<long>::mem(long)", StringizedKind::Decays),
                ],
                true,
                None,
                StringizedKind::Deferred,
            ),
        ),
        // Member function template inside a class template has 3 holders with bodies:
        // Box::mfn (pattern), Box<int>::mfn<int>, and Box<int>::mfn<long>
        // (Box<int>::mfn is a bodyless member-template redeclaration).
        (
            "box_mfn_a",
            snap(
                &[
                    (
                        "Box::mfn(type-parameter-0-0, type-parameter-1-0) [pattern]",
                        StringizedKind::Deferred,
                    ),
                    ("Box<int>::mfn<int>(int, int)", StringizedKind::Decays),
                    ("Box<int>::mfn<long>(int, long)", StringizedKind::Decays),
                ],
                true,
                None,
                StringizedKind::Deferred,
            ),
        ),
    ];
    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            parse_pinned(src, compat, keys, false, |fe, session| {
                let lit_prim = find_macro_literal_containing(fe.ast, "expl_prim_v");
                let lit_spec = find_macro_literal_containing(fe.ast, "expl_spec_v");
                assert_ne!(lit_prim, lit_spec);
                for (needle, expected) in &cases {
                    let lit = find_macro_literal_containing(fe.ast, needle);
                    assert_holders_eq(
                        fe.ast,
                        session,
                        lit,
                        expected,
                        &format!("compat {compat} keys {keys} {needle}"),
                    );
                }
            });
        }
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "pins exact holder lists for generic, template, and nested lambdas across compat x keys"
)]
#[test]
fn generic_and_nested_lambdas_list_only_direct_call_operators() {
    let src = r"
int rep(const char *, int x) { return x; }
template <unsigned long N> int rep_arr(const char (&)[N], int x) { return int(N) + x; }
#define ONE(x) rep(#x, x)
#define ARR(x) rep_arr(#x, x)

// Generic lambda in an ordinary function (argument -> Unknown today; array -> LengthObserved).
int ord_with_glam() {
    auto g = [](auto glam_ord_x) { return ONE(glam_ord_x); };
    auto g2 = [](auto glam_arr_x) { return ARR(glam_arr_x); };
    return g(1) + g2(1);
}

// Generic lambda in a template.
template <class T> int tmpl_with_glam(T a) {
    auto g = [a](auto glam_tmpl_x) { return ONE(a + glam_tmpl_x); };
    return g(1);
}

// Nested generic lambda: only innermost lambda call-op pattern + specializations are listed.
int nested_glam() {
    auto outer = [](auto x) {
        auto inner = [x](auto nested_inner_y) { return ARR(x + nested_inner_y); };
        return inner(2);
    };
    return outer(1);
}

int run_lambdas() {
    return ord_with_glam() + tmpl_with_glam(1) + nested_glam();
}
";
    let cases = [
        (
            "glam_ord_x",
            snap(
                &[
                    (
                        "ord_with_glam()::(lambda)::operator()(type-parameter-0-0) const [pattern]",
                        StringizedKind::Deferred,
                    ),
                    (
                        "ord_with_glam()::(lambda)::operator()<int>(int) const",
                        StringizedKind::Unknown,
                    ),
                ],
                true,
                None,
                StringizedKind::Unknown,
            ),
        ),
        (
            "glam_arr_x",
            snap(
                &[
                    (
                        "ord_with_glam()::(lambda)::operator()(type-parameter-0-0) const [pattern]",
                        StringizedKind::Deferred,
                    ),
                    (
                        "ord_with_glam()::(lambda)::operator()<int>(int) const",
                        StringizedKind::LengthObserved,
                    ),
                ],
                true,
                None,
                StringizedKind::LengthObserved,
            ),
        ),
        (
            "glam_tmpl_x",
            snap(
                &[
                    (
                        "tmpl_with_glam(type-parameter-0-0)::(lambda)::operator()(type-parameter-1-0) const [pattern]",
                        StringizedKind::Deferred,
                    ),
                    (
                        "tmpl_with_glam<int>(int)::(lambda)::operator()(type-parameter-0-0) const [pattern]",
                        StringizedKind::Deferred,
                    ),
                    (
                        "tmpl_with_glam<int>(int)::(lambda)::operator()<int>(int) const",
                        StringizedKind::Unknown,
                    ),
                ],
                true,
                None,
                StringizedKind::Unknown,
            ),
        ),
        (
            "nested_inner_y",
            snap(
                &[
                    (
                        "nested_glam()::(lambda)::operator()(type-parameter-0-0) const::(lambda)::operator()(type-parameter-1-0) const [pattern]",
                        StringizedKind::Deferred,
                    ),
                    (
                        "nested_glam()::(lambda)::operator()<int>(int) const::(lambda)::operator()(type-parameter-0-0) const [pattern]",
                        StringizedKind::Deferred,
                    ),
                    (
                        "nested_glam()::(lambda)::operator()<int>(int) const::(lambda)::operator()<int>(int) const",
                        StringizedKind::LengthObserved,
                    ),
                ],
                true,
                None,
                StringizedKind::LengthObserved,
            ),
        ),
    ];
    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            parse_pinned(src, compat, keys, false, |fe, session| {
                for (needle, expected) in &cases {
                    let lit = find_macro_literal_containing(fe.ast, needle);
                    assert_holders_eq(
                        fe.ast,
                        session,
                        lit,
                        expected,
                        &format!("compat {compat} keys {keys} {needle}"),
                    );
                }
            });
        }
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "covers all inexact causes and invalid inputs across compat x keys"
)]
#[test]
fn inexact_causes_non_body_disallowed_and_invalid_inputs() {
    let src = r#"
int rep(const char *, int x) { return x; }
template <unsigned long N> int rep_arr(const char (&)[N], int x) { return int(N) + x; }
#define S(x) #x
#define ONE(x) rep(#x, x)
#define ARR(x) rep_arr(#x, x)

// 1. Plain file-spelled literal (not macro-delivered).
int plain_lit_fn() { return rep("plain_file_literal", 1); }

// 2. NonBodyOccurrence shapes:
const char *ns_var_init = S(nb_ns_var);
struct HasStaticAndNsdmi {
    static inline const char *sm = S(nb_static_mem);
    const char *nsdmi = S(nb_nsdmi);
    const char *mi;
    HasStaticAndNsdmi() : mi(S(nb_ctor_init)) {}
};
void def_arg_fn(const char *p = S(nb_def_arg)) { (void)p; }
void use_def_arg() { def_arg_fn(); }
void noex_fn() noexcept(sizeof(S(nb_noexcept)) > 0) {}
struct ExplCtor { explicit(sizeof(S(nb_explicit)) > 0) ExplCtor(int) {} };
template <class T> requires (sizeof(S(nb_req_clause)) > 0) int req_fn(T x) { return x; }
int use_req_fn() { return req_fn(1); }
template <unsigned long N> struct Sz { static constexpr unsigned long v = N; };
int use_targ() { return int(Sz<sizeof(S(nb_targ))>::v); }
static_assert(sizeof(S(nb_static_assert)) > 0, "ok");
[[deprecated(S(nb_attr))]] void dep_fn() {}
int use_arr_bound() { int a[sizeof(S(nb_arr_bound))]; return int(sizeof(a)); }
bool use_in_body_noex(int nb_body_noex) { return noexcept(ONE(nb_body_noex)); }
bool use_in_body_req(int nb_body_req) { return requires { ONE(nb_body_req); }; }
int use_static_local() { static const char *p = S(nb_static_local); return p[0]; }

// 3. DisallowedHolder shapes:
constexpr int ce_fn(int ce_v) { return sizeof(S(dh_constexpr)) + ce_v; }
consteval int cv_fn(int cv_v) { return sizeof(S(dh_consteval)) + cv_v; }
int local_cls_fn(int dh_local_cls) {
    struct Local { int m(int dh_local_cls) { return ONE(dh_local_cls); } };
    return Local().m(dh_local_cls);
}
constexpr auto ce_lam = [] { return sizeof(S(dh_ce_lam)); };
struct StaticLamHolder {
    static inline auto lam = [](int dh_static_lam) { return ONE(dh_static_lam); };
};
template <class T> concept ReqLam = requires { [](int dh_req_lam) { return ONE(dh_req_lam); }; };
static_assert(ReqLam<int>);

// 4. Lower-bound preservation with mixed admitted + disallowed (immediate-escalated) holders:
struct OkTag { int v; static int call(int x) { return x; } };
struct CeTag { int v; static consteval int call(int x) { return x; } };
auto esc_unk_lam = [](auto esc_unk_x) {
    if (false) return decltype(esc_unk_x)::call(esc_unk_x.v);
    return ONE(esc_unk_x.v);
};
auto esc_obs_lam = [](auto esc_obs_x) {
    if (false) return decltype(esc_obs_x)::call(esc_obs_x.v);
    return ARR(esc_obs_x.v);
};
int call_esc_ok(OkTag o) { return esc_unk_lam(o) + esc_obs_lam(o); }
consteval int call_esc_ce(CeTag c) { return esc_unk_lam(c) + esc_obs_lam(c); }
"#;
    let exp_invalid = snap(
        &[],
        false,
        Some(HoldersInexactReason::InvalidOrNonStringLiteral),
        StringizedKind::Unknown,
    );
    let exp_non_body =
        snap(&[], false, Some(HoldersInexactReason::NonBodyOccurrence), StringizedKind::Unknown);
    let exp_disallowed =
        snap(&[], false, Some(HoldersInexactReason::DisallowedHolder), StringizedKind::Unknown);
    let exp_esc_unk = snap(
        &[
            ("(lambda)::operator()(type-parameter-0-0) const [pattern]", StringizedKind::Deferred),
            ("(lambda)::operator()<OkTag>(OkTag) const", StringizedKind::Unknown),
        ],
        false,
        Some(HoldersInexactReason::DisallowedHolder),
        StringizedKind::Unknown,
    );
    let exp_esc_obs = snap(
        &[
            ("(lambda)::operator()(type-parameter-0-0) const [pattern]", StringizedKind::Deferred),
            ("(lambda)::operator()<OkTag>(OkTag) const", StringizedKind::LengthObserved),
        ],
        false,
        Some(HoldersInexactReason::DisallowedHolder),
        StringizedKind::LengthObserved,
    );

    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            parse_pinned(src, compat, keys, false, |fe, session| {
                let ctx = format!("compat {compat} keys {keys}");
                let oob = ExprId::new(u32::try_from(fe.ast.exprs.len() + 100).unwrap());
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, oob)),
                    exp_invalid,
                    "{ctx} oob"
                );

                let non_str = (1..=fe.ast.exprs.len())
                    .map(|i| ExprId::new(u32::try_from(i).unwrap()))
                    .find(|&e| fe.ast.exprs.get(e).kind() != ExprKind::StringLiteral)
                    .unwrap();
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, non_str)),
                    exp_invalid,
                    "{ctx} non_str"
                );

                let plain_lit = (1..=fe.ast.exprs.len())
                    .map(|i| ExprId::new(u32::try_from(i).unwrap()))
                    .find(|&e| {
                        fe.ast.exprs.get(e).kind() == ExprKind::StringLiteral
                            && String::from_utf8_lossy(
                                fe.ast.strings.get(fe.ast.exprs.string_lit(e)).1,
                            )
                            .contains("plain_file_literal")
                    })
                    .unwrap();
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, plain_lit)),
                    exp_invalid,
                    "{ctx} plain_lit"
                );
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders_at(session, Loc::INVALID)),
                    exp_invalid,
                    "{ctx} Loc::INVALID"
                );
                assert_eq!(
                    holders_snap(
                        fe.ast,
                        &stringized_literal_holders_at(session, fe.ast.exprs.get(plain_lit).loc()),
                    ),
                    exp_invalid,
                    "{ctx} file loc"
                );

                for needle in [
                    "nb_ns_var",
                    "nb_static_mem",
                    "nb_nsdmi",
                    "nb_ctor_init",
                    "nb_def_arg",
                    "nb_noexcept",
                    "nb_explicit",
                    "nb_req_clause",
                    "nb_targ",
                    "nb_static_assert",
                    "nb_attr",
                    "nb_arr_bound",
                    "nb_body_noex",
                    "nb_body_req",
                    "nb_static_local",
                ] {
                    let lit = find_macro_literal_containing(fe.ast, needle);
                    assert_holders_eq(
                        fe.ast,
                        session,
                        lit,
                        &exp_non_body,
                        &format!("{ctx} {needle}"),
                    );
                }

                for needle in [
                    "dh_constexpr",
                    "dh_consteval",
                    "dh_local_cls",
                    "dh_ce_lam",
                    "dh_static_lam",
                    "dh_req_lam",
                ] {
                    let lit = find_macro_literal_containing(fe.ast, needle);
                    assert_holders_eq(
                        fe.ast,
                        session,
                        lit,
                        &exp_disallowed,
                        &format!("{ctx} {needle}"),
                    );
                }

                let lit_esc_unk = find_macro_literal_containing(fe.ast, "esc_unk_x");
                assert_holders_eq(
                    fe.ast,
                    session,
                    lit_esc_unk,
                    &exp_esc_unk,
                    &format!("{ctx} esc_unk"),
                );
                let lit_esc_obs = find_macro_literal_containing(fe.ast, "esc_obs_x");
                assert_holders_eq(
                    fe.ast,
                    session,
                    lit_esc_obs,
                    &exp_esc_obs,
                    &format!("{ctx} esc_obs"),
                );
            });
        }
    }

    // Invalid function holder -> DisallowedHolder (error-recovery unit); a
    // body-only type error inside a template specialization does not mark the
    // specialization declaration INVALID, so all three holders stay listed.
    let bad_src = r"
int rep(const char *, int x) { return x; }
template <unsigned long N> int rep_arr(const char (&)[N], int x) { return int(N) + x; }
#define ONE(x) rep(#x, x)
#define ARR(x) rep_arr(#x, x)
int invalid_fn(UnknownType u, int dh_invalid_fn) { (void)u; return ONE(dh_invalid_fn); }
struct NoInt {};
template <class T> int mix_ok_and_bad(T mix_v) { int mix_k1 = mix_v; return ONE(mix_k1); }
template <class T> int mix_obs_and_bad(T mix_obs_v) { int mix_k2 = mix_obs_v; return ARR(mix_k2); }
int call_mix() { return mix_ok_and_bad(1) + mix_ok_and_bad(NoInt{}) + mix_obs_and_bad(1) + mix_obs_and_bad(NoInt{}); }
";
    let exp_mix_k1 = snap(
        &[
            ("mix_ok_and_bad(type-parameter-0-0) [pattern]", StringizedKind::Decays),
            ("mix_ok_and_bad<int>(int)", StringizedKind::Decays),
            ("mix_ok_and_bad<NoInt>(NoInt)", StringizedKind::Decays),
        ],
        true,
        None,
        StringizedKind::Decays,
    );
    let exp_mix_k2 = snap(
        &[
            ("mix_obs_and_bad(type-parameter-0-0) [pattern]", StringizedKind::LengthObserved),
            ("mix_obs_and_bad<int>(int)", StringizedKind::LengthObserved),
            ("mix_obs_and_bad<NoInt>(NoInt)", StringizedKind::LengthObserved),
        ],
        true,
        None,
        StringizedKind::LengthObserved,
    );
    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            parse_pinned(bad_src, compat, keys, true, |fe, session| {
                let ctx = format!("bad compat {compat} keys {keys}");
                let lit = find_macro_literal_containing(fe.ast, "dh_invalid_fn");
                assert_holders_eq(
                    fe.ast,
                    session,
                    lit,
                    &exp_disallowed,
                    &format!("{ctx} invalid_fn"),
                );

                let lit_mix = find_macro_literal_containing(fe.ast, "mix_k1");
                assert_holders_eq(fe.ast, session, lit_mix, &exp_mix_k1, &format!("{ctx} mix_k1"));

                let lit_obs = find_macro_literal_containing(fe.ast, "mix_k2");
                assert_holders_eq(fe.ast, session, lit_obs, &exp_mix_k2, &format!("{ctx} mix_k2"));
            });
        }
    }
}

#[test]
fn tentative_parse_ambiguities_stay_exact() {
    let src1 = r"
struct Wrap { int v; Wrap(int x) : v(x) {} };
int rep(const char *, int x) { return x; }
#define ONE(x) rep(#x, x)
int ambig_decl_expr(int tent_decl_expr, int tent_if_body, int tent_for_body) {
    Wrap(ONE(tent_decl_expr));
    if (int a = 0; a == 0) {
        ONE(tent_if_body);
    }
    for (int i = 0; i < 1; ++i) {
        ONE(tent_for_body);
    }
    return tent_decl_expr;
}
";
    let src2 = r"
int rep(const char *, int x) { return x; }
#define ONE(x) rep(#x, x)
template <int N> int cmp_fn(int x) { return N + x; }
int ambig_template_lt(int x, int tent_tmpl_lt, int tent_cond_lt) {
    return cmp_fn<1>(ONE(tent_tmpl_lt)) + (x < 2 ? ONE(tent_cond_lt) : 0);
}
";
    let exp1 = snap(
        &[("ambig_decl_expr(int, int, int)", StringizedKind::Decays)],
        true,
        None,
        StringizedKind::Decays,
    );
    let exp2 = snap(
        &[("ambig_template_lt(int, int, int)", StringizedKind::Decays)],
        true,
        None,
        StringizedKind::Decays,
    );
    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            parse_pinned(src1, compat, keys, false, |fe, session| {
                for needle in ["tent_decl_expr", "tent_if_body", "tent_for_body"] {
                    let lit = find_macro_literal_containing(fe.ast, needle);
                    assert_holders_eq(
                        fe.ast,
                        session,
                        lit,
                        &exp1,
                        &format!("compat {compat} keys {keys} {needle}"),
                    );
                }
            });
            parse_pinned(src2, compat, keys, false, |fe, session| {
                for needle in ["tent_tmpl_lt", "tent_cond_lt"] {
                    let lit = find_macro_literal_containing(fe.ast, needle);
                    assert_holders_eq(
                        fe.ast,
                        session,
                        lit,
                        &exp2,
                        &format!("compat {compat} keys {keys} {needle}"),
                    );
                }
            });
        }
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "tests PCH snapshot, named module BMI, and header unit BMI across compat x keys"
)]
#[test]
fn pch_snapshot_is_exact_and_bmi_module_and_header_unit_are_imported_unit() {
    let header_body = r#"
namespace wp5518_dummy {}
namespace lib { struct S { const char *p; S(const char *q) : p(q) {} }; }
int rep_dep(const char *, int x) { return x; }
template<unsigned long N> int rep_twin(const char (&)[N], int x) { return int(N) + x; }
#define ONE(x) rep_dep(#x, x)
#define TWIN(x) rep_twin(#x, x)
template<class HE> int hw(lib::S s) { return s.p[0]; }
template<class T> struct PDep { int run_dep() { return ONE(hw<T>(lib::S("pch_123"))); } };
template<class T> struct PTwin { int run_twin(T twin_arg) { return TWIN(twin_arg); } };
"#;
    let pch_consumer = r"
namespace wp5518_consumer_ns {}
int use_pch() {
    return PDep<int>().run_dep() + PTwin<int>().run_twin(1);
}
";
    let mod_src = "export module wp5518_mod;\n\
         namespace wp5518_iface_ns {}\n\
         export namespace wp5518_dummy {}\n\
         export namespace lib { struct S { const char *p; S(const char *q) : p(q) {} }; }\n\
         export int rep_dep(const char *, int x) { return x; }\n\
         export template<unsigned long N> int rep_twin(const char (&)[N], int x) { return int(N) + x; }\n\
         #define ONE(x) rep_dep(#x, x)\n\
         #define TWIN(x) rep_twin(#x, x)\n\
         export template<class HE> int hw(lib::S s) { return s.p[0]; }\n\
         export template<class T> struct PDep { int run_dep() { return ONE(hw<T>(lib::S(\"mod_123\"))); } };\n\
         export template<class T> struct PTwin { int run_twin(T mod_twin_arg) { return TWIN(mod_twin_arg); } };\n";
    let mod_consumer = r"
import wp5518_mod;
namespace wp5518_consumer_ns {}
#define LOCAL_ONE(x) rep_dep(#x, x)
int consumer_own(int local_arg) { return LOCAL_ONE(local_arg); }
int use_mod() {
    return PDep<int>().run_dep() + PTwin<int>().run_twin(1) + consumer_own(2);
}
";
    let hu_hdr_src = r"
namespace wp5518_dummy {}
int rep_hu(const char *, int x);
#define HU_ONE(x) rep_hu(#x, x)
template <class T> int hu_fn(T hu_arg) { return HU_ONE(hu_arg); }
";
    let hu_use_src = r#"
import "wp5518_hu.h";
namespace wp5518_hu_consumer_ns {}
int run_hu() { return hu_fn(1); }
"#;

    let exp_pch_dep = snap(
        &[
            ("PDep::run_dep() [pattern]", StringizedKind::Deferred),
            ("PDep<int>::run_dep()", StringizedKind::Decays),
        ],
        true,
        None,
        StringizedKind::Deferred,
    );
    let exp_pch_twin = snap(
        &[
            ("PTwin::run_twin(type-parameter-0-0) [pattern]", StringizedKind::Deferred),
            ("PTwin<int>::run_twin(int)", StringizedKind::LengthObserved),
        ],
        true,
        None,
        StringizedKind::LengthObserved,
    );
    let exp_mod_iface = snap(
        &[("PDep::run_dep() [pattern]", StringizedKind::Deferred)],
        true,
        None,
        StringizedKind::Deferred,
    );
    let exp_mod_dep = snap(
        &[
            ("PDep::run_dep() [pattern]", StringizedKind::Deferred),
            ("PDep<int>::run_dep()", StringizedKind::Decays),
        ],
        false,
        Some(HoldersInexactReason::ImportedUnit),
        StringizedKind::Unknown,
    );
    let exp_mod_twin = snap(
        &[
            ("PTwin::run_twin(type-parameter-0-0) [pattern]", StringizedKind::Deferred),
            ("PTwin<int>::run_twin(int)", StringizedKind::LengthObserved),
        ],
        false,
        Some(HoldersInexactReason::ImportedUnit),
        StringizedKind::LengthObserved,
    );
    let exp_mod_local =
        snap(&[("consumer_own(int)", StringizedKind::Decays)], true, None, StringizedKind::Decays);
    let exp_hu = snap(
        &[
            ("hu_fn(type-parameter-0-0) [pattern]", StringizedKind::Deferred),
            ("hu_fn<int>(int)", StringizedKind::Decays),
        ],
        false,
        Some(HoldersInexactReason::ImportedUnit),
        StringizedKind::Unknown,
    );

    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            let ctx = format!("compat {compat} keys {keys}");

            // 1. PCH snapshot restore matches direct `-include` parse identically.
            let needles = ["hw<T>(lib::S(\"pch_123\"))", "twin_arg"];
            let direct = direct_include_snaps(header_body, pch_consumer, compat, keys, &needles);
            let restored = pch_restore_snaps(header_body, pch_consumer, compat, keys, &needles);
            assert_eq!(restored, direct, "{ctx}: PCH restore must match direct parse");
            assert_eq!(restored[0], exp_pch_dep, "{ctx} pch dep");
            assert_eq!(restored[1], exp_pch_twin, "{ctx} pch twin");

            // 2. Named C++20 module interface (exact) + BMI consumer (ImportedUnit).
            let scratch = Scratch::new();
            let cppm = scratch.write("wp5518_mod.cppm", mod_src);
            let pcm = scratch.0.join("wp5518_mod.pcm");
            let use_cpp = scratch.write("use_mod.cpp", mod_consumer);

            let iface_args = [
                "-std=c++20".to_owned(),
                "-fsyntax-only".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                "-x".to_owned(),
                "c++-module".to_owned(),
                cppm.to_str().unwrap().to_owned(),
            ];
            let mut opts = options();
            opts.written_ref_keys = keys;
            let irep = run_front_end("kiln++", &iface_args, opts.clone(), |fe| {
                let opening = ns(fe.ast, &["wp5518_iface_ns"]);
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();
                super::assert_all_holders_agree_with_kind_in(
                    fe.ast,
                    &session,
                    &format!("wp5518 {ctx} iface"),
                );
                let lit_dep = find_macro_literal_containing(fe.ast, "hw<T>(lib::S(\"mod_123\"))");
                assert_holders_eq(
                    fe.ast,
                    &session,
                    lit_dep,
                    &exp_mod_iface,
                    &format!("{ctx} iface"),
                );
            })
            .unwrap();
            assert_eq!(irep.errors, 0, "{ctx} iface errors: {:?}", irep.first_error);

            let build_args = vec![
                "-std=c++20".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                "-fkiln-bmi-image".to_owned(),
                "--precompile".to_owned(),
                "-x".to_owned(),
                "c++-module".to_owned(),
                cppm.to_str().unwrap().to_owned(),
                "-o".to_owned(),
                pcm.to_str().unwrap().to_owned(),
            ];
            let code = kiln_driver::run(
                &build_args,
                Io {
                    stdout: Box::new(std::io::sink()),
                    stderr: SharedWriter::new(std::io::sink()),
                    stdin: Box::new(std::io::empty()),
                },
            );
            assert_eq!(code, 0, "{ctx} BMI build failed");

            let use_args = [
                "-std=c++20".to_owned(),
                "-fsyntax-only".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                format!("-fmodule-file=wp5518_mod={}", pcm.display()),
                use_cpp.to_str().unwrap().to_owned(),
            ];
            let crep = run_front_end("kiln++", &use_args, opts.clone(), |fe| {
                let opening = ns(fe.ast, &["wp5518_consumer_ns"]);
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();
                super::assert_all_holders_agree_with_kind_in(
                    fe.ast,
                    &session,
                    &format!("wp5518 {ctx} mod consumer"),
                );
                let lit_dep = find_macro_literal_containing(fe.ast, "hw<T>(lib::S(\"mod_123\"))");
                assert_holders_eq(
                    fe.ast,
                    &session,
                    lit_dep,
                    &exp_mod_dep,
                    &format!("{ctx} mod dep"),
                );
                let lit_twin = find_macro_literal_containing(fe.ast, "mod_twin_arg");
                assert_holders_eq(
                    fe.ast,
                    &session,
                    lit_twin,
                    &exp_mod_twin,
                    &format!("{ctx} mod twin"),
                );
                let lit_local = find_macro_literal_containing(fe.ast, "local_arg");
                assert_holders_eq(
                    fe.ast,
                    &session,
                    lit_local,
                    &exp_mod_local,
                    &format!("{ctx} mod local"),
                );
            })
            .unwrap();
            assert_eq!(crep.errors, 0, "{ctx} consumer errors: {:?}", crep.first_error);

            // 3. Header unit BMI: also marked ImportedUnit across compat x keys.
            let hu_scratch = Scratch::new();
            let hu_hdr = hu_scratch.write("wp5518_hu.h", hu_hdr_src);
            let hu_pcm = hu_scratch.0.join("wp5518_hu.pcm");
            let hu_use = hu_scratch.write("use_hu.cpp", hu_use_src);
            let hu_build_args = vec![
                "-std=c++20".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                "-fkiln-bmi-image".to_owned(),
                "-fmodule-header".to_owned(),
                hu_hdr.to_str().unwrap().to_owned(),
                "-o".to_owned(),
                hu_pcm.to_str().unwrap().to_owned(),
            ];
            let code = kiln_driver::run(
                &hu_build_args,
                Io {
                    stdout: Box::new(std::io::sink()),
                    stderr: SharedWriter::new(std::io::sink()),
                    stdin: Box::new(std::io::empty()),
                },
            );
            assert_eq!(code, 0, "{ctx} header unit BMI build failed");

            let hu_use_args = [
                "-std=c++20".to_owned(),
                "-fsyntax-only".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                format!("-I{}", hu_scratch.0.display()),
                format!("-fmodule-file={}", hu_pcm.display()),
                hu_use.to_str().unwrap().to_owned(),
            ];
            let rep = run_front_end("kiln++", &hu_use_args, opts, |fe| {
                let opening = ns(fe.ast, &["wp5518_hu_consumer_ns"]);
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();
                super::assert_all_holders_agree_with_kind_in(
                    fe.ast,
                    &session,
                    &format!("wp5518 {ctx} hu consumer"),
                );
                let lit = find_macro_literal_containing(fe.ast, "hu_arg");
                assert_holders_eq(fe.ast, &session, lit, &exp_hu, &format!("{ctx} hu"));
            })
            .unwrap();
            assert_eq!(rep.errors, 0, "{ctx} header unit errors: {:?}", rep.first_error);
        }
    }
}

/// Pins fail-closed `NonBodyOccurrence` when a literal has BOTH a listed holder
/// and a Phase-2 non-body occurrence (lambda init-capture in an ordinary
/// function, a function template pattern + specialization, and a generic
/// lambda), plus literals in local array bounds, `decltype`, `sizeof`
/// (expression vs type operand), and `noexcept` inside a function body.
#[allow(
    clippy::too_many_lines,
    reason = "pins holder + non-body capture initializers and unevaluated operand shapes across compat x keys"
)]
#[test]
fn holder_with_non_body_occurrence_and_unevaluated_operands() {
    let src = r#"
int rep(const char *, int x) { return x; }
#define S(x) #x

// Init-capture holds the literal in both the enclosing function body (Phase 1)
// and the closure field initializer (Phase 2) -> non-empty holders AND exact == false.
int f15() { auto l = [p = S(v15)] { return p[0]; }; return l(); }
template <class T> int tf15(T) { auto l = [p = S(tv15)] { return p[0]; }; return l(); }
int gl15() { auto l = [p = S(glv15)](auto x) { return p[0] + int(x); }; return l(1); }

// Non-body type/unevaluated operands inside a function body:
// - local array bound, decltype, sizeof(type), noexcept -> NonBodyOccurrence (fail-closed Unknown)
// - direct sizeof(expr) -> exact LengthObserved (fail-closed: length is observed)
int f_arr_b() { int a[sizeof(S(v_arr_b))]; return int(sizeof(a)); }
int f_decltype() { decltype(S(v_decltype)) p = "1234567890"; return p[0]; }
int f_sizeof() { return int(sizeof(S(v_sizeof))); }
int f_sizeof_ty() { return int(sizeof(char[sizeof(S(v_sizeof_ty))])); }
bool f_noexcept(int v_noex) { return noexcept(rep(S(v_noex), v_noex)); }

int driver() {
    return f15() + tf15(1) + gl15() + f_arr_b() + f_decltype()
        + f_sizeof() + f_sizeof_ty() + int(f_noexcept(1));
}
"#;
    let cases = [
        (
            "v15",
            snap(
                &[("f15()", StringizedKind::Unknown)],
                false,
                Some(HoldersInexactReason::NonBodyOccurrence),
                StringizedKind::Unknown,
            ),
        ),
        (
            "tv15",
            snap(
                &[
                    ("tf15(type-parameter-0-0) [pattern]", StringizedKind::Unknown),
                    ("tf15<int>(int)", StringizedKind::Unknown),
                ],
                false,
                Some(HoldersInexactReason::NonBodyOccurrence),
                StringizedKind::Unknown,
            ),
        ),
        (
            "glv15",
            snap(
                &[("gl15()", StringizedKind::Unknown)],
                false,
                Some(HoldersInexactReason::NonBodyOccurrence),
                StringizedKind::Unknown,
            ),
        ),
        (
            "v_arr_b",
            snap(
                &[],
                false,
                Some(HoldersInexactReason::NonBodyOccurrence),
                StringizedKind::Unknown,
            ),
        ),
        (
            "v_decltype",
            snap(
                &[],
                false,
                Some(HoldersInexactReason::NonBodyOccurrence),
                StringizedKind::Unknown,
            ),
        ),
        (
            "v_sizeof",
            snap(
                &[("f_sizeof()", StringizedKind::LengthObserved)],
                true,
                None,
                StringizedKind::LengthObserved,
            ),
        ),
        (
            "v_sizeof_ty",
            snap(
                &[],
                false,
                Some(HoldersInexactReason::NonBodyOccurrence),
                StringizedKind::Unknown,
            ),
        ),
        (
            "v_noex",
            snap(
                &[],
                false,
                Some(HoldersInexactReason::NonBodyOccurrence),
                StringizedKind::Unknown,
            ),
        ),
    ];
    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            parse_pinned(src, compat, keys, false, |fe, session| {
                for (needle, expected) in &cases {
                    let lit = find_macro_literal_eq(fe.ast, needle);
                    assert_holders_eq(
                        fe.ast,
                        session,
                        lit,
                        expected,
                        &format!("compat {compat} keys {keys} {needle}"),
                    );
                }
            });
        }
    }
}

/// Pins `DeclId` creation order (spec/ast.md §18.13): a specialization created
/// by a use before the pattern's out-of-line definition precedes the pattern in
/// `holders`, for both function templates and class-template members, and a
/// PCH-restored unit preserves the exact same order.
#[test]
fn holder_order_is_decl_id_creation_order_and_pch_preserved() {
    let header_body = r"
namespace wp5518_dummy {}
int rep(const char *, int x) { return x; }
template <unsigned long N> int rep(const char (&)[N], long x) { return int(N) + int(x); }
#define OBS(x) rep(#x, x)

template <class T> int late(T);
int u09() { return late(1L); }
template <class T> int late(T v09) { return OBS(v09); }

template <class T> struct LateBox { int m(T x); };
int u_late_box() { return LateBox<long>().m(1L); }
template <class T> int LateBox<T>::m(T lb_v) { return OBS(lb_v); }
";
    let consumer = r"
namespace wp5518_consumer_ns {}
int call_late() { return u09() + u_late_box(); }
";
    let exp_v09 = snap(
        &[
            ("late<long>(long)", StringizedKind::LengthObserved),
            ("late(type-parameter-0-0) [pattern]", StringizedKind::Deferred),
        ],
        true,
        None,
        StringizedKind::LengthObserved,
    );
    let exp_lb = snap(
        &[
            ("LateBox<long>::m(long)", StringizedKind::LengthObserved),
            ("LateBox::m(type-parameter-0-0) [pattern]", StringizedKind::Deferred),
        ],
        true,
        None,
        StringizedKind::LengthObserved,
    );
    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            let ctx = format!("compat {compat} keys {keys}");
            let needles = ["v09", "lb_v"];
            let direct = direct_include_snaps(header_body, consumer, compat, keys, &needles);
            let restored = pch_restore_snaps(header_body, consumer, compat, keys, &needles);
            assert_eq!(restored, direct, "{ctx}: PCH restore must preserve DeclId holder order");
            assert_eq!(direct[0], exp_v09, "{ctx} late");
            assert_eq!(direct[1], exp_lb, "{ctx} LateBox::m");
        }
    }
}

/// Pins three edge-case fail-closed guards in `holders.rs`:
/// 1. `DuplicateDeliveredLoc`: macro-expanded `__PRETTY_FUNCTION__` inside a
///    function template instantiated twice produces two distinct reachable
///    `StringLiteral` nodes carrying the same delivered macro `Loc` (pinned via
///    both `stringized_literal_holders` and `stringized_literal_holders_at`).
/// 2. `ImportedUnit` via `spec_info`: an explicit specialization defined in the
///    importing unit of a template exported by an imported module is
///    conservatively marked `ImportedUnit`.
/// 3. Outside-evaluated downgrade: a variadic fold expansion placing one shared
///    `StringLiteral` into both a `CXXFunctionalCastExpr(CXXConstructExpr)`
///    (`OkCtor(S(v))`) and a C++20 parenthesized aggregate initialization
///    (`BadAggr(S(v))` binding `const char (&)[2]`) downgrades the
///    specialization from `Decays` to `Unknown`.
#[allow(
    clippy::too_many_lines,
    reason = "pins DuplicateDeliveredLoc, ImportedUnit spec_info, and outside-evaluated downgrade"
)]
#[test]
fn duplicate_delivered_loc_imported_explicit_spec_and_pack_outside_eval() {
    let src = r"
int rep(const char *, int x) { return x; }
#define S(x) #x
#define PF __PRETTY_FUNCTION__

template <class T> int pf_fn(T x) { return rep(PF, int(x)); }

struct OkCtor { OkCtor(const char *p) { (void)p; } };
struct BadAggr { const char (&r)[2]; };
template <class... Ts> void pack_mf() { ((void)Ts(S(v)), ...); }

int run_edge_cases() {
    pack_mf<OkCtor, BadAggr>();
    return pf_fn(1) + pf_fn(1L);
}
";
    let exp_pf_int = snap(
        &[("pf_fn<int>(int)", StringizedKind::Unknown)],
        false,
        Some(HoldersInexactReason::DuplicateDeliveredLoc),
        StringizedKind::Unknown,
    );
    let exp_pf_long = snap(
        &[("pf_fn<long>(long)", StringizedKind::Unknown)],
        false,
        Some(HoldersInexactReason::DuplicateDeliveredLoc),
        StringizedKind::Unknown,
    );
    let exp_pf_by_loc = snap(
        &[
            ("pf_fn<int>(int)", StringizedKind::Unknown),
            ("pf_fn<long>(long)", StringizedKind::Unknown),
        ],
        false,
        Some(HoldersInexactReason::DuplicateDeliveredLoc),
        StringizedKind::Unknown,
    );
    let exp_pack = snap(
        &[
            ("pack_mf() [pattern]", StringizedKind::Unknown),
            ("pack_mf<OkCtor, BadAggr>()", StringizedKind::Unknown),
        ],
        true,
        None,
        StringizedKind::Unknown,
    );
    let exp_imported_expl = snap(
        &[("me_fn<int>(int)", StringizedKind::Decays)],
        false,
        Some(HoldersInexactReason::ImportedUnit),
        StringizedKind::Unknown,
    );

    let mod_src = "export module wp5524_me;\n\
         export int rep_me(const char *, int x) { return x; }\n\
         export template <class T> int me_fn(T x) { return int(x); }\n";
    let use_src = "import wp5524_me;\n\
         namespace wp5518_dummy {}\n\
         #define LOCAL_ONE(x) rep_me(#x, x)\n\
         template <> int me_fn<int>(int me_arg) { return LOCAL_ONE(me_arg); }\n\
         int run_me() { return me_fn(1); }\n";

    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            let ctx = format!("compat {compat} keys {keys}");
            parse_pinned(src, compat, keys, false, |fe, session| {
                // 1. DuplicateDeliveredLoc via macro-expanded __PRETTY_FUNCTION__.
                let lit_int = find_macro_literal_containing(fe.ast, "[T = int]");
                let lit_long = find_macro_literal_containing(fe.ast, "[T = long]");
                assert_ne!(lit_int, lit_long);
                let loc = first_macro_loc(fe.ast, lit_int);
                assert_eq!(loc, first_macro_loc(fe.ast, lit_long));
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, lit_int)),
                    exp_pf_int,
                    "{ctx} pf_fn<int> by_id"
                );
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders(session, lit_long)),
                    exp_pf_long,
                    "{ctx} pf_fn<long> by_id"
                );
                assert_eq!(
                    holders_snap(fe.ast, &stringized_literal_holders_at(session, loc)),
                    exp_pf_by_loc,
                    "{ctx} pf_fn by_loc merged"
                );

                // 3. Outside-evaluated downgrade on pack expansion with OkCtor + BadAggr.
                let lit_v = find_macro_literal_eq(fe.ast, "v");
                assert_holders_eq(fe.ast, session, lit_v, &exp_pack, &format!("{ctx} pack_mf"));
            });

            // 2. ImportedUnit via spec_info on explicit specialization of imported template.
            let scratch = Scratch::new();
            let cppm = scratch.write("wp5524_me.cppm", mod_src);
            let pcm = scratch.0.join("wp5524_me.pcm");
            let use_cpp = scratch.write("use_me.cpp", use_src);
            let build_args = vec![
                "-std=c++20".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                "-fkiln-bmi-image".to_owned(),
                "--precompile".to_owned(),
                "-x".to_owned(),
                "c++-module".to_owned(),
                cppm.to_str().unwrap().to_owned(),
                "-o".to_owned(),
                pcm.to_str().unwrap().to_owned(),
            ];
            let code = kiln_driver::run(
                &build_args,
                Io {
                    stdout: Box::new(std::io::sink()),
                    stderr: SharedWriter::new(std::io::sink()),
                    stdin: Box::new(std::io::empty()),
                },
            );
            assert_eq!(code, 0, "{ctx} me BMI build failed");

            let use_args = [
                "-std=c++20".to_owned(),
                "-fsyntax-only".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                format!("-fmodule-file=wp5524_me={}", pcm.display()),
                use_cpp.to_str().unwrap().to_owned(),
            ];
            let mut opts = options();
            opts.written_ref_keys = keys;
            let rep = run_front_end("kiln++", &use_args, opts, |fe| {
                let opening = ns(fe.ast, &["wp5518_dummy"]);
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();
                super::assert_all_holders_agree_with_kind_in(
                    fe.ast,
                    &session,
                    &format!("wp5518 {ctx} imported explicit spec"),
                );
                let lit = find_macro_literal_containing(fe.ast, "me_arg");
                assert_holders_eq(
                    fe.ast,
                    &session,
                    lit,
                    &exp_imported_expl,
                    &format!("{ctx} me_fn"),
                );
            })
            .unwrap();
            assert_eq!(rep.errors, 0, "{ctx} me errors: {:?}", rep.first_error);
        }
    }
}

#[test]
#[ignore = "parses <bits/stdc++.h> and prints first-query time, RSS, and cause table"]
fn measure_libstdcxx_holders_cost_and_counts() {
    use std::collections::BTreeMap;
    use std::time::Instant;

    let src = "\
#include <bits/stdc++.h>
namespace wp5518_measure_dummy {}
int wp5518_rep(const char *, int x) { return x; }
#define WP5518_ONE(x) wp5518_rep(#x, x)
int wp5518_probe(int a) { return WP5518_ONE(a); }
";
    let scratch = Scratch::new();
    let path = scratch.write("stdcxx_probe.cpp", src);
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        TARGET.to_owned(),
        "-fclang-compat=22".to_owned(),
        path.to_str().unwrap().to_owned(),
    ];
    let report = run_front_end("kiln++", &args, options(), |fe| {
        let opening = ns(fe.ast, &["wp5518_measure_dummy"]);
        let session = RequalSession::with_retained_openings(
            fe.ast,
            fe.sm,
            fe.pp.record().unwrap(),
            &[opening],
            fe.ast.symbols().intern("acme"),
            &[],
        )
        .unwrap();

        let read_rss_kb = || -> (u64, u64) {
            let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
            let mut cur = 0u64;
            let mut hwm = 0u64;
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmRSS:") {
                    cur = rest.split_whitespace().next().and_then(|s| s.parse().ok()).unwrap_or(0);
                } else if let Some(rest) = line.strip_prefix("VmHWM:") {
                    hwm = rest.split_whitespace().next().and_then(|s| s.parse().ok()).unwrap_or(0);
                }
            }
            (cur, hwm)
        };

        let reachable = fe.ast.reachable_exprs();
        let mut macro_lits = Vec::new();
        for (idx, &is_reach) in reachable.iter().enumerate().take(fe.ast.exprs.len() + 1).skip(1) {
            if !is_reach {
                continue;
            }
            let lit = ExprId::new(u32::try_from(idx).unwrap());
            if fe.ast.exprs.get(lit).kind() == ExprKind::StringLiteral
                && fe.ast.string_token_locs(lit).any(|l| l.is_valid() && !l.is_file())
            {
                macro_lits.push(lit);
            }
        }
        assert!(!macro_lits.is_empty(), "expected macro-delivered literals in <bits/stdc++.h>");

        let (rss_before, hwm_before) = read_rss_kb();
        let t0 = Instant::now();
        let first = stringized_literal_holders(&session, macro_lits[0]);
        let first_elapsed = t0.elapsed();
        let (rss_after, hwm_after) = read_rss_kb();
        let _ = first;

        let t1 = Instant::now();
        let mut exact_by_verdict: BTreeMap<String, usize> = BTreeMap::new();
        let mut inexact_by_reason: BTreeMap<String, usize> = BTreeMap::new();
        for &lit in &macro_lits {
            let r = stringized_literal_holders(&session, lit);
            if r.exact {
                *exact_by_verdict.entry(format!("{:?}", r.verdict)).or_default() += 1;
            } else {
                *inexact_by_reason.entry(format!("{:?}", r.inexact_reason)).or_default() += 1;
            }
        }
        let rest_elapsed = t1.elapsed();
        eprintln!(
            "WP-5518 <bits/stdc++.h> -std=c++20: decls={} exprs={} macro_lits={} first_query={:.3}ms all_queries={:.3}ms rss_before={}KB rss_after={}KB hwm_before={}KB hwm_after={}KB",
            fe.ast.decls.len(),
            fe.ast.exprs.len(),
            macro_lits.len(),
            first_elapsed.as_secs_f64() * 1000.0,
            rest_elapsed.as_secs_f64() * 1000.0,
            rss_before,
            rss_after,
            hwm_before,
            hwm_after,
        );
        eprintln!("  exact_by_verdict:  {exact_by_verdict:?}");
        eprintln!("  inexact_by_reason: {inexact_by_reason:?}");
    })
    .unwrap();
    assert_eq!(report.errors, 0, "errors: {:?}", report.first_error);
}

#[test]
#[allow(clippy::too_many_lines, reason = "module BMI build and four-way compat/keys matrix")]
fn wp5524_importer_defined_specializations_exact() {
    // Importer-defined specializations of imported class templates (PB, PC,
    // PD, PE) are owned by the importing unit and answer `exact == true` with
    // no `ImportedUnit`, whereas an explicit specialization of an imported
    // function template (`me_fn<int>`) stays conservatively marked
    // `ImportedUnit`.
    let mod_src = r"
export module wp5524_probe;
export int rep_me(const char *, int x) { return x; }
export template<class T> int me_fn(T x) { return int(x); }
export template<class T> struct PB { int m(T x) { return int(x); } };
export template<class T> struct PC { int m(T x) { return int(x); } };
export template<class T> struct PD { int m(T x) { return int(x); } };
export template<class T> struct PE { template<class U> int mt(U x) { return int(x); } };
";
    let imp_src = r"
import wp5524_probe;
#define LOCAL_ONE(x) rep_me(#x, x)
namespace wp5524_probe_ns {}
template<> int me_fn<int>(int me_arg) { return LOCAL_ONE(me_arg); }
template<> int PB<int>::m(int pb_arg) { return LOCAL_ONE(pb_arg); }
template<> struct PC<int> { int m(int pc_arg) { return LOCAL_ONE(pc_arg); } };
template<class T> struct PD<T*> { int m(T* pd_arg) { return LOCAL_ONE(pd_arg[0]); } };
template<> template<> int PE<int>::mt<int>(int pe_arg) { return LOCAL_ONE(pe_arg); }
int run() {
  int i = 0;
  return me_fn<int>(1) + PB<int>().m(1) + PC<int>().m(1) + PD<int*>().m(&i) + PE<int>().mt(1);
}
";

    let expected_fn_spec = snap(
        &[("me_fn<int>(int)", StringizedKind::Decays)],
        false,
        Some(HoldersInexactReason::ImportedUnit),
        StringizedKind::Unknown,
    );
    let expected_member_spec =
        snap(&[("PB<int>::m(int)", StringizedKind::Decays)], true, None, StringizedKind::Decays);
    let expected_class_spec =
        snap(&[("PC<int>::m(int)", StringizedKind::Decays)], true, None, StringizedKind::Decays);
    let expected_partial_spec = snap(
        &[
            ("PD::m(type-parameter-0-0 *) [pattern]", StringizedKind::Deferred),
            ("PD<int *>::m(int *)", StringizedKind::Decays),
        ],
        true,
        None,
        StringizedKind::Deferred,
    );
    let expected_mem_tmpl_spec = snap(
        &[("PE<int>::mt<int>(int)", StringizedKind::Decays)],
        true,
        None,
        StringizedKind::Decays,
    );

    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            let ctx = format!("compat {compat} keys {keys}");
            let scratch = Scratch::new();
            let cppm = scratch.write("wp5524_probe.cppm", mod_src);
            let pcm = scratch.0.join("wp5524_probe.pcm");
            let use_cpp = scratch.write("use_probe.cpp", imp_src);

            let build_args = vec![
                "-std=c++20".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                "-fkiln-bmi-image".to_owned(),
                "--precompile".to_owned(),
                "-x".to_owned(),
                "c++-module".to_owned(),
                cppm.to_str().unwrap().to_owned(),
                "-o".to_owned(),
                pcm.to_str().unwrap().to_owned(),
            ];
            let code = kiln_driver::run(
                &build_args,
                Io {
                    stdout: Box::new(std::io::sink()),
                    stderr: SharedWriter::new(std::io::sink()),
                    stdin: Box::new(std::io::empty()),
                },
            );
            assert_eq!(code, 0, "{ctx} probe BMI build failed");

            let use_args = [
                "-std=c++20".to_owned(),
                "-fsyntax-only".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                format!("-fmodule-file=wp5524_probe={}", pcm.display()),
                use_cpp.to_str().unwrap().to_owned(),
            ];
            let mut opts = options();
            opts.written_ref_keys = keys;
            let crep = run_front_end("kiln++", &use_args, opts, |fe| {
                let opening = ns(fe.ast, &["wp5524_probe_ns"]);
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();
                super::assert_all_holders_agree_with_kind_in(fe.ast, &session, &ctx);
                let lit_me = find_macro_literal_eq(fe.ast, "me_arg");
                assert_holders_eq(
                    fe.ast,
                    &session,
                    lit_me,
                    &expected_fn_spec,
                    &format!("{ctx} me_arg"),
                );
                let lit_pb = find_macro_literal_eq(fe.ast, "pb_arg");
                assert_holders_eq(
                    fe.ast,
                    &session,
                    lit_pb,
                    &expected_member_spec,
                    &format!("{ctx} pb_arg"),
                );
                let lit_pc = find_macro_literal_eq(fe.ast, "pc_arg");
                assert_holders_eq(
                    fe.ast,
                    &session,
                    lit_pc,
                    &expected_class_spec,
                    &format!("{ctx} pc_arg"),
                );
                let lit_pd = find_macro_literal_eq(fe.ast, "pd_arg[0]");
                assert_holders_eq(
                    fe.ast,
                    &session,
                    lit_pd,
                    &expected_partial_spec,
                    &format!("{ctx} pd_arg"),
                );
                let lit_pe = find_macro_literal_eq(fe.ast, "pe_arg");
                assert_holders_eq(
                    fe.ast,
                    &session,
                    lit_pe,
                    &expected_mem_tmpl_spec,
                    &format!("{ctx} pe_arg"),
                );
            })
            .unwrap();
            assert_eq!(crep.errors, 0, "{ctx} probe importer errors: {:?}", crep.first_error);
        }
    }
}

#[test]
fn wp5524_non_generic_lambda_in_pattern_carries_pattern_marker() {
    // Non-generic lambda inside a function template pattern gets the
    // `[pattern]` marker on its call operator alongside its instantiations.
    let lam_src = r"
namespace lib {
int one(const char *, int x) { return x; }
int one(const char *, long x) { return int(x); }
}
#define ONE(x) lib::one(#x, x)
namespace wp5524_lam_ns {}
template<class T> int g2(T pg2_v) {
  auto l = [&] { return ONE(pg2_v); };
  return l();
}
int use_g2() { return g2(1) + g2(2L); }
";
    let expected_lam = snap(
        &[
            (
                "g2(type-parameter-0-0)::(lambda)::operator()() const [pattern]",
                StringizedKind::Deferred,
            ),
            ("g2<int>(int)::(lambda)::operator()() const", StringizedKind::Unknown),
            ("g2<long>(long)::(lambda)::operator()() const", StringizedKind::Unknown),
        ],
        true,
        None,
        StringizedKind::Unknown,
    );
    for compat in [19u8, 22u8] {
        for keys in [false, true] {
            let ctx = format!("compat {compat} keys {keys} non-generic lambda in pattern");
            let scratch = Scratch::new();
            let path = scratch.write("lam.cpp", lam_src);
            let args = [
                "-std=c++20".to_owned(),
                "-fsyntax-only".to_owned(),
                TARGET.to_owned(),
                format!("-fclang-compat={compat}"),
                path.to_str().unwrap().to_owned(),
            ];
            let mut opts = options();
            opts.written_ref_keys = keys;
            let rep = run_front_end("kiln++", &args, opts, |fe| {
                let opening = ns(fe.ast, &["wp5524_lam_ns"]);
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening],
                    fe.ast.symbols().intern("acme"),
                    &[],
                )
                .unwrap();
                super::assert_all_holders_agree_with_kind_in(fe.ast, &session, &ctx);
                let lit = find_macro_literal_eq(fe.ast, "pg2_v");
                assert_holders_eq(fe.ast, &session, lit, &expected_lam, &ctx);
            })
            .unwrap();
            assert_eq!(rep.errors, 0, "{ctx} errors: {:?}", rep.first_error);
        }
    }
}
