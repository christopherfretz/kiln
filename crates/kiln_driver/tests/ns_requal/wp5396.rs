//! Qualified respelling certification for dependent named calls
//! (`spec/ast.md` §4.3.1, WP-5396; `[temp.res.general]/1`,
//! `[temp.dep.candidate]/1`, `[basic.lookup.argdep]/1-4`, `[temp.names]/3`,
//! `[dcl.fct.default]/4, /9`, `[over.match.best]`).

use std::process::Command;

use kiln_ast::DeclId;
use kiln_ast::ns_lookup::{NsCounterfactual, SplitSide};
use kiln_ast::written_refs::{REF_DEPENDENT, RefRole, WrittenRefId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    AdlScope, DependentRespellRefusal, DependentRespellSpelling, DependentTemplateIdBasis,
    NoEvidenceReason, OpeningWrapSegment, RequalReason, RequalSession, TemplateIdObserver,
    TemplateIdParseRefusal, dependent_site_respell_admissible,
};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::{Scratch, ns};

use DependentRespellRefusal as R;
use NoEvidenceReason as N;

fn dep_options() -> FrontEndOptions {
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = true;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.record_lookups = true;
    opts
}

fn parse_dep<T: Send>(
    compat: u8,
    std_flag: &str,
    src: &str,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let scratch = Scratch::new();
    let path = scratch.write(&format!("wp5396_c{compat}.cpp"), src);
    let args = vec![
        std_flag.to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_string_lossy().into_owned(),
    ];
    let report = run_front_end("kiln++", &args, dep_options(), |fe| check(fe)).unwrap();
    assert_eq!(report.errors, 0, "compat={compat} {std_flag}: {:?}\n{src}", report.first_error);
    report.value.expect("no translation unit")
}

fn loc_in(fe: &FrontEnd<'_, '_>, src: &str, needle: &str, prefix: &str) -> Loc {
    let offset = u32::try_from(
        src.find(needle).unwrap_or_else(|| panic!("missing needle {needle:?}")) + prefix.len(),
    )
    .unwrap();
    fe.sm.loc(fe.main_file.unwrap(), offset)
}

fn dep_ref_at(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    needle: &str,
    prefix: &str,
    role: RefRole,
) -> WrittenRefId {
    let target = loc_in(fe, src, needle, prefix);
    let target_off = fe.sm.offset_of(target);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            if r.role != role || r.flags & REF_DEPENDENT == 0 {
                return None;
            }
            let lo = fe.sm.expansion_loc(r.range.lo);
            (fe.sm.offset_of(lo) == target_off).then_some(id)
        })
        .unwrap_or_else(|| panic!("missing dependent {role:?} ref for {needle:?}"))
}

fn openings_named(fe: &FrontEnd<'_, '_>, name: &str) -> Vec<DeclId> {
    let main = fe.main_file.unwrap();
    fe.ast
        .namespace_defs()
        .filter(|n| {
            fe.sm.offset_of(n.namespace_kw).is_some_and(|(f, _)| f == main)
                && fe
                    .ast
                    .decls
                    .get(n.decl)
                    .name()
                    .as_ident()
                    .is_some_and(|s| fe.ast.symbols().as_str(s) == name)
        })
        .map(|n| n.decl)
        .collect()
}

fn syms(fe: &FrontEnd<'_, '_>, parts: &[&str]) -> Vec<Symbol> {
    parts.iter().map(|p| fe.ast.symbols().intern(p)).collect()
}

fn cut_two<'a>(
    fe: &'a FrontEnd<'a, '_>,
    src: &str,
    opening: DeclId,
    cut_needle: &str,
    first_side: SplitSide,
    second_side: SplitSide,
    new_root: &str,
) -> RequalSession<'a, 'static> {
    let cut = loc_in(fe, src, cut_needle, "");
    let segments = [
        OpeningWrapSegment { opening, start: None, end: Some(cut), side: first_side },
        OpeningWrapSegment { opening, start: Some(cut), end: None, side: second_side },
    ];
    let sym = fe.ast.symbols().intern(new_root);
    RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[opening],
        &segments,
        sym,
        &[],
    )
    .unwrap()
}

fn clang_run(compat: u8, std_flag: &str, label: &str, program: &str) -> Option<i32> {
    let scratch = Scratch::new();
    let path = scratch.write(&format!("{label}_c{compat}.cpp"), program);
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let out = match Command::new(&compiler).args([std_flag, "-o"]).arg(&exe).arg(&path).output() {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => panic!("{compiler} {label}: {e}"),
    };
    assert!(
        out.status.success(),
        "{compiler} {std_flag} {label} failed:\n{}\n{program}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(Command::new(&exe).status().unwrap().code().unwrap_or(-1))
}

fn clang_must_reject(compat: u8, std_flag: &str, label: &str, program: &str) {
    let scratch = Scratch::new();
    let path = scratch.write(&format!("{label}_c{compat}_reject.cpp"), program);
    let compiler = format!("clang++-{compat}");
    let out = match Command::new(&compiler).args([std_flag, "-fsyntax-only"]).arg(&path).output() {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("{compiler} {label}: {e}"),
    };
    assert!(
        !out.status.success(),
        "{compiler} {std_flag} {label} unexpectedly compiled:\n{program}"
    );
}

fn assert_clang_and_kiln_match(compat: u8, std_flag: &str, label: &str, orig: &str, edited: &str) {
    parse_dep(compat, std_flag, edited, |_| {});
    if let (Some(a), Some(b)) = (
        clang_run(compat, std_flag, &format!("{label}_orig"), orig),
        clang_run(compat, std_flag, &format!("{label}_edit"), edited),
    ) {
        assert_eq!(a, b, "clang++-{compat} {std_flag} {label}: exit code changed {a} -> {b}");
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn repro_mask_in_operator_tilde_all_instantiations() {
    let base_uninst = "\
namespace legacy {
  unsigned long NextPowerOf2(unsigned long v) { return v + 1; }
  namespace D {
    template <class E>
    unsigned long Mask() {
      return NextPowerOf2(static_cast<unsigned long>(E::Last)) - 1;
    }
  }
}
namespace legacy {
  namespace D {
    template <class E>
    E operator~(E v) {
      return static_cast<E>(~static_cast<unsigned long>(v) & Mask<E>());
    }
  }
}
";
    let base_inst = format!(
        "{base_uninst}\
enum class Flags : unsigned long {{ A = 1, Last = 3 }};
int main() {{
  Flags r = legacy::D::operator~(Flags::A);
  return static_cast<unsigned long>(r) == 2UL ? 0 : 1;
}}
"
    );
    let edited_inst = "\
namespace acme {
  unsigned long NextPowerOf2(unsigned long v) { return v + 1; }
  namespace D {
    template <class E>
    unsigned long Mask() {
      return NextPowerOf2(static_cast<unsigned long>(E::Last)) - 1;
    }
  }
}
namespace legacy {
  namespace D {
    template <class E>
    E operator~(E v) {
      return static_cast<E>(~static_cast<unsigned long>(v) & ::acme::D::Mask<E>());
    }
  }
}
enum class Flags : unsigned long { A = 1, Last = 3 };
int main() {
  Flags r = legacy::D::operator~(Flags::A);
  return static_cast<unsigned long>(r) == 2UL ? 0 : 1;
}
";

    for compat in [19u8, 22] {
        for (std_flag, observer) in
            [("-std=c++17", TemplateIdObserver::CXX17), ("-std=c++20", TemplateIdObserver::CXX20)]
        {
            // Uninstantiated operator~: 0 rows, still AllInstantiations!
            parse_dep(compat, std_flag, base_uninst, |fe| {
                let openings = openings_named(fe, "legacy");
                assert_eq!(openings.len(), 2);
                let new_root = fe.ast.symbols().intern("acme");
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[openings[0]],
                    new_root,
                    &[],
                )
                .unwrap();
                let site = dep_ref_at(fe, base_uninst, "Mask<E>()", "", RefRole::Expr);
                let q = syms(fe, &["acme", "D"]);
                let cert = dependent_site_respell_admissible(
                    &session,
                    site,
                    DependentRespellSpelling::rooted(&q),
                    observer,
                )
                .unwrap();
                assert_eq!(cert.adl_scope, AdlScope::AllInstantiations);
                assert_eq!(cert.qualified.len(), 1);
                assert!(cert.lost_definition.is_empty());
                assert!(cert.verified_rows.is_empty());
                assert_eq!(
                    cert.template_id_basis,
                    DependentTemplateIdBasis::QualifiedLookupFoundTemplate
                );
            });

            // Instantiated operator~: 1 verified row, AllInstantiations!
            parse_dep(compat, std_flag, &base_inst, |fe| {
                let openings = openings_named(fe, "legacy");
                let new_root = fe.ast.symbols().intern("acme");
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[openings[0]],
                    new_root,
                    &[],
                )
                .unwrap();
                let site = dep_ref_at(fe, &base_inst, "Mask<E>()", "", RefRole::Expr);
                let q = syms(fe, &["acme", "D"]);
                let cert = dependent_site_respell_admissible(
                    &session,
                    site,
                    DependentRespellSpelling::rooted(&q),
                    observer,
                )
                .unwrap();
                assert_eq!(cert.adl_scope, AdlScope::AllInstantiations);
                assert_eq!(cert.qualified.len(), 1);
                assert!(cert.lost_definition.is_empty());
                assert_eq!(cert.verified_rows.len(), 1);
                assert_eq!(
                    cert.template_id_basis,
                    DependentTemplateIdBasis::QualifiedLookupFoundTemplate
                );
            });

            assert_clang_and_kiln_match(compat, std_flag, "repro_mask", &base_inst, edited_inst);
        }
    }
}

#[test]
fn no_arg_declval_and_addr_of_function_template_all_instantiations() {
    let src = "\
namespace legacy {
  template <class T> T&& declval();
  template <class T> int fn_addr() { return sizeof(T); }
}
namespace legacy {
  template <class T>
  int body_uses() {
    int sz = static_cast<int>(sizeof(declval<T>()));
    int (*p)() = &fn_addr<T>;
    return sz + p();
  }
  template <class T>
  auto sig_use() -> decltype(declval<T>());
}
int main() { return legacy::body_uses<int>() == 2 * static_cast<int>(sizeof(int)) ? 0 : 1; }
";
    let edited = "\
namespace acme {
  template <class T> T&& declval();
  template <class T> int fn_addr() { return sizeof(T); }
}
namespace legacy {
  template <class T>
  int body_uses() {
    int sz = static_cast<int>(sizeof(::acme::declval<T>()));
    int (*p)() = &::acme::fn_addr<T>;
    return sz + p();
  }
  template <class T>
  auto sig_use() -> decltype(declval<T>());
}
int main() { return legacy::body_uses<int>() == 2 * static_cast<int>(sizeof(int)) ? 0 : 1; }
";

    for compat in [19u8, 22] {
        parse_dep(compat, "-std=c++20", src, |fe| {
            let openings = openings_named(fe, "legacy");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[openings[0]],
                new_root,
                &[],
            )
            .unwrap();
            let q = syms(fe, &["acme"]);

            let declval_site = dep_ref_at(fe, src, "declval<T>()", "", RefRole::Expr);
            let cert_d = dependent_site_respell_admissible(
                &session,
                declval_site,
                DependentRespellSpelling::rooted(&q),
                TemplateIdObserver::CXX20,
            )
            .unwrap();
            assert_eq!(cert_d.adl_scope, AdlScope::AllInstantiations);
            assert_eq!(
                cert_d.template_id_basis,
                DependentTemplateIdBasis::QualifiedLookupFoundTemplate
            );

            let addr_site = dep_ref_at(fe, src, "&fn_addr<T>", "&", RefRole::Expr);
            let cert_a = dependent_site_respell_admissible(
                &session,
                addr_site,
                DependentRespellSpelling::rooted(&q),
                TemplateIdObserver::CXX20,
            )
            .unwrap();
            assert_eq!(cert_a.adl_scope, AdlScope::AllInstantiations);
            assert_eq!(
                cert_a.template_id_basis,
                DependentTemplateIdBasis::QualifiedLookupFoundTemplate
            );

            // Held by a mangled signature type: changing spelling alters ABI
            // mangling, so must refuse.
            let sig_site =
                dep_ref_at(fe, src, "-> decltype(declval<T>())", "-> decltype(", RefRole::Expr);
            let err = dependent_site_respell_admissible(
                &session,
                sig_site,
                DependentRespellSpelling::rooted(&q),
                TemplateIdObserver::CXX20,
            );
            assert_eq!(err, Err(R::InvalidSpelling(RequalReason::DependentName)));
        });

        assert_clang_and_kiln_match(compat, "-std=c++20", "declval_addr", src, edited);
    }
}

#[test]
fn dependent_adl_reach_recorded_rows_only() {
    let src_inst = "\
namespace legacy {
  unsigned long NextPowerOf2(unsigned long v) { return v + 1; }
}
namespace legacy {
  template <class T>
  unsigned long compute(T x) {
    return NextPowerOf2(x);
  }
}
int main() { return legacy::compute(3UL) == 4UL ? 0 : 1; }
";
    let edited_inst = "\
namespace acme {
  unsigned long NextPowerOf2(unsigned long v) { return v + 1; }
}
namespace legacy {
  template <class T>
  unsigned long compute(T x) {
    return ::acme::NextPowerOf2(x);
  }
}
int main() { return legacy::compute(3UL) == 4UL ? 0 : 1; }
";
    let src_uninst = "\
namespace legacy {
  unsigned long NextPowerOf2(unsigned long v) { return v + 1; }
}
namespace legacy {
  template <class T>
  unsigned long compute(T x) {
    return NextPowerOf2(x);
  }
}
";

    for compat in [19u8, 22] {
        parse_dep(compat, "-std=c++20", src_inst, |fe| {
            let openings = openings_named(fe, "legacy");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[openings[0]],
                new_root,
                &[],
            )
            .unwrap();
            let site = dep_ref_at(fe, src_inst, "NextPowerOf2(x)", "", RefRole::Expr);
            let q = syms(fe, &["acme"]);
            let cert = dependent_site_respell_admissible(
                &session,
                site,
                DependentRespellSpelling::rooted(&q),
                TemplateIdObserver::CXX20,
            )
            .unwrap();
            assert_eq!(cert.adl_scope, AdlScope::RecordedRows);
            assert_eq!(cert.qualified.len(), 1);
            assert_eq!(cert.verified_rows.len(), 1);
            assert!(cert.lost_definition.is_empty());
            assert_eq!(cert.template_id_basis, DependentTemplateIdBasis::NotTemplateId);
        });

        // Uninstantiated Dependent-reach site has 0 recorded rows: must refuse!
        parse_dep(compat, "-std=c++20", src_uninst, |fe| {
            let openings = openings_named(fe, "legacy");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[openings[0]],
                new_root,
                &[],
            )
            .unwrap();
            let site = dep_ref_at(fe, src_uninst, "NextPowerOf2(x)", "", RefRole::Expr);
            let q = syms(fe, &["acme"]);
            let res = dependent_site_respell_admissible(
                &session,
                site,
                DependentRespellSpelling::rooted(&q),
                TemplateIdObserver::CXX20,
            );
            assert_eq!(res, Err(R::NoRecordedRows));
        });

        assert_clang_and_kiln_match(compat, "-std=c++20", "dep_reach", src_inst, edited_inst);
    }
}

#[test]
fn split_selection_rows_on_different_sides_refuses() {
    let src = "\
namespace legacy {
  struct MovedTag {};
  int handle(MovedTag) { return 1; }
}
namespace legacy {
  struct StayedTag {};
  int handle(StayedTag) { return 2; }
  template <class T>
  int dispatch(T x) {
    return handle(x);
  }
}
int main() {
  return legacy::dispatch(legacy::MovedTag{}) + legacy::dispatch(legacy::StayedTag{}) == 3 ? 0 : 1;
}
";
    let bad_acme = "\
namespace acme {
  struct MovedTag {};
  int handle(MovedTag) { return 1; }
}
namespace legacy {
  struct StayedTag {};
  int handle(StayedTag) { return 2; }
  template <class T>
  int dispatch(T x) {
    return ::acme::handle(x);
  }
}
int main() {
  return legacy::dispatch(acme::MovedTag{}) + legacy::dispatch(legacy::StayedTag{}) == 3 ? 0 : 1;
}
";
    let bad_legacy = "\
namespace acme {
  struct MovedTag {};
  int handle(MovedTag) { return 1; }
}
namespace legacy {
  struct StayedTag {};
  int handle(StayedTag) { return 2; }
  template <class T>
  int dispatch(T x) {
    return ::legacy::handle(x);
  }
}
int main() {
  return legacy::dispatch(acme::MovedTag{}) + legacy::dispatch(legacy::StayedTag{}) == 3 ? 0 : 1;
}
";

    for compat in [19u8, 22] {
        parse_dep(compat, "-std=c++20", src, |fe| {
            let openings = openings_named(fe, "legacy");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[openings[0]],
                new_root,
                &[],
            )
            .unwrap();
            let site = dep_ref_at(fe, src, "handle(x)", "", RefRole::Expr);

            let q_acme = syms(fe, &["acme"]);
            let r_acme = dependent_site_respell_admissible(
                &session,
                site,
                DependentRespellSpelling::rooted(&q_acme),
                TemplateIdObserver::CXX20,
            );
            assert!(
                matches!(r_acme, Err(R::SelectedLost { .. })),
                "compat={compat}: expected SelectedLost for ::acme::handle, got {r_acme:?}"
            );

            let q_legacy = syms(fe, &["legacy"]);
            let r_legacy = dependent_site_respell_admissible(
                &session,
                site,
                DependentRespellSpelling::rooted(&q_legacy),
                TemplateIdObserver::CXX20,
            );
            assert!(
                matches!(r_legacy, Err(R::SelectedLost { .. })),
                "compat={compat}: expected SelectedLost for ::legacy::handle, got {r_legacy:?}"
            );
        });

        clang_must_reject(compat, "-std=c++20", "split_sel_acme", bad_acme);
        clang_must_reject(compat, "-std=c++20", "split_sel_legacy", bad_legacy);
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn cxx17_and_cxx20_template_id_qualified_no_template_refuses() {
    let src = "\
namespace legacy {
  template <class T>
  int read_val() { return 1; }
}
namespace non_tmpl {
  int read_val(int) { return 2; }
}
namespace legacy {
  template <class T>
  int holder() {
    return read_val<T>();
  }
}
int main() { return legacy::holder<int>() == 1 ? 0 : 1; }
";
    let bad_empty = "\
namespace acme {
  template <class T>
  int read_val() { return 1; }
}
namespace legacy {
  template <class T>
  int holder() {
    return ::legacy::read_val<T>();
  }
}
int main() { return legacy::holder<int>() == 1 ? 0 : 1; }
";
    let bad_nontmpl = "\
namespace acme {
  template <class T>
  int read_val() { return 1; }
}
namespace non_tmpl {
  int read_val(int) { return 2; }
}
namespace legacy {
  template <class T>
  int holder() {
    return ::non_tmpl::read_val<T>();
  }
}
int main() { return legacy::holder<int>() == 1 ? 0 : 1; }
";

    for compat in [19u8, 22] {
        for (std_flag, observer) in
            [("-std=c++17", TemplateIdObserver::CXX17), ("-std=c++20", TemplateIdObserver::CXX20)]
        {
            parse_dep(compat, std_flag, src, |fe| {
                let openings = openings_named(fe, "legacy");
                let new_root = fe.ast.symbols().intern("acme");
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[openings[0]],
                    new_root,
                    &[],
                )
                .unwrap();
                let site = dep_ref_at(fe, src, "read_val<T>()", "", RefRole::Expr);

                // Qualified name finds nothing in legacy (template moved to acme).
                let q_legacy = syms(fe, &["legacy"]);
                assert_eq!(
                    dependent_site_respell_admissible(
                        &session,
                        site,
                        DependentRespellSpelling::rooted(&q_legacy),
                        observer,
                    ),
                    Err(R::TemplateIdBasis(TemplateIdParseRefusal::NoTemplateFound))
                );

                // Qualified name finds only a non-template function.
                let q_nontmpl = syms(fe, &["non_tmpl"]);
                assert_eq!(
                    dependent_site_respell_admissible(
                        &session,
                        site,
                        DependentRespellSpelling::rooted(&q_nontmpl),
                        observer,
                    ),
                    Err(R::TemplateIdBasis(TemplateIdParseRefusal::NoTemplateFound))
                );

                // Qualified name does not resolve to any namespace.
                let q_missing = syms(fe, &["no_such_ns"]);
                assert_eq!(
                    dependent_site_respell_admissible(
                        &session,
                        site,
                        DependentRespellSpelling::rooted(&q_missing),
                        observer,
                    ),
                    Err(R::TemplateIdBasis(TemplateIdParseRefusal::NoTemplateFound))
                );

                // Positive control: ::acme::read_val finds the function template!
                let q_acme = syms(fe, &["acme"]);
                let cert = dependent_site_respell_admissible(
                    &session,
                    site,
                    DependentRespellSpelling::rooted(&q_acme),
                    observer,
                )
                .unwrap();
                assert_eq!(cert.adl_scope, AdlScope::AllInstantiations);
                assert_eq!(
                    cert.template_id_basis,
                    DependentTemplateIdBasis::QualifiedLookupFoundTemplate
                );
            });

            clang_must_reject(compat, std_flag, "tid_empty", bad_empty);
            clang_must_reject(compat, std_flag, "tid_nontmpl", bad_nontmpl);
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn fixed_reach_twins_empty_vs_contributing_and_hidden_friend() {
    // Twin 1: fixed associated set contributes NO candidate (both a complete
    // class in a namespace with no `probe`, and a fundamental `int` argument).
    let src_empty = "\
namespace clean_ns {
  struct Plain {};
}
namespace legacy {
  template <class T> int probe(clean_ns::Plain) { return 1; }
  template <class T> int probe_int(int) { return 2; }
}
namespace legacy {
  template <class T>
  int call_plain(clean_ns::Plain p) {
    return probe<T>(p);
  }
  template <class T>
  int call_int(int v) {
    return probe_int<T>(v);
  }
}
";

    // Twin 2: fixed associated namespace DOES contribute a candidate (declared
    // AFTER the template definition!).
    let src_contrib_ns = "\
namespace assoc_ns {
  struct Tag {};
}
namespace legacy {
  template <class T> int probe(assoc_ns::Tag) { return 1; }
}
namespace legacy {
  template <class T>
  int uninst_call(assoc_ns::Tag t) {
    return probe<T>(t);
  }
  template <class T>
  int inst_call(assoc_ns::Tag t) {
    return probe<T>(t);
  }
}
namespace assoc_ns {
  template <class T> int probe(Tag, int) { return 9; }
}
int main() { return legacy::inst_call<int>(assoc_ns::Tag{}) == 1 ? 0 : 1; }
";

    // Twin 3: fixed associated class defines a HIDDEN FRIEND candidate!
    let src_hidden_friend = "\
namespace friend_ns {
  struct Box {
    template <class T>
    friend int probe(Box, int) { return 7; }
  };
}
namespace legacy {
  template <class T> int probe(friend_ns::Box) { return 1; }
}
namespace legacy {
  template <class T>
  int uninst_hf(friend_ns::Box b) {
    return probe<T>(b);
  }
  template <class T>
  int inst_hf(friend_ns::Box b) {
    return probe<T>(b);
  }
}
int main() { return legacy::inst_hf<int>(friend_ns::Box{}) == 1 ? 0 : 1; }
";

    // Twin 4: fixed associated namespace has a candidate inside an INLINE
    // namespace, or a plain INCOMPLETE class, or an uninstantiated class
    // template specialization — none may certify AllInstantiations!
    let src_hazards = "\
namespace inline_assoc {
  struct Item {};
  inline namespace v1 {
    int probe(Item, int);
  }
}
namespace inc_ns {
  struct Fwd;
}
namespace tmpl_ns {
  template <class U> struct Wrap { U u; };
}
namespace legacy {
  template <class T> int probe(inline_assoc::Item) { return 1; }
  template <class T> int probe_inc(inc_ns::Fwd *) { return 2; }
  template <class T> int probe_spec(tmpl_ns::Wrap<int> *) { return 3; }
}
namespace legacy {
  template <class T>
  int call_inline(inline_assoc::Item x) {
    return probe<T>(x);
  }
  template <class T>
  int call_inc(inc_ns::Fwd *p) {
    return probe_inc<T>(p);
  }
  template <class T>
  int call_spec(tmpl_ns::Wrap<int> *p) {
    return probe_spec<T>(p);
  }
}
";

    for compat in [19u8, 22] {
        // Twin 1: empty fixed ADL -> AllInstantiations (even with 0 rows!).
        parse_dep(compat, "-std=c++20", src_empty, |fe| {
            let openings = openings_named(fe, "legacy");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[openings[0]],
                new_root,
                &[],
            )
            .unwrap();
            let q = syms(fe, &["acme"]);

            let s_plain = dep_ref_at(fe, src_empty, "probe<T>(p)", "", RefRole::Expr);
            let c_plain = dependent_site_respell_admissible(
                &session,
                s_plain,
                DependentRespellSpelling::rooted(&q),
                TemplateIdObserver::CXX20,
            )
            .unwrap();
            assert_eq!(c_plain.adl_scope, AdlScope::AllInstantiations);

            let s_int = dep_ref_at(fe, src_empty, "probe_int<T>(v)", "", RefRole::Expr);
            let c_int = dependent_site_respell_admissible(
                &session,
                s_int,
                DependentRespellSpelling::rooted(&q),
                TemplateIdObserver::CXX20,
            )
            .unwrap();
            assert_eq!(c_int.adl_scope, AdlScope::AllInstantiations);
        });

        // Twin 2: contributing associated namespace -> NOT AllInstantiations!
        parse_dep(compat, "-std=c++20", src_contrib_ns, |fe| {
            let openings = openings_named(fe, "legacy");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[openings[0]],
                new_root,
                &[],
            )
            .unwrap();
            let q = syms(fe, &["acme"]);

            let s_uninst = dep_ref_at(
                fe,
                src_contrib_ns,
                "uninst_call(assoc_ns::Tag t) {\n    return probe<T>(t);",
                "uninst_call(assoc_ns::Tag t) {\n    return ",
                RefRole::Expr,
            );
            assert_eq!(
                dependent_site_respell_admissible(
                    &session,
                    s_uninst,
                    DependentRespellSpelling::rooted(&q),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::NoRecordedRows)
            );

            let s_inst = dep_ref_at(
                fe,
                src_contrib_ns,
                "int inst_call(assoc_ns::Tag t) {\n    return probe<T>(t);",
                "int inst_call(assoc_ns::Tag t) {\n    return ",
                RefRole::Expr,
            );
            let cert = dependent_site_respell_admissible(
                &session,
                s_inst,
                DependentRespellSpelling::rooted(&q),
                TemplateIdObserver::CXX20,
            )
            .unwrap();
            assert_eq!(cert.adl_scope, AdlScope::RecordedRows);
            assert_eq!(cert.verified_rows.len(), 1);
        });

        // Twin 3: hidden friend in associated class -> NOT AllInstantiations!
        parse_dep(compat, "-std=c++20", src_hidden_friend, |fe| {
            let openings = openings_named(fe, "legacy");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[openings[0]],
                new_root,
                &[],
            )
            .unwrap();
            let q = syms(fe, &["acme"]);

            let s_uninst = dep_ref_at(
                fe,
                src_hidden_friend,
                "uninst_hf(friend_ns::Box b) {\n    return probe<T>(b);",
                "uninst_hf(friend_ns::Box b) {\n    return ",
                RefRole::Expr,
            );
            assert_eq!(
                dependent_site_respell_admissible(
                    &session,
                    s_uninst,
                    DependentRespellSpelling::rooted(&q),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::NoRecordedRows)
            );

            let s_inst = dep_ref_at(
                fe,
                src_hidden_friend,
                "int inst_hf(friend_ns::Box b) {\n    return probe<T>(b);",
                "int inst_hf(friend_ns::Box b) {\n    return ",
                RefRole::Expr,
            );
            let cert = dependent_site_respell_admissible(
                &session,
                s_inst,
                DependentRespellSpelling::rooted(&q),
                TemplateIdObserver::CXX20,
            )
            .unwrap();
            assert_eq!(cert.adl_scope, AdlScope::RecordedRows);
            assert_eq!(cert.verified_rows.len(), 1);
        });

        // Twin 4: inline-namespace candidate, incomplete forward-declared
        // class, and uninstantiated class template specialization all refuse
        // AllInstantiations (yielding NoRecordedRows when uninstantiated).
        parse_dep(compat, "-std=c++20", src_hazards, |fe| {
            let openings = openings_named(fe, "legacy");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[openings[0]],
                new_root,
                &[],
            )
            .unwrap();
            let q = syms(fe, &["acme"]);

            for (needle, label) in [
                ("probe<T>(x)", "inline_assoc"),
                ("probe_inc<T>(p)", "incomplete_class"),
                ("probe_spec<T>(p)", "uninst_spec"),
            ] {
                let s = dep_ref_at(fe, src_hazards, needle, "", RefRole::Expr);
                assert_eq!(
                    dependent_site_respell_admissible(
                        &session,
                        s,
                        DependentRespellSpelling::rooted(&q),
                        TemplateIdObserver::CXX20,
                    ),
                    Err(R::NoRecordedRows),
                    "compat={compat} {label}: must not certify AllInstantiations"
                );
            }
        });
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn attack_qualified_lookup_differs_extra_inline_udir_ambiguous_member() {
    // 1. Extra overload already in existing destination namespace (or its
    //    inline namespace) -> refuses GainedExisting / Gained.
    let src_existing = "\
namespace existing_dest {
  template <class T> int work() { return 99; }
}
namespace existing_inline {
  inline namespace v2 {
    template <class T> int work() { return 88; }
  }
}
namespace bonus {
  template <class T> int work() { return 77; }
}
namespace via_udir {
  using namespace bonus;
}
namespace ambig_a { int work = 1; }
namespace ambig_b { int work = 2; }
namespace ambig_ns {
  using namespace ambig_a;
  using namespace ambig_b;
}
namespace legacy {
  template <class T> int work() { return 1; }
}
namespace caller {
  using legacy::work;
  template <class T>
  int go() {
    return work<T>();
  }
}
";

    // 2. Class template member lookup -> refuses NotASite.
    let src_member = "\
namespace legacy {
  void helper(int);
  template <class T>
  struct Box {
    void helper(double);
    void helper(int);
    void run(T x) { helper(x); }
  };
}
";

    // 3. Unqualified Def has TWO overloads (`pick(double)` retained and
    //    `pick(int)` moved), while `::acme::pick` drops `pick(double)` ->
    //    NOT AllInstantiations!
    let src_lost_def = "\
namespace legacy {
  template <class T> int pick(double) { return 2; }
  template <class T> int pick(int) { return 1; }
}
namespace legacy {
  template <class T>
  int uninst_pick() {
    return pick<T>(1);
  }
  template <class T>
  int inst_pick() {
    return pick<T>(1);
  }
}
int main() { return legacy::inst_pick<int>() == 1 ? 0 : 1; }
";

    for compat in [19u8, 22] {
        parse_dep(compat, "-std=c++20", src_existing, |fe| {
            let legacy_ns = ns(fe.ast, &["legacy"]);
            let dest_sym = fe.ast.symbols().intern("existing_dest");
            let dest_path = [dest_sym];
            let cf_exist = NsCounterfactual {
                rename_ns: &[(legacy_ns, &dest_path)],
                ..NsCounterfactual::NONE
            };
            let s_exist = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf_exist);
            let site = dep_ref_at(fe, src_existing, "work<T>()", "", RefRole::Expr);

            let q_dest = syms(fe, &["existing_dest"]);
            assert!(
                matches!(
                    dependent_site_respell_admissible(
                        &s_exist,
                        site,
                        DependentRespellSpelling::rooted(&q_dest),
                        TemplateIdObserver::CXX20,
                    ),
                    Err(R::GainedExisting { .. })
                ),
                "expected GainedExisting when merging into existing_dest"
            );

            // Inline namespace sibling in existing_inline.
            let inline_sym = fe.ast.symbols().intern("existing_inline");
            let inline_path = [inline_sym];
            let cf_inline = NsCounterfactual {
                rename_ns: &[(legacy_ns, &inline_path)],
                ..NsCounterfactual::NONE
            };
            let s_inline = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf_inline);
            let q_inline = syms(fe, &["existing_inline"]);
            assert!(
                matches!(
                    dependent_site_respell_admissible(
                        &s_inline,
                        site,
                        DependentRespellSpelling::rooted(&q_inline),
                        TemplateIdObserver::CXX20,
                    ),
                    Err(R::GainedExisting { .. })
                ),
                "expected GainedExisting from inline namespace sibling"
            );

            // Using-directive target in plain view finds bonus::work (gained!).
            let s_plain =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let q_udir = syms(fe, &["via_udir"]);
            assert!(
                matches!(
                    dependent_site_respell_admissible(
                        &s_plain,
                        site,
                        DependentRespellSpelling::rooted(&q_udir),
                        TemplateIdObserver::CXX20,
                    ),
                    Err(R::Gained { .. })
                ),
                "expected Gained for using-directive target"
            );

            // Ambiguous / non-function lookup refuses ShapeChanged.
            let q_ambig = syms(fe, &["ambig_ns"]);
            assert!(
                matches!(
                    dependent_site_respell_admissible(
                        &s_plain,
                        site,
                        DependentRespellSpelling::rooted(&q_ambig),
                        TemplateIdObserver::CXX20,
                    ),
                    Err(R::ShapeChanged { decl: None, .. })
                ),
                "expected ShapeChanged for ambiguous lookup"
            );
        });

        // Member call inside class template refuses NotASite.
        parse_dep(compat, "-std=c++20", src_member, |fe| {
            let s =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let site = dep_ref_at(fe, src_member, "helper(x)", "", RefRole::Expr);
            let q = syms(fe, &["legacy"]);
            assert_eq!(
                dependent_site_respell_admissible(
                    &s,
                    site,
                    DependentRespellSpelling::rooted(&q),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::NoEvidence(N::NotASite))
            );
        });

        // Dropped overload from Def prevents AllInstantiations.
        parse_dep(compat, "-std=c++20", src_lost_def, |fe| {
            let openings = openings_named(fe, "legacy");
            let s = cut_two(
                fe,
                src_lost_def,
                openings[0],
                "template <class T> int pick(int)",
                SplitSide::Retained,
                SplitSide::Moved,
                "acme",
            );
            let q = syms(fe, &["acme"]);

            let s_uninst = dep_ref_at(
                fe,
                src_lost_def,
                "uninst_pick() {\n    return pick<T>(1);",
                "uninst_pick() {\n    return ",
                RefRole::Expr,
            );
            assert_eq!(
                dependent_site_respell_admissible(
                    &s,
                    s_uninst,
                    DependentRespellSpelling::rooted(&q),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::NoRecordedRows)
            );

            let s_inst = dep_ref_at(
                fe,
                src_lost_def,
                "int inst_pick() {\n    return pick<T>(1);",
                "int inst_pick() {\n    return ",
                RefRole::Expr,
            );
            let cert = dependent_site_respell_admissible(
                &s,
                s_inst,
                DependentRespellSpelling::rooted(&q),
                TemplateIdObserver::CXX20,
            )
            .unwrap();
            assert_eq!(cert.adl_scope, AdlScope::RecordedRows);
            assert_eq!(cert.lost_definition.len(), 1);
            assert_eq!(cert.verified_rows.len(), 1);
        });
    }
}

#[test]
fn attack_recorded_rows_compares_decl_identity_not_spelled_name() {
    let src = "\
namespace ns1 {
  int f(int x) { return x + 10; }
}
namespace ns2 {
  int f(int x) { return x + 20; }
}
namespace caller {
  using ns1::f;
  template <class T>
  int run(T x) {
    return f(x);
  }
}
int main() { return caller::run(1) == 11 ? 0 : 1; }
";
    let wrong_edit = "\
namespace ns1 {
  int f(int x) { return x + 10; }
}
namespace ns2 {
  int f(int x) { return x + 20; }
}
namespace caller {
  using ns1::f;
  template <class T>
  int run(T x) {
    return ::ns2::f(x);
  }
}
int main() { return caller::run(1) == 11 ? 0 : 1; }
";

    for compat in [19u8, 22] {
        parse_dep(compat, "-std=c++20", src, |fe| {
            let s =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let site = dep_ref_at(fe, src, "f(x)", "", RefRole::Expr);

            // ::ns2::f has the exact same spelled name and signature, but a
            // different canonical DeclId -> must refuse SelectedLost!
            let q_ns2 = syms(fe, &["ns2"]);
            let res = dependent_site_respell_admissible(
                &s,
                site,
                DependentRespellSpelling::rooted(&q_ns2),
                TemplateIdObserver::CXX20,
            );
            assert!(
                matches!(res, Err(R::SelectedLost { .. })),
                "expected SelectedLost for same-named function in ns2, got {res:?}"
            );

            // Positive control: ::ns1::f matches the exact selected DeclId!
            let q_ns1 = syms(fe, &["ns1"]);
            let cert = dependent_site_respell_admissible(
                &s,
                site,
                DependentRespellSpelling::rooted(&q_ns1),
                TemplateIdObserver::CXX20,
            )
            .unwrap();
            assert_eq!(cert.adl_scope, AdlScope::RecordedRows);
            assert_eq!(cert.verified_rows.len(), 1);
        });

        // Non-vacuity: applying the refused ::ns2::f edit changes runtime exit code!
        if let (Some(orig_code), Some(bad_code)) = (
            clang_run(compat, "-std=c++20", "decl_id_orig", src),
            clang_run(compat, "-std=c++20", "decl_id_bad", wrong_edit),
        ) {
            assert_eq!(orig_code, 0);
            assert_ne!(bad_code, 0, "clang++-{compat}: wrong edit must change behavior");
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn attack_operator_unqualified_macro_shadow_using_defaults_and_failed_row() {
    // 1. Operator site, unqualified spelling, active macro, template param
    //    shadow, and valid rooted override.
    let src_misc = "\
namespace legacy {
  struct Val {};
  Val operator+(Val, Val);
  template <class T> int ping() { return 1; }
}
#define BAD_MACRO 123
namespace legacy {
  template <class T>
  T add_op(T a, T b) { return a + b; }
  template <class T>
  T add_op_fn_id(T a, T b) { return operator+(a, b); }
  template <class acme>
  int shadowed() { return ping<acme>(); }
}
";

    // 2. Later using-declaration in an associated namespace of a Fixed-reach
    //    call prevents AllInstantiations.
    let src_later_using = "\
namespace ext { int f(int); }
namespace assoc_ns { struct Tag {}; }
namespace legacy {
  template <class T> int f(assoc_ns::Tag) { return 1; }
}
namespace legacy {
  template <class T>
  int call_tag(assoc_ns::Tag t) { return f<T>(t); }
}
namespace assoc_ns {
  using ext::f;
}
";

    // 3. Default argument added after `using D::f;` makes switching from
    //    `UsingShadow` to direct `::acme::D::f` unsound -> refuses!
    let src_using_default = "\
namespace legacy {
  namespace D {
    void def_fn(int x, int y);
  }
}
namespace caller {
  using legacy::D::def_fn;
  template <class T>
  void run(T x) { def_fn(x, 1); }
}
namespace legacy {
  namespace D {
    void def_fn(int x, int y = 2);
  }
}
void inst() { caller::run(1); }
";

    // 4. Scattered `extern "C"` declarations with distinct default arguments.
    let src_scattered = "\
namespace a {
  extern \"C\" int c_fn(int x, int y = 1);
}
namespace b {
  extern \"C\" int c_fn(int x, int y = 2);
}
namespace a {
  template <class T>
  int call_c(T x) { return c_fn(x); }
}
int inst() { return a::call_c(1); }
";

    // 5. Failed resolution row (ambiguous call in SFINAE): qualifying drops an
    //    overload and narrows the failure -> refuses FailedResolutionNarrowed!
    let src_failed = "\
namespace legacy {
  int amb(long) { return 1; }
}
namespace legacy {
  int amb(double) { return 2; }
  template <class T, class = decltype(amb(T{}))>
  int probe_sfinae(int) { return 1; }
  template <class T>
  int probe_sfinae(...) { return 0; }
}
int main() { return legacy::probe_sfinae<int>(0); }
";

    for compat in [19u8, 22] {
        parse_dep(compat, "-std=c++20", src_misc, |fe| {
            let openings = openings_named(fe, "legacy");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[openings[0]],
                new_root,
                &[],
            )
            .unwrap();
            let q_acme = syms(fe, &["acme"]);

            // Operator site (both infix `a + b` and operator-function-id
            // `operator+(a, b)`) MUST refuse NotASite.
            let op_site = dep_ref_at(fe, src_misc, "a + b", "a ", RefRole::Operator);
            assert_eq!(
                dependent_site_respell_admissible(
                    &session,
                    op_site,
                    DependentRespellSpelling::rooted(&q_acme),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::NoEvidence(N::NotASite))
            );
            let op_fn_site = dep_ref_at(fe, src_misc, "operator+(a, b)", "", RefRole::Expr);
            assert_eq!(
                dependent_site_respell_admissible(
                    &session,
                    op_fn_site,
                    DependentRespellSpelling::rooted(&q_acme),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::NoEvidence(N::NotASite))
            );

            // Unqualified planned spelling MUST refuse InvalidSpelling(UnsupportedForm).
            let ping_site = dep_ref_at(fe, src_misc, "ping<acme>()", "", RefRole::Expr);
            assert_eq!(
                dependent_site_respell_admissible(
                    &session,
                    ping_site,
                    DependentRespellSpelling::new(&[], false),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::InvalidSpelling(RequalReason::UnsupportedForm))
            );

            // Keyword as qualifier component MUST refuse InvalidSpelling(UnsupportedForm).
            let q_kw = syms(fe, &["return"]);
            assert_eq!(
                dependent_site_respell_admissible(
                    &session,
                    ping_site,
                    DependentRespellSpelling::rooted(&q_kw),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::InvalidSpelling(RequalReason::UnsupportedForm))
            );

            // Active macro as qualifier component MUST refuse QualifierIsMacro.
            let q_macro = syms(fe, &["BAD_MACRO"]);
            assert_eq!(
                dependent_site_respell_admissible(
                    &session,
                    ping_site,
                    DependentRespellSpelling::rooted(&q_macro),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::InvalidSpelling(RequalReason::QualifierIsMacro(q_macro[0])))
            );

            // Unrooted `acme::ping<acme>()` is shadowed by template param `acme`!
            assert_eq!(
                dependent_site_respell_admissible(
                    &session,
                    ping_site,
                    DependentRespellSpelling::unrooted(&q_acme),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::InvalidSpelling(RequalReason::QualifierUnstable))
            );

            // Rooted `::acme::ping<acme>()` bypasses template param `acme` and
            // certifies AllInstantiations!
            let cert = dependent_site_respell_admissible(
                &session,
                ping_site,
                DependentRespellSpelling::rooted(&q_acme),
                TemplateIdObserver::CXX20,
            )
            .unwrap();
            assert_eq!(cert.adl_scope, AdlScope::AllInstantiations);
        });

        // Later using-declaration in fixed associated namespace blocks AllInstantiations.
        parse_dep(compat, "-std=c++20", src_later_using, |fe| {
            let openings = openings_named(fe, "legacy");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[openings[0]],
                new_root,
                &[],
            )
            .unwrap();
            let site = dep_ref_at(fe, src_later_using, "f<T>(t)", "", RefRole::Expr);
            let q = syms(fe, &["acme"]);
            assert_eq!(
                dependent_site_respell_admissible(
                    &session,
                    site,
                    DependentRespellSpelling::rooted(&q),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::NoRecordedRows)
            );
        });

        // Default argument after `using D::def_fn;` refuses QualifierUnstable.
        parse_dep(compat, "-std=c++20", src_using_default, |fe| {
            let openings = openings_named(fe, "legacy");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &openings,
                new_root,
                &[],
            )
            .unwrap();
            let site = dep_ref_at(fe, src_using_default, "def_fn(x, 1)", "", RefRole::Expr);
            let q = syms(fe, &["acme", "D"]);
            assert_eq!(
                dependent_site_respell_admissible(
                    &session,
                    site,
                    DependentRespellSpelling::rooted(&q),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::InvalidSpelling(RequalReason::QualifierUnstable))
            );
        });

        // Scattered `extern "C"` declarations with distinct default arguments.
        parse_dep(compat, "-std=c++20", src_scattered, |fe| {
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let site = dep_ref_at(fe, src_scattered, "c_fn(x)", "", RefRole::Expr);
            let q_b = syms(fe, &["b"]);
            assert_eq!(
                dependent_site_respell_admissible(
                    &session,
                    site,
                    DependentRespellSpelling::rooted(&q_b),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::InvalidSpelling(RequalReason::QualifierUnstable))
            );
            let q_a = syms(fe, &["a"]);
            let cert = dependent_site_respell_admissible(
                &session,
                site,
                DependentRespellSpelling::rooted(&q_a),
                TemplateIdObserver::CXX20,
            )
            .unwrap();
            assert_eq!(cert.adl_scope, AdlScope::RecordedRows);
        });

        // Failed resolution row (held by mangled type in decltype default arg
        // refuses DependentName; let's also test body-only failed row? Note
        // decltype in template param is held by mangled type, which refuses
        // InvalidSpelling(DependentName) first!).
        parse_dep(compat, "-std=c++20", src_failed, |fe| {
            let openings = openings_named(fe, "legacy");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[openings[0]],
                new_root,
                &[],
            )
            .unwrap();
            let site = dep_ref_at(fe, src_failed, "amb(T{})", "", RefRole::Expr);
            let q = syms(fe, &["acme"]);
            let res = dependent_site_respell_admissible(
                &session,
                site,
                DependentRespellSpelling::rooted(&q),
                TemplateIdObserver::CXX20,
            );
            assert!(res.is_err(), "expected refusal on SFINAE failure site, got {res:?}");
        });
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn additional_soundness_controls_adl_selected_using_default_targ_and_failed_narrow() {
    // 1. ADL-only selected row (not in Def) qualified to its moved namespace
    //    certifies RecordedRows; hidden-friend-selected row refuses SelectedLost.
    let src_adl = "\
namespace adl_ns {
  struct Tag {};
  int adl_fn(Tag) { return 42; }
}
namespace hf_ns {
  struct Box {
    friend int hf_fn(Box) { return 7; }
  };
}
namespace caller {
  template <class T> int call_adl(T x) { return adl_fn(x); }
  template <class T> int call_hf(T x) { return hf_fn(x); }
}
int main() {
  return caller::call_adl(adl_ns::Tag{}) + caller::call_hf(hf_ns::Box{}) == 49 ? 0 : 1;
}
";
    let edited_adl = "\
namespace acme {
  struct Tag {};
  int adl_fn(Tag) { return 42; }
}
namespace hf_ns {
  struct Box {
    friend int hf_fn(Box) { return 7; }
  };
}
namespace caller {
  template <class T> int call_adl(T x) { return ::acme::adl_fn(x); }
  template <class T> int call_hf(T x) { return hf_fn(x); }
}
int main() {
  return caller::call_adl(acme::Tag{}) + caller::call_hf(hf_ns::Box{}) == 49 ? 0 : 1;
}
";

    // 2. `using D::Mask;` with NO default args -> `::acme::D::Mask` certifies
    //    AllInstantiations; `using D::ft;` WITH a default template arg ->
    //    refuses QualifierUnstable!
    let src_using = "\
namespace legacy {
  namespace D {
    template <class E> unsigned long mask_fn() { return 1; }
    template <class E, class U> unsigned long def_targ_fn() { return 2; }
  }
}
namespace caller {
  using legacy::D::mask_fn;
  using legacy::D::def_targ_fn;
  template <class E> unsigned long use_mask() { return mask_fn<E>(); }
  template <class E> unsigned long use_dt() { return def_targ_fn<E, int>(); }
}
namespace legacy {
  namespace D {
    template <class E, class U = double> unsigned long def_targ_fn();
  }
}
";

    // 3. Global-scope rooted spelling `::top_fn<T>()` (`qualifier: &[], rooted: true`).
    let src_global = "\
template <class T> int top_fn() { return 3; }
namespace caller {
  template <class T> int call_top() { return top_fn<T>(); }
}
";

    // 4. Requirement inside a concept: changing the spelling alters atomic
    //    constraint / mangled identity -> refuses InvalidSpelling(DependentName)!
    let src_concept_fail = "\
namespace legacy {
  int amb(long);
}
namespace legacy {
  int amb(double);
  template <class T>
  concept CanAmb = requires(T x) { amb(x); };
  static_assert(!CanAmb<int>);
}
";

    for compat in [19u8, 22] {
        parse_dep(compat, "-std=c++20", src_adl, |fe| {
            let adl_openings = openings_named(fe, "adl_ns");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &adl_openings,
                new_root,
                &[],
            )
            .unwrap();

            let s_adl = dep_ref_at(fe, src_adl, "adl_fn(x)", "", RefRole::Expr);
            let q_acme = syms(fe, &["acme"]);
            let cert = dependent_site_respell_admissible(
                &session,
                s_adl,
                DependentRespellSpelling::rooted(&q_acme),
                TemplateIdObserver::CXX20,
            )
            .unwrap();
            assert_eq!(cert.adl_scope, AdlScope::RecordedRows);
            assert_eq!(cert.verified_rows.len(), 1);
            assert_eq!(cert.qualified.len(), 1);

            // Hidden friend cannot be found by qualified lookup -> SelectedLost!
            let s_hf = dep_ref_at(fe, src_adl, "hf_fn(x)", "", RefRole::Expr);
            let q_hf = syms(fe, &["hf_ns"]);
            let res_hf = dependent_site_respell_admissible(
                &session,
                s_hf,
                DependentRespellSpelling::rooted(&q_hf),
                TemplateIdObserver::CXX20,
            );
            assert!(
                matches!(res_hf, Err(R::SelectedLost { .. })),
                "expected SelectedLost for hidden friend, got {res_hf:?}"
            );
        });
        assert_clang_and_kiln_match(compat, "-std=c++20", "adl_sel", src_adl, edited_adl);

        parse_dep(compat, "-std=c++20", src_using, |fe| {
            let openings = openings_named(fe, "legacy");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &openings,
                new_root,
                &[],
            )
            .unwrap();
            let q = syms(fe, &["acme", "D"]);

            let s_mask = dep_ref_at(fe, src_using, "mask_fn<E>()", "", RefRole::Expr);
            let cert = dependent_site_respell_admissible(
                &session,
                s_mask,
                DependentRespellSpelling::rooted(&q),
                TemplateIdObserver::CXX20,
            )
            .unwrap();
            assert_eq!(cert.adl_scope, AdlScope::AllInstantiations);

            let s_dt = dep_ref_at(fe, src_using, "def_targ_fn<E, int>()", "", RefRole::Expr);
            assert_eq!(
                dependent_site_respell_admissible(
                    &session,
                    s_dt,
                    DependentRespellSpelling::rooted(&q),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::InvalidSpelling(RequalReason::QualifierUnstable))
            );
        });

        parse_dep(compat, "-std=c++20", src_global, |fe| {
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let s_top = dep_ref_at(fe, src_global, "top_fn<T>()", "", RefRole::Expr);
            let cert = dependent_site_respell_admissible(
                &session,
                s_top,
                DependentRespellSpelling::rooted(&[]),
                TemplateIdObserver::CXX20,
            )
            .unwrap();
            assert_eq!(cert.adl_scope, AdlScope::AllInstantiations);
            assert_eq!(cert.qualified.len(), 1);
        });

        parse_dep(compat, "-std=c++20", src_concept_fail, |fe| {
            let openings = openings_named(fe, "legacy");
            let new_root = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[openings[0]],
                new_root,
                &[],
            )
            .unwrap();
            let site = dep_ref_at(fe, src_concept_fail, "amb(x)", "", RefRole::Expr);
            let q = syms(fe, &["acme"]);
            assert_eq!(
                dependent_site_respell_admissible(
                    &session,
                    site,
                    DependentRespellSpelling::rooted(&q),
                    TemplateIdObserver::CXX20,
                ),
                Err(R::InvalidSpelling(RequalReason::DependentName))
            );
        });
    }
}

/// `[temp.over.link]/6`: a name in a class template's head is respelled in
/// every member definition that repeats the head, so the planned spelling is
/// checked at each of them, whichever of them is asked.
#[test]
fn class_head_copies_are_respelled_together() {
    let program = |root: &str, class: &str, copy: &str, between: &str| {
        format!(
            "\
namespace {root} {{ template <class T> constexpr bool h() {{ return true; }} }}
namespace legacy {{
template <class T> requires (&{class}h<T> != nullptr)
struct G {{ int m(); }};
}}
{between}namespace legacy {{
template <class T> requires (&{copy}h<T> != nullptr)
int G<T>::m() {{ return 4; }}
}}
int main() {{ return legacy::G<int>{{}}.m(); }}
"
        )
    };
    let plain = program("legacy", "", "", "");
    // `acme` is a macro at the member's definition, and not at the class.
    let with_macro = program("legacy", "", "", "#define acme legacy\n");
    for compat in [19u8, 22] {
        for (src, macro_at_copy) in [(&plain, false), (&with_macro, true)] {
            parse_dep(compat, "-std=c++20", src, |fe| {
                let openings = openings_named(fe, "legacy");
                let acme = fe.ast.symbols().intern("acme");
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[openings[0]],
                    acme,
                    &[],
                )
                .unwrap();
                for after in ["struct G", "int G<T>::m()"] {
                    let head = src[..src.find(after).unwrap()].rfind("template").unwrap();
                    let site = dep_ref_at(
                        fe,
                        src,
                        &src[head..],
                        "template <class T> requires (&",
                        RefRole::Expr,
                    );
                    let answer = dependent_site_respell_admissible(
                        &session,
                        site,
                        DependentRespellSpelling::rooted(&[acme]),
                        TemplateIdObserver::CXX20,
                    );
                    if macro_at_copy {
                        assert_eq!(
                            answer,
                            Err(R::InvalidSpelling(RequalReason::QualifierIsMacro(acme))),
                            "compat={compat} {after}"
                        );
                    } else {
                        let cert =
                            answer.unwrap_or_else(|e| panic!("compat={compat} {after}: {e:?}"));
                        assert_eq!(cert.qualified.len(), 1);
                    }
                }
            });
        }
        let edited = program("acme", "::acme::", "::acme::", "");
        assert_clang_and_kiln_match(compat, "-std=c++20", "class_head_copies", &plain, &edited);
        let one_copy = program("acme", "::acme::", "", "");
        clang_must_reject(compat, "-std=c++20", "class_head_one_copy", &one_copy);
    }
}
