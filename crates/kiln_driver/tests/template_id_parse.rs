//! Keys-only written template-id recognition records, PCH/BMI carry, and
//! `template_id_parse_admissible` (`spec/ast.md` §18.18).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use kiln_ast::Ast;
use kiln_ast::DeclId;
use kiln_ast::ns_lookup::{NsCounterfactual, SplitSide};
use kiln_ast::written_refs::{
    AssumedTemplateLookup, RouteKind, TemplateDeclKind, TemplateIdContext,
    TemplateIdRecognitionBasis, WrittenRefId,
};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    AddedUsingDirective, OpeningWrapSegment, RequalSession, TemplateIdObserver,
    TemplateIdParseRefusal, template_id_parse_admissible,
};
use kiln_lex::Std;
use kiln_source::Loc;

use TemplateIdParseRefusal as R;

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir()
            .join(format!("kiln-tid-parse-{tag}-{}-{serial}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, text).unwrap();
        p
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn parse_with(
    dir: &ScratchDir,
    compat: &str,
    std_flag: &str,
    keys: bool,
    src: &str,
    check: impl FnOnce(&FrontEnd<'_, '_>) + Send,
) {
    let path = dir.write(&format!("unit-{compat}.cpp"), src);
    let args = vec![
        std_flag.to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_string_lossy().into_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = keys;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.record_lookups = true;
    let report = run_front_end("kiln++", &args, opts, |fe| check(fe)).unwrap();
    assert_eq!(report.errors, 0, "compat={compat} {std_flag}: {:?}", report.first_error);
    assert!(report.value.is_some());
}

fn loc_in(fe: &FrontEnd<'_, '_>, src: &str, needle: &str, prefix: &str) -> Loc {
    let offset = u32::try_from(
        src.find(needle).unwrap_or_else(|| panic!("missing {needle:?}")) + prefix.len(),
    )
    .unwrap();
    fe.sm.loc(fe.main_file.unwrap(), offset)
}

fn ref_at(fe: &FrontEnd<'_, '_>, src: &str, needle: &str, prefix: &str) -> WrittenRefId {
    let target = loc_in(fe, src, needle, prefix);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            let lo = fe.sm.expansion_loc(r.range.lo);
            (fe.sm.offset_of(lo) == fe.sm.offset_of(target)).then_some(id)
        })
        .unwrap_or_else(|| panic!("missing written ref for {needle:?}"))
}

fn opening(fe: &FrontEnd<'_, '_>, name: &str) -> DeclId {
    fe.ast
        .namespace_defs()
        .find(|n| {
            let Some((id, _)) = fe.sm.offset_of(n.namespace_kw) else { return false };
            Path::new(fe.sm.file_name(id)).file_name().is_some()
                && fe
                    .ast
                    .decls
                    .get(n.decl)
                    .name()
                    .as_ident()
                    .is_some_and(|s| fe.ast.symbols().as_str(s) == name)
        })
        .unwrap_or_else(|| panic!("missing namespace opening {name:?}"))
        .decl
}

#[allow(clippy::too_many_arguments, reason = "test helper building a two-segment namespace split")]
fn cut_two_segments<'a>(
    fe: &'a FrontEnd<'a, '_>,
    src: &str,
    ns_name: &str,
    cut_needle: &str,
    first_side: SplitSide,
    second_side: SplitSide,
    new_root: &str,
    added: &[AddedUsingDirective<'_>],
) -> RequalSession<'a, 'static> {
    let op = opening(fe, ns_name);
    let cut = loc_in(fe, src, cut_needle, "");
    let segments = [
        OpeningWrapSegment { opening: op, start: None, end: Some(cut), side: first_side },
        OpeningWrapSegment { opening: op, start: Some(cut), end: None, side: second_side },
    ];
    let root_sym = fe.ast.symbols().intern(new_root);
    RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[op],
        &segments,
        root_sym,
        added,
    )
    .unwrap()
}

fn clang_compile_and_run(
    dir: &ScratchDir,
    compat: &str,
    std_flag: &str,
    name: &str,
    program: &str,
) -> Option<i32> {
    clang_compile_and_run_extra(dir, compat, std_flag, &[], name, program)
}

fn clang_compile_and_run_extra(
    dir: &ScratchDir,
    compat: &str,
    std_flag: &str,
    extra: &[&str],
    name: &str,
    program: &str,
) -> Option<i32> {
    let path = dir.write(&format!("{name}-{compat}.cpp"), program);
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let out = match Command::new(&compiler)
        .arg(std_flag)
        .args(extra)
        .arg("-o")
        .arg(&exe)
        .arg(&path)
        .output()
    {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => panic!("{compiler} {name}: {e}"),
    };
    let diag = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{compiler} {std_flag} {name} failed:\n{diag}\n{program}");
    Some(Command::new(&exe).status().unwrap().code().unwrap_or(-1))
}

fn clang_must_fail(
    dir: &ScratchDir,
    compat: &str,
    std_flag: &str,
    extra: &[&str],
    name: &str,
    program: &str,
) {
    let path = dir.write(&format!("{name}-{compat}-fail.cpp"), program);
    let compiler = format!("clang++-{compat}");
    let out = match Command::new(&compiler)
        .arg(std_flag)
        .args(extra)
        .arg("-fsyntax-only")
        .arg(&path)
        .output()
    {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("{compiler} {name}: {e}"),
    };
    assert!(
        !out.status.success(),
        "{compiler} {std_flag} {name} unexpectedly succeeded:\n{program}"
    );
}

#[test]
fn keys_off_records_nothing_and_refuses_query() {
    let dir = ScratchDir::new("keys-off");
    let src = "\
namespace legacy {
template <typename T>
T read(const void*) { return T{}; }
template <typename T>
T readNext(const void* p) { return read<T>(p); }
}
";
    for compat in ["19", "22"] {
        parse_with(&dir, compat, "-std=c++20", false, src, |fe| {
            assert!(fe.ast.written_refs.template_id_recognitions().is_empty());
            assert!(fe.ast.written_refs.template_ids_mem_row().is_none());
            let id = ref_at(fe, src, "read<T>(p)", "");
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX20),
                Err(R::NoEvidence)
            );
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX17),
                Err(R::NoEvidence)
            );
        });
    }
}

#[test]
#[allow(clippy::too_many_lines, reason = "end-to-end compat 19/22 clang oracle test")]
fn read_next_split_refuses_cxx17_certifies_cxx20_with_clang_oracles() {
    let dir = ScratchDir::new("read-next");
    let src = "\
namespace legacy {
enum class endianness { little, big };
template <typename T, int Align>
T read(const void*, endianness e) {
  return static_cast<T>(Align + (e == endianness::little ? 10 : 20));
}
// CUT
template <typename value_type, int alignment>
value_type readNext(const void* memory, endianness e) {
  return read<value_type, alignment>(memory, e);
}
}
";
    let edited = "\
namespace legacy {
enum class endianness { little, big };
template <typename T, int Align>
T read(const void*, endianness e) {
  return static_cast<T>(Align + (e == endianness::little ? 10 : 20));
}
}
namespace modern {
template <typename value_type, int alignment>
value_type readNext(const void* memory, legacy::endianness e) {
  return read<value_type, alignment>(memory, e);
}
}
int main() {
  return modern::readNext<int, 4>(nullptr, legacy::endianness::little) == 14 ? 0 : 1;
}
";
    // Also check the non-template-overload variant where clang rejects C++17
    // unconditionally without needing -pedantic-errors: global `int read(int)`
    // was hidden by `legacy::read`, and becomes visible after moving to `modern`.
    let src_with_nontemplate = "\
int read(int x) { return x; }
namespace legacy {
enum class endianness { little, big };
template <typename T, int Align>
T read(const void*, endianness e) {
  return static_cast<T>(Align + (e == endianness::little ? 10 : 20));
}
// CUT
template <typename value_type, int alignment>
value_type readNext(const void* memory, endianness e) {
  return read<value_type, alignment>(memory, e);
}
}
";
    let edited_with_nontemplate = "\
int read(int x) { return x; }
namespace legacy {
enum class endianness { little, big };
template <typename T, int Align>
T read(const void*, endianness e) {
  return static_cast<T>(Align + (e == endianness::little ? 10 : 20));
}
}
namespace modern {
template <typename value_type, int alignment>
value_type readNext(const void* memory, legacy::endianness e) {
  return read<value_type, alignment>(memory, e);
}
}
int main() {
  return modern::readNext<int, 4>(nullptr, legacy::endianness::little) == 14 ? 0 : 1;
}
";
    for compat in ["19", "22"] {
        parse_with(&dir, compat, "-std=c++20", true, src, |fe| {
            let id = ref_at(fe, src, "read<value_type, alignment>(memory, e)", "");
            let rec = fe
                .ast
                .written_refs
                .template_id_recognition(id)
                .expect("template-id recognition recorded");
            assert_eq!(rec.context, TemplateIdContext::Expr);
            assert!(!rec.is_qualified());
            assert!(rec.is_followed_by_lparen());
            assert!(rec.langle.is_valid() && rec.rangle.is_valid());
            assert!(matches!(
                rec.basis,
                TemplateIdRecognitionBasis::LookupFoundTemplate {
                    kind: TemplateDeclKind::Function,
                    ..
                }
            ));
            assert!(!fe.ast.written_refs.template_id_found_templates(rec).is_empty());

            let session = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
                &[],
            );
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX11),
                Err(R::RequiresCxx20AssumedTemplate)
            );
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX14),
                Err(R::RequiresCxx20AssumedTemplate)
            );
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX17),
                Err(R::RequiresCxx20AssumedTemplate)
            );
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX20),
                Ok(())
            );
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX23),
                Ok(())
            );
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX26),
                Ok(())
            );
        });

        parse_with(&dir, compat, "-std=c++20", true, src_with_nontemplate, |fe| {
            let id = ref_at(fe, src_with_nontemplate, "read<value_type, alignment>(memory, e)", "");
            let session = cut_two_segments(
                fe,
                src_with_nontemplate,
                "legacy",
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
                &[],
            );
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX17),
                Err(R::RequiresCxx20AssumedTemplate)
            );
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX20),
                Ok(())
            );
        });

        // Clang oracles on edited units.
        clang_must_fail(&dir, compat, "-std=c++17", &["-pedantic-errors"], "read-next-17", edited);
        clang_must_fail(
            &dir,
            compat,
            "-std=c++17",
            &[],
            "read-next-nontempl-17",
            edited_with_nontemplate,
        );
        if let Some(code) =
            clang_compile_and_run(&dir, compat, "-std=c++20", "read-next-20", edited)
        {
            assert_eq!(code, 0);
        }
        if let Some(code) = clang_compile_and_run(
            &dir,
            compat,
            "-std=c++20",
            "read-next-nontempl-20",
            edited_with_nontemplate,
        ) {
            assert_eq!(code, 0);
        }
    }
}

#[test]
fn cxx20_shadowed_by_variable_type_or_enumerator_refuses_both_modes() {
    let dir = ScratchDir::new("shadow");
    let cases =
        [("var", "int read = 0;"), ("type", "struct read {};"), ("enum", "enum E { read = 1 };")];
    for (tag, shadow_decl) in cases {
        let src = format!(
            "\
{shadow_decl}
namespace legacy {{
enum class endianness {{ little, big }};
template <typename T, int Align>
T read(const void*, endianness) {{ return static_cast<T>(Align); }}
// CUT
template <typename value_type, int alignment>
value_type readNext(const void* memory, endianness e) {{
  return read<value_type, alignment>(memory, e);
}}
}}
"
        );
        let edited = format!(
            "\
{shadow_decl}
namespace legacy {{
enum class endianness {{ little, big }};
template <typename T, int Align>
T read(const void*, endianness) {{ return static_cast<T>(Align); }}
}}
namespace modern {{
template <typename value_type, int alignment>
value_type readNext(const void* memory, legacy::endianness e) {{
  return read<value_type, alignment>(memory, e);
}}
}}
int main() {{
  return modern::readNext<int, 4>(nullptr, legacy::endianness::little);
}}
"
        );
        for compat in ["19", "22"] {
            parse_with(&dir, compat, "-std=c++20", true, &src, |fe| {
                let id = ref_at(fe, &src, "read<value_type, alignment>(memory, e)", "");
                let session = cut_two_segments(
                    fe,
                    &src,
                    "legacy",
                    "// CUT",
                    SplitSide::Retained,
                    SplitSide::Moved,
                    "modern",
                    &[],
                );
                assert_eq!(
                    template_id_parse_admissible(&session, id, TemplateIdObserver::CXX17),
                    Err(R::ShadowedByNonTemplate),
                    "{tag} compat={compat} cxx17"
                );
                assert_eq!(
                    template_id_parse_admissible(&session, id, TemplateIdObserver::CXX20),
                    Err(R::ShadowedByNonTemplate),
                    "{tag} compat={compat} cxx20"
                );
            });
            clang_must_fail(&dir, compat, "-std=c++17", &[], &format!("shadow-{tag}-17"), &edited);
            clang_must_fail(&dir, compat, "-std=c++20", &[], &format!("shadow-{tag}-20"), &edited);
        }
    }
}

#[test]
fn cxx17_equivalent_template_visible_certifies_both_modes() {
    let dir = ScratchDir::new("cxx17-ok");
    let src = "\
namespace legacy {
enum class endianness { little, big };
template <typename T, int Align>
T read(const void*, endianness) { return static_cast<T>(Align); }
template <typename value_type, int alignment>
value_type readNext(const void* memory, endianness e) {
  return read<value_type, alignment>(memory, e);
}
}
";
    let edited = "\
namespace modern {
enum class endianness { little, big };
template <typename T, int Align>
T read(const void*, endianness) { return static_cast<T>(Align); }
template <typename value_type, int alignment>
value_type readNext(const void* memory, endianness e) {
  return read<value_type, alignment>(memory, e);
}
}
int main() {
  return modern::readNext<int, 4>(nullptr, modern::endianness::little) == 4 ? 0 : 1;
}
";
    for compat in ["19", "22"] {
        parse_with(&dir, compat, "-std=c++17", true, src, |fe| {
            let id = ref_at(fe, src, "read<value_type, alignment>(memory, e)", "");
            let op = opening(fe, "legacy");
            let modern = fe.ast.symbols().intern("modern");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op],
                modern,
                &[],
            )
            .unwrap();
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX17),
                Ok(())
            );
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX20),
                Ok(())
            );
        });
        for std_flag in ["-std=c++17", "-std=c++20"] {
            if let Some(code) = clang_compile_and_run(
                &dir,
                compat,
                std_flag,
                &format!("cxx17-ok-{}", std_flag.trim_start_matches("-std=")),
                edited,
            ) {
                assert_eq!(code, 0);
            }
        }
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers explicit template keyword forms with clang oracles"
)]
fn explicit_template_keyword_member_and_dependent_certify_and_namespace_checks() {
    let dir = ScratchDir::new("explicit-kw");
    let src = "\
namespace legacy {
struct S {
  template <typename T>
  int member_fn() const { return sizeof(T); }
};
template <typename T>
int free_fn() { return sizeof(T); }
// CUT
template <typename U>
int call_both(const U& u) {
  return u.template member_fn<int>() + U::template static_fn<int>();
}
int call_concrete(const S& s) {
  return s.template member_fn<int>();
}
int call_ns_kw() {
  return legacy::template free_fn<int>();
}
}
";
    let edited_ok = "\
namespace legacy {
struct S {
  template <typename T>
  int member_fn() const { return sizeof(T); }
  template <typename T>
  static int static_fn() { return sizeof(T); }
};
}
namespace modern {
template <typename U>
int call_both(const U& u) {
  return u.template member_fn<int>() + U::template static_fn<int>();
}
int call_concrete(const legacy::S& s) {
  return s.template member_fn<int>();
}
}
int main() {
  legacy::S s;
  return (modern::call_both(s) == 2 * int(sizeof(int))
          && modern::call_concrete(s) == int(sizeof(int))) ? 0 : 1;
}
";
    let edited_bad_ns_kw = "\
namespace legacy {}
namespace modern {
template <typename T>
int free_fn() { return sizeof(T); }
int call_ns_kw() {
  return legacy::template free_fn<int>();
}
}
";
    for compat in ["19", "22"] {
        parse_with(&dir, compat, "-std=c++20", true, src, |fe| {
            let dep_mem = ref_at(fe, src, "u.template member_fn<int>()", "u.template ");
            let dep_qual = ref_at(fe, src, "U::template static_fn<int>()", "U::template ");
            let concrete_mem = ref_at(fe, src, "s.template member_fn<int>()", "s.template ");
            let ns_kw = ref_at(fe, src, "legacy::template free_fn<int>()", "legacy::template ");

            for id in [dep_mem, dep_qual, concrete_mem, ns_kw] {
                let rec = fe.ast.written_refs.template_id_recognition(id).unwrap();
                assert!(matches!(
                    rec.basis,
                    TemplateIdRecognitionBasis::ExplicitTemplateKeyword { .. }
                ));
            }

            let session = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
                &[],
            );
            for id in [dep_mem, dep_qual, concrete_mem] {
                assert_eq!(
                    template_id_parse_admissible(&session, id, TemplateIdObserver::CXX17),
                    Ok(())
                );
                assert_eq!(
                    template_id_parse_admissible(&session, id, TemplateIdObserver::CXX20),
                    Ok(())
                );
            }
            // `legacy::template free_fn<int>()` when `free_fn` stayed in `legacy` still certifies.
            assert_eq!(
                template_id_parse_admissible(&session, ns_kw, TemplateIdObserver::CXX17),
                Ok(())
            );

            // When `free_fn` moves out of `legacy` while `call_ns_kw` stays, `legacy::template free_fn<int>()` must refuse.
            let session_moved_fn = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Moved,
                SplitSide::Retained,
                "modern",
                &[],
            );
            assert_eq!(
                template_id_parse_admissible(&session_moved_fn, ns_kw, TemplateIdObserver::CXX17),
                Err(R::NoTemplateFound)
            );
            assert_eq!(
                template_id_parse_admissible(&session_moved_fn, ns_kw, TemplateIdObserver::CXX20),
                Err(R::NoTemplateFound)
            );
        });
        for std_flag in ["-std=c++17", "-std=c++20"] {
            if let Some(code) = clang_compile_and_run(
                &dir,
                compat,
                std_flag,
                &format!("explicit-kw-ok-{}", std_flag.trim_start_matches("-std=")),
                edited_ok,
            ) {
                assert_eq!(code, 0);
            }
            clang_must_fail(
                &dir,
                compat,
                std_flag,
                &[],
                &format!("explicit-kw-bad-{}", std_flag.trim_start_matches("-std=")),
                edited_bad_ns_kw,
            );
        }
    }
}

#[test]
fn alias_variable_class_and_non_call_function_templates_refuse_in_both_modes() {
    let dir = ScratchDir::new("non-p0846");
    let src = "\
namespace legacy {
template <typename T>
using Alias = T*;
template <typename T>
struct Box { T v; };
template <typename T>
constexpr int Var = sizeof(T);
struct Callable { int operator()(int x) const { return x; } };
template <typename T>
constexpr Callable CallVar{};
template <typename T>
int fn(int x) { return x; }
// CUT
int use_all() {
  Alias<int> p = nullptr;
  Box<int> b{1};
  int a = Var<int>;
  int c = CallVar<int>(2);
  auto fp = &fn<int>;
  return (p == nullptr) + b.v + a + c + fp(3);
}
}
";
    let edited_cases = [
        (
            "alias",
            "\
namespace legacy { template <typename T> using Alias = T*; }
namespace modern { Alias<int> p = nullptr; }
",
        ),
        (
            "var",
            "\
namespace legacy { template <typename T> constexpr int Var = sizeof(T); }
namespace modern { int a = Var<int>; }
",
        ),
        (
            "callvar",
            "\
namespace legacy {
struct Callable { int operator()(int x) const { return x; } };
template <typename T> constexpr Callable CallVar{};
}
namespace modern { int c = CallVar<int>(2); }
",
        ),
        (
            "noncall-fn",
            "\
namespace legacy { template <typename T> int fn(int x) { return x; } }
namespace modern { auto fp = &fn<int>; }
",
        ),
    ];
    for compat in ["19", "22"] {
        parse_with(&dir, compat, "-std=c++20", true, src, |fe| {
            let alias_id = ref_at(fe, src, "Alias<int> p", "");
            let box_id = ref_at(fe, src, "Box<int> b", "");
            let var_id = ref_at(fe, src, "Var<int>;", "");
            let callvar_id = ref_at(fe, src, "CallVar<int>(2)", "");
            let noncall_fn_id = ref_at(fe, src, "&fn<int>;", "&");

            let session = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
                &[],
            );
            for (label, id) in [
                ("alias", alias_id),
                ("box", box_id),
                ("var", var_id),
                ("callvar", callvar_id),
                ("noncall_fn", noncall_fn_id),
            ] {
                assert_eq!(
                    template_id_parse_admissible(&session, id, TemplateIdObserver::CXX17),
                    Err(R::NoTemplateFound),
                    "{label} compat={compat} cxx17"
                );
                assert_eq!(
                    template_id_parse_admissible(&session, id, TemplateIdObserver::CXX20),
                    Err(R::NoTemplateFound),
                    "{label} compat={compat} cxx20"
                );
            }
        });
        for (tag, prog) in edited_cases {
            clang_must_fail(&dir, compat, "-std=c++17", &[], &format!("{tag}-17"), prog);
            clang_must_fail(&dir, compat, "-std=c++20", &[], &format!("{tag}-20"), prog);
        }
    }
}

#[test]
fn qualified_template_id_refuses_in_both_cxx17_and_cxx20() {
    let dir = ScratchDir::new("qualified");
    let src = "\
namespace legacy {
struct Tag {};
template <typename T>
int read(Tag) { return sizeof(T); }
// CUT
int caller(Tag t) { return legacy::read<int>(t); }
}
";
    let edited = "\
namespace modern {
struct Tag {};
template <typename T>
int read(Tag) { return sizeof(T); }
}
namespace legacy {
int caller(modern::Tag t) { return legacy::read<int>(t); }
}
";
    for compat in ["19", "22"] {
        parse_with(&dir, compat, "-std=c++20", true, src, |fe| {
            let id = ref_at(fe, src, "legacy::read<int>(t)", "legacy::");
            let rec = fe.ast.written_refs.template_id_recognition(id).unwrap();
            assert!(rec.is_qualified());
            assert!(rec.is_followed_by_lparen());
            // Move `read` to `modern`, keep `caller` in `legacy`.
            let session = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Moved,
                SplitSide::Retained,
                "modern",
                &[],
            );
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX17),
                Err(R::NoTemplateFound)
            );
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX20),
                Err(R::NoTemplateFound)
            );
        });
        clang_must_fail(&dir, compat, "-std=c++17", &[], "qual-17", edited);
        clang_must_fail(&dir, compat, "-std=c++20", &[], "qual-20", edited);
    }
}

#[test]
fn using_directive_and_using_declaration_that_do_not_move() {
    let dir = ScratchDir::new("using-routes");
    let forms = [("udir", "using namespace helpers;"), ("udecl", "using helpers::pick;")];
    for (tag, using_stmt) in forms {
        let src = format!(
            "\
namespace helpers {{
struct Tag {{}};
template <typename T>
int pick(Tag) {{ return sizeof(T); }}
}}
namespace legacy {{
{using_stmt}
// CUT
int run(helpers::Tag t) {{ return pick<int>(t); }}
}}
"
        );
        let edited = "\
namespace helpers {
struct Tag {};
template <typename T>
int pick(Tag) { return sizeof(T); }
}
namespace modern {
int run(helpers::Tag t) { return pick<int>(t); }
}
int main() { return modern::run({}) == int(sizeof(int)) ? 0 : 1; }
";
        for compat in ["19", "22"] {
            parse_with(&dir, compat, "-std=c++20", true, &src, |fe| {
                let id = ref_at(fe, &src, "pick<int>(t)", "");
                let rec = fe.ast.written_refs.template_id_recognition(id).unwrap();
                assert_eq!(fe.ast.written_refs.template_id_found_templates(rec).len(), 1);
                // Visibility routes live on the linked written reference's §18.16 row.
                let routes = fe.ast.written_refs.routes(id);
                assert!(!routes.is_empty(), "{tag} written-ref routes must be recorded");
                if tag == "udir" {
                    assert!(
                        routes
                            .iter()
                            .any(|rt| matches!(rt.kind, RouteKind::Ordinary { udir: Some(_), .. })),
                        "using-directive route must be recorded on written ref"
                    );
                } else {
                    assert!(
                        routes.iter().any(|rt| {
                            fe.ast.decls.get(rt.found).kind()
                                == kiln_ast::decl::DeclKind::UsingShadow
                        }),
                        "using-declaration shadow route must be recorded on written ref"
                    );
                }
                let session = cut_two_segments(
                    fe,
                    &src,
                    "legacy",
                    "// CUT",
                    SplitSide::Retained,
                    SplitSide::Moved,
                    "modern",
                    &[],
                );
                assert_eq!(
                    template_id_parse_admissible(&session, id, TemplateIdObserver::CXX17),
                    Err(R::RequiresCxx20AssumedTemplate),
                    "{tag} compat={compat} cxx17"
                );
                assert_eq!(
                    template_id_parse_admissible(&session, id, TemplateIdObserver::CXX20),
                    Ok(()),
                    "{tag} compat={compat} cxx20"
                );
            });
            clang_must_fail(
                &dir,
                compat,
                "-std=c++17",
                &["-pedantic-errors"],
                &format!("{tag}-17"),
                edited,
            );
            if let Some(code) =
                clang_compile_and_run(&dir, compat, "-std=c++20", &format!("{tag}-20"), edited)
            {
                assert_eq!(code, 0);
            }
        }
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers ADL, class-member, injected, operator, and template-arg sites"
)]
fn adl_only_assumed_class_member_injected_operator_and_template_arg_contexts() {
    let dir = ScratchDir::new("all-shapes");
    let src = "\
namespace assoc {
struct Tag {};
template <int N>
int adl_get(Tag) { return N; }
template <int N>
int adl_fn_only(Tag) { return N; }
template <int N>
int adl_shadow(Tag) { return N; }
template <int N>
int operator+(Tag, Tag) { return N; }
}
int adl_shadow = 0;
namespace legacy {
int adl_fn_only(int x) { return x; }
int adl_shadow(int x) { return x; }
template <typename T>
struct Inner {};
template <typename T>
struct Outer { static constexpr int v = 1; };
struct MemberHost {
  template <typename T>
  int mf() const { return sizeof(T); }
  int call_mf() const { return mf<int>() + this->mf<int>(); }
};
template <typename T>
struct Box {
  Box<int>* next = nullptr;
};
template <int N>
int operator+(assoc::Tag, int) { return N; }
// CUT
int run_all(assoc::Tag t, int a, int b) {
  int x1 = adl_get<3>(t);
  int x2 = adl_fn_only<4>(t);
  int x2b = adl_shadow<2>(t);
  int x3 = operator+<5>(t, t);
  int x4 = legacy::operator+<6>(t, 1);
  int x5 = Outer<Inner<int>>::v;
  bool cmp = a < b;
  return x1 + x2 + x2b + x3 + x4 + x5 + int(cmp);
}
}
";
    for compat in ["19", "22"] {
        parse_with(&dir, compat, "-std=c++20", true, src, |fe| {
            let adl_get_id = ref_at(fe, src, "adl_get<3>(t)", "");
            let adl_fn_id = ref_at(fe, src, "adl_fn_only<4>(t)", "");
            let adl_shadow_id = ref_at(fe, src, "adl_shadow<2>(t)", "");
            let op_unqual_id = ref_at(fe, src, "operator+<5>(t, t)", "");
            let op_qual_id = ref_at(fe, src, "legacy::operator+<6>(t, 1)", "legacy::");
            let inner_id = ref_at(fe, src, "Inner<int>", "");
            let mf_id = ref_at(fe, src, "mf<int>() +", "");
            let box_inj_id = ref_at(fe, src, "Box<int>* next", "");
            let cmp_left = ref_at(fe, src, "a < b;", "");
            let cmp_right = ref_at(fe, src, "a < b;", "a < ");

            // Verify recognition bases!
            assert!(matches!(
                fe.ast.written_refs.template_id_recognition(adl_get_id).unwrap().basis,
                TemplateIdRecognitionBasis::AssumedTemplate {
                    lookup: AssumedTemplateLookup::Empty,
                    ..
                }
            ));
            assert!(matches!(
                fe.ast.written_refs.template_id_recognition(adl_fn_id).unwrap().basis,
                TemplateIdRecognitionBasis::AssumedTemplate {
                    lookup: AssumedTemplateLookup::FunctionsOnly,
                    ..
                }
            ));
            assert!(matches!(
                fe.ast.written_refs.template_id_recognition(adl_shadow_id).unwrap().basis,
                TemplateIdRecognitionBasis::AssumedTemplate {
                    lookup: AssumedTemplateLookup::FunctionsOnly,
                    ..
                }
            ));
            assert!(
                fe.ast
                    .written_refs
                    .template_id_recognition(op_unqual_id)
                    .unwrap()
                    .is_operator_name()
            );
            assert!(
                fe.ast.written_refs.template_id_recognition(inner_id).unwrap().is_in_template_arg()
            );
            assert!(matches!(
                fe.ast.written_refs.template_id_recognition(mf_id).unwrap().basis,
                TemplateIdRecognitionBasis::ClassMemberTemplate { .. }
            ));
            assert!(matches!(
                fe.ast.written_refs.template_id_recognition(box_inj_id).unwrap().basis,
                TemplateIdRecognitionBasis::InjectedClassName { .. }
            ));
            assert!(fe.ast.written_refs.template_id_recognition(cmp_left).is_none());

            let session = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
                &[],
            );
            // `adl_get` (empty lookup) has no shadow in `modern`: refuses C++17, certifies C++20!
            assert_eq!(
                template_id_parse_admissible(&session, adl_get_id, TemplateIdObserver::CXX17),
                Err(R::RequiresCxx20AssumedTemplate)
            );
            assert_eq!(
                template_id_parse_admissible(&session, adl_get_id, TemplateIdObserver::CXX20),
                Ok(())
            );
            // `adl_shadow` was hidden by `legacy::adl_shadow(int)`, moving exposes global `int adl_shadow`!
            assert_eq!(
                template_id_parse_admissible(&session, adl_shadow_id, TemplateIdObserver::CXX17),
                Err(R::RequiresCxx20AssumedTemplate)
            );
            assert_eq!(
                template_id_parse_admissible(&session, adl_shadow_id, TemplateIdObserver::CXX20),
                Err(R::ShadowedByNonTemplate)
            );
            // `adl_fn_only` has no shadow in `modern`: refuses C++17, certifies C++20!
            assert_eq!(
                template_id_parse_admissible(&session, adl_fn_id, TemplateIdObserver::CXX17),
                Err(R::RequiresCxx20AssumedTemplate)
            );
            assert_eq!(
                template_id_parse_admissible(&session, adl_fn_id, TemplateIdObserver::CXX20),
                Ok(())
            );
            // Unqualified operator template: refuses C++17, certifies C++20!
            assert_eq!(
                template_id_parse_admissible(&session, op_unqual_id, TemplateIdObserver::CXX17),
                Err(R::RequiresCxx20AssumedTemplate)
            );
            assert_eq!(
                template_id_parse_admissible(&session, op_unqual_id, TemplateIdObserver::CXX20),
                Ok(())
            );
            // `Inner<int>` inside template-argument-list: refuses in BOTH modes!
            assert_eq!(
                template_id_parse_admissible(&session, inner_id, TemplateIdObserver::CXX17),
                Err(R::NoTemplateFound)
            );
            assert_eq!(
                template_id_parse_admissible(&session, inner_id, TemplateIdObserver::CXX20),
                Err(R::NoTemplateFound)
            );
            // Class member template and injected-class-name: certify in BOTH modes!
            assert_eq!(
                template_id_parse_admissible(&session, mf_id, TemplateIdObserver::CXX17),
                Ok(())
            );
            assert_eq!(
                template_id_parse_admissible(&session, box_inj_id, TemplateIdObserver::CXX17),
                Ok(())
            );
            // `a` in `a < b;` is immediately followed by `<`, so missing a
            // recognition record fails closed as `NoEvidence`, whereas `b`
            // (not followed by `<`) reports `NotTemplateId`.
            assert_eq!(
                template_id_parse_admissible(&session, cmp_left, TemplateIdObserver::CXX20),
                Err(R::NoEvidence)
            );
            assert_eq!(
                template_id_parse_admissible(&session, cmp_right, TemplateIdObserver::CXX20),
                Err(R::NotTemplateId)
            );

            // Qualified operator template when `operator+` moves out of `legacy`: refuses BOTH modes!
            let session_move_op = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Moved,
                SplitSide::Retained,
                "modern",
                &[],
            );
            assert_eq!(
                template_id_parse_admissible(
                    &session_move_op,
                    op_qual_id,
                    TemplateIdObserver::CXX17
                ),
                Err(R::NoTemplateFound)
            );
            assert_eq!(
                template_id_parse_admissible(
                    &session_move_op,
                    op_qual_id,
                    TemplateIdObserver::CXX20
                ),
                Err(R::NoTemplateFound)
            );
        });
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "covers native PCH snapshot and BMI image carry round-trips"
)]
fn pch_snapshot_and_bmi_carry_round_trip() {
    let dir = ScratchDir::new("carry");
    let src = "\
namespace legacy {
enum class endianness { little, big };
template <typename T, int Align>
T read(const void*, endianness) { return static_cast<T>(Align); }
// CUT
template <typename value_type, int alignment>
value_type readNext(const void* memory, endianness e) {
  return read<value_type, alignment>(memory, e);
}
}
";
    for compat in ["19", "22"] {
        // 1. PCH snapshot round-trip (keys on -> keys on, keys on -> keys off, keys off -> keys on).
        parse_with(&dir, compat, "-std=c++20", true, src, |fe| {
            let id = ref_at(fe, src, "read<value_type, alignment>(memory, e)", "");
            let orig_recs = fe.ast.written_refs.template_id_recognitions().to_vec();
            assert!(!orig_recs.is_empty());

            let ast_bytes = kiln_snap::to_bytes(fe.ast);
            let mut wr_w = kiln_snap::Writer::new();
            fe.ast.put_written_refs(&mut wr_w);
            let wr_bytes = wr_w.into_bytes();

            // Restore with keys ON.
            let mut restored: Ast = kiln_snap::from_bytes(&ast_bytes).unwrap();
            let mut wr_r = kiln_snap::Reader::new(&wr_bytes);
            restored.get_written_refs(&mut wr_r, (true, true), 1).unwrap();
            assert_eq!(restored.written_refs.template_id_recognitions(), orig_recs.as_slice());
            let rec = restored.written_refs.template_id_recognition(id).unwrap();
            let orig_rec = fe.ast.written_refs.template_id_recognition(id).unwrap();
            assert_eq!(
                restored.written_refs.template_id_found_templates(rec),
                fe.ast.written_refs.template_id_found_templates(orig_rec)
            );
            assert_eq!(rec.langle, orig_rec.langle);
            assert_eq!(rec.rangle, orig_rec.rangle);
            assert_eq!(rec.basis, orig_rec.basis);

            // Restore with keys OFF: drops all template-id recognition records.
            let mut restored_off: Ast = kiln_snap::from_bytes(&ast_bytes).unwrap();
            let mut wr_r_off = kiln_snap::Reader::new(&wr_bytes);
            restored_off.get_written_refs(&mut wr_r_off, (true, false), 1).unwrap();
            assert!(restored_off.written_refs.template_id_recognitions().is_empty());
            assert!(restored_off.written_refs.template_ids_mem_row().is_none());
        });

        // 1b. Real native PCH snapshot consumer preserves prefix template-id
        // records and drops them cleanly when restored with keys off.
        let hdr_name = format!("prefix-{compat}.h");
        let pch_name = format!("prefix-{compat}.pch");
        let consumer_name = format!("consumer-{compat}.cpp");
        let consumer_src = "\
namespace legacy {
template <typename value_type, int alignment>
value_type readConsumer(const void* memory, endianness e) {
  return read<value_type, alignment>(memory, e);
}
}
";
        let _ = dir.write(&hdr_name, src);
        let _ = dir.write(&consumer_name, consumer_src);
        let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
        let make_pch = Command::new(&kilnpp)
            .current_dir(&dir.0)
            .args([
                "-std=c++20",
                &format!("-fclang-compat={compat}"),
                "-fkiln-pch-snapshot",
                "-fkiln-written-refs",
                "-fkiln-written-ref-keys",
                "-x",
                "c++-header",
                &hdr_name,
                "-o",
                &pch_name,
            ])
            .output()
            .unwrap();
        assert!(
            make_pch.status.success(),
            "compat={compat} make_pch failed:\n{}",
            String::from_utf8_lossy(&make_pch.stderr)
        );
        let load_on = Command::new(&kilnpp)
            .current_dir(&dir.0)
            .args([
                "-std=c++20",
                &format!("-fclang-compat={compat}"),
                "-v",
                "-fsyntax-only",
                "-fkiln-pch-snapshot=load",
                "-fkiln-written-refs",
                "-fkiln-written-ref-keys",
                "-fkiln-memory-report",
                "-include-pch",
                &pch_name,
                &consumer_name,
            ])
            .output()
            .unwrap();
        let load_on_err = String::from_utf8_lossy(&load_on.stderr);
        assert!(load_on.status.success(), "compat={compat} pch load on failed:\n{load_on_err}");
        assert!(
            load_on_err.contains("snapshot matches; restoring it"),
            "compat={compat} pch load on did not restore snapshot:\n{load_on_err}"
        );
        assert!(
            load_on_err.contains("memory: written_refs.template_ids count=2 "),
            "compat={compat} expected 2 template-id records (prefix + consumer):\n{load_on_err}"
        );

        let load_off = Command::new(&kilnpp)
            .current_dir(&dir.0)
            .args([
                "-std=c++20",
                &format!("-fclang-compat={compat}"),
                "-v",
                "-fsyntax-only",
                "-fkiln-pch-snapshot=load",
                "-fkiln-written-refs",
                "-fkiln-memory-report",
                "-include-pch",
                &pch_name,
                &consumer_name,
            ])
            .output()
            .unwrap();
        let load_off_err = String::from_utf8_lossy(&load_off.stderr);
        assert!(load_off.status.success(), "compat={compat} pch load off failed:\n{load_off_err}");
        assert!(
            !load_off_err.contains("written_refs.template_ids"),
            "compat={compat} keys-off restore must omit written_refs.template_ids:\n{load_off_err}"
        );

        // PCH built with keys OFF and restored with keys ON fails closed with `NoEvidence`.
        parse_with(&dir, compat, "-std=c++20", false, src, |fe| {
            let id = ref_at(fe, src, "read<value_type, alignment>(memory, e)", "");
            let ast_bytes = kiln_snap::to_bytes(fe.ast);
            let mut wr_w = kiln_snap::Writer::new();
            fe.ast.put_written_refs(&mut wr_w);
            let wr_bytes = wr_w.into_bytes();

            let mut restored: Ast = kiln_snap::from_bytes(&ast_bytes).unwrap();
            let mut wr_r = kiln_snap::Reader::new(&wr_bytes);
            restored.get_written_refs(&mut wr_r, (true, true), 1).unwrap();
            assert!(restored.written_refs.template_id_recognitions().is_empty());
            let session = RequalSession::new(
                &restored,
                fe.sm,
                fe.pp.record().unwrap(),
                &NsCounterfactual::NONE,
            );
            assert_eq!(
                template_id_parse_admissible(&session, id, TemplateIdObserver::CXX20),
                Err(R::NoEvidence)
            );
        });

        // 2. BMI declaration image round-trip.
        let mod_src = "\
export module tidmod;
export namespace legacy {
enum class endianness { little, big };
template <typename T, int Align>
T read(const void*, endianness) { return static_cast<T>(Align); }
template <typename value_type, int alignment>
value_type readNext(const void* memory, endianness e) {
  return read<value_type, alignment>(memory, e);
}
}
";
        let imp_src = "\
import tidmod;
int use_it() {
  return legacy::readNext<int, 2>(nullptr, legacy::endianness::little);
}
";
        let mod_name = format!("tidmod-{compat}.cppm");
        let bmi_name = format!("tidmod-{compat}.pcm");
        let _ = dir.write(&mod_name, mod_src);
        let pcm_path = dir.0.join(&bmi_name);
        let imp_path = dir.write(&format!("imp-{compat}.cpp"), imp_src);

        let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
        let precompile = Command::new(&kilnpp)
            .current_dir(&dir.0)
            .args([
                "-std=c++20",
                &format!("-fclang-compat={compat}"),
                "-fkiln-bmi-image",
                "-fkiln-written-refs",
                "-fkiln-written-ref-keys",
                "--precompile",
                "-x",
                "c++-module",
                &mod_name,
                "-o",
                &bmi_name,
            ])
            .output()
            .unwrap();
        assert!(
            precompile.status.success(),
            "compat={compat} precompile failed:\n{}",
            String::from_utf8_lossy(&precompile.stderr)
        );

        // Import BMI with keys ON and verify carried template-id recognition records.
        let mut opts_imp = FrontEndOptions::default();
        opts_imp.written_refs = true;
        opts_imp.written_ref_keys = true;
        let imp_args = vec![
            "-std=c++20".to_owned(),
            format!("-fclang-compat={compat}"),
            "-fkiln-bmi-image".to_owned(),
            "-fsyntax-only".to_owned(),
            format!("-fmodule-file=tidmod={}", pcm_path.display()),
            imp_path.to_string_lossy().into_owned(),
        ];
        let rep_imp = run_front_end("kiln++", &imp_args, opts_imp, |fe| {
            let recs = fe.ast.written_refs.template_id_recognitions();
            assert!(
                recs.iter().any(|r| {
                    r.name.is_some_and(|n| {
                        n.as_ident().is_some_and(|s| fe.ast.symbols().as_str(s) == "read")
                    }) && matches!(
                        r.basis,
                        TemplateIdRecognitionBasis::LookupFoundTemplate {
                            kind: TemplateDeclKind::Function,
                            ..
                        }
                    )
                }),
                "compat={compat}: imported BMI must carry `read<...>` template-id recognition"
            );
        })
        .unwrap();
        assert_eq!(rep_imp.errors, 0, "compat={compat} imp: {:?}", rep_imp.first_error);
    }
}

#[test]
fn observer_language_mode_gating_cxx03_var_template_and_concept() {
    let dir = ScratchDir::new("observer-std");
    let src = "\
namespace legacy {
template <typename T>
struct Inner {};
template <typename T>
struct Outer {};
template <typename T>
inline constexpr int vt = sizeof(T);
template <typename T>
concept IsInt = sizeof(T) == sizeof(int);
// CUT
int use_all() {
  Outer<Inner<int>> o;
  (void)o;
  int v = vt<int>;
  bool c = IsInt<int>;
  return v + int(c);
}
template <typename T>
  requires IsInt<T>
int constrained(T x) { return x; }
}
";
    for compat in ["19", "22"] {
        parse_with(&dir, compat, "-std=c++20", true, src, |fe| {
            let outer_id = ref_at(fe, src, "Outer<Inner<int>> o;", "");
            let inner_id = ref_at(fe, src, "Outer<Inner<int>> o;", "Outer<");
            let vt_id = ref_at(fe, src, "vt<int>;", "");
            let concept_expr_id = ref_at(fe, src, "IsInt<int>;", "");
            let concept_req_id = ref_at(fe, src, "requires IsInt<T>", "requires ");

            // Keep everything retained in `legacy` so lookup succeeds and only
            // observer language-mode gating distinguishes the verdicts.
            let session = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Retained,
                SplitSide::Retained,
                "modern",
                &[],
            );

            // `Outer<Inner<int>>`: C++03 fails closed (split `>>` invalid),
            // C++11+ certifies.
            assert_eq!(
                template_id_parse_admissible(
                    &session,
                    outer_id,
                    TemplateIdObserver::new(Std::Cxx03)
                ),
                Err(R::UnsupportedLanguageMode),
                "compat={compat}: C++03 must refuse Outer<Inner<int>>"
            );
            assert_eq!(
                template_id_parse_admissible(
                    &session,
                    inner_id,
                    TemplateIdObserver::new(Std::Cxx03)
                ),
                Err(R::UnsupportedLanguageMode),
                "compat={compat}: C++03 must refuse Inner<int>"
            );
            assert_eq!(
                template_id_parse_admissible(&session, outer_id, TemplateIdObserver::CXX11),
                Ok(()),
                "compat={compat}: C++11 must certify Outer<Inner<int>>"
            );
            assert_eq!(
                template_id_parse_admissible(&session, inner_id, TemplateIdObserver::CXX11),
                Ok(()),
                "compat={compat}: C++11 must certify Inner<int>"
            );

            // Variable template `vt<int>`: C++03 and C++11 refuse, C++14+ certifies.
            for std in [Std::Cxx03, Std::Cxx11] {
                assert_eq!(
                    template_id_parse_admissible(&session, vt_id, TemplateIdObserver::new(std)),
                    Err(R::UnsupportedLanguageMode),
                    "compat={compat} std={std:?}: variable template requires C++14+"
                );
            }
            assert_eq!(
                template_id_parse_admissible(&session, vt_id, TemplateIdObserver::CXX14),
                Ok(()),
                "compat={compat}: C++14 must certify variable template vt<int>"
            );

            // Concept template-id `IsInt<int>` and `requires IsInt<T>`:
            // C++17 and earlier refuse, C++20+ certifies.
            for cid in [concept_expr_id, concept_req_id] {
                assert_eq!(
                    template_id_parse_admissible(&session, cid, TemplateIdObserver::CXX17),
                    Err(R::UnsupportedLanguageMode),
                    "compat={compat}: concept template-id requires C++20+"
                );
                assert_eq!(
                    template_id_parse_admissible(&session, cid, TemplateIdObserver::CXX20),
                    Ok(()),
                    "compat={compat}: C++20 must certify concept template-id"
                );
            }
        });
    }
}

#[test]
fn parse_only_contract_non_dependent_tag_call_pinned() {
    // Pins the parse-only contract of `template_id_parse_admissible`:
    // `Tag` stays at TU scope while `read` moves to `modern` (or `call` moves
    // to `modern`). In C++17, `read<int>(Tag{})` fails to parse as a
    // template-id (`RequiresCxx20AssumedTemplate`). In C++20+, `[temp.names]/3`
    // (P0846) parses `read<int>(Tag{})` as a template-id even though projected
    // ordinary lookup is empty and binding fails without ADL in `Tag`'s
    // namespace; binding is certified separately by `respell_admissible`,
    // `respell_admissible_projected`, or `requal_admissible`.
    let dir = ScratchDir::new("parse-only-tag");
    let src = "\
struct Tag {};
namespace legacy {
template <typename T>
int read(Tag) { return sizeof(T); }
// CUT
int call() {
  return read<int>(Tag{});
}
}
";
    for compat in ["19", "22"] {
        parse_with(&dir, compat, "-std=c++20", true, src, |fe| {
            let read_id = ref_at(fe, src, "read<int>(Tag{})", "");
            for (first_side, second_side) in
                [(SplitSide::Moved, SplitSide::Retained), (SplitSide::Retained, SplitSide::Moved)]
            {
                let session = cut_two_segments(
                    fe,
                    src,
                    "legacy",
                    "// CUT",
                    first_side,
                    second_side,
                    "modern",
                    &[],
                );
                assert_eq!(
                    template_id_parse_admissible(&session, read_id, TemplateIdObserver::CXX17),
                    Err(R::RequiresCxx20AssumedTemplate),
                    "compat={compat}: C++17 must refuse read<int>(Tag{{}})"
                );
                assert_eq!(
                    template_id_parse_admissible(&session, read_id, TemplateIdObserver::CXX20),
                    Ok(()),
                    "compat={compat}: C++20 parse admissibility certifies P0846 template-id parse"
                );
            }
        });
    }
}

#[test]
fn missing_record_distinguishes_no_evidence_from_not_template_id() {
    let dir = ScratchDir::new("missing-rec");
    let src = "\
namespace legacy {
template <typename T>
struct Box {};
template <template <typename> class TT>
struct Holder {};
template <typename T>
int deduce(T x) { return x; }
// CUT
int probe(int a, int b) {
  Holder<Box> h;
  (void)h;
  int d = deduce(a);
  bool lt1 = a < b;
  bool lt2 = a /* comment */ < b;
  bool le = a <= b;
  int sh = a << 1;
  return d + int(lt1) + int(lt2) + int(le) + sh;
}
}
";
    for compat in ["19", "22"] {
        parse_with(&dir, compat, "-std=c++20", true, src, |fe| {
            let tta_box_id = ref_at(fe, src, "Holder<Box> h;", "Holder<");
            let deduce_id = ref_at(fe, src, "deduce(a);", "");
            let lt_left = ref_at(fe, src, "bool lt1 = a < b;", "bool lt1 = ");
            let lt_right = ref_at(fe, src, "bool lt1 = a < b;", "bool lt1 = a < ");
            let lt_comment_left = ref_at(fe, src, "bool lt2 = a /* comment */ < b;", "bool lt2 = ");
            let less_eq_left = ref_at(fe, src, "bool le = a <= b;", "bool le = ");
            let shift_left = ref_at(fe, src, "int sh = a << 1;", "int sh = ");

            let session = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
                &[],
            );

            // Template entities without `<` fail closed as `NoEvidence`.
            assert_eq!(
                template_id_parse_admissible(&session, tta_box_id, TemplateIdObserver::CXX20),
                Err(R::NoEvidence),
                "compat={compat}: template entity `Box` without `<` must return NoEvidence"
            );
            assert_eq!(
                template_id_parse_admissible(&session, deduce_id, TemplateIdObserver::CXX20),
                Err(R::NoEvidence),
                "compat={compat}: function template `deduce` without `<` must return NoEvidence"
            );

            // Non-template refs immediately followed by `<` (including after
            // comments) fail closed as `NoEvidence`.
            assert_eq!(
                template_id_parse_admissible(&session, lt_left, TemplateIdObserver::CXX20),
                Err(R::NoEvidence),
                "compat={compat}: `a` before `<` must fail closed as NoEvidence"
            );
            assert_eq!(
                template_id_parse_admissible(&session, lt_comment_left, TemplateIdObserver::CXX20),
                Err(R::NoEvidence),
                "compat={compat}: `a` before `/* comment */ <` must fail closed as NoEvidence"
            );

            // Ordinary non-template refs not followed by `<` (including before
            // `<=` and `<<`) report `NotTemplateId`.
            for id in [lt_right, less_eq_left, shift_left] {
                assert_eq!(
                    template_id_parse_admissible(&session, id, TemplateIdObserver::CXX20),
                    Err(R::NotTemplateId),
                    "compat={compat}: ordinary non-template ref not followed by `<` must return NotTemplateId"
                );
            }
        });
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "verifies overloaded found sets and class-member recognition across C++17 and C++20"
)]
fn overloaded_found_templates_and_class_members() {
    let dir = ScratchDir::new("overloaded-routes");
    let src = "\
namespace legacy {
template <typename T>
int g(T) { return 1; }
template <typename T, typename U>
int g(T, U) { return 2; }
int g(double) { return 3; }

template <typename T>
struct B { T x = {}; };

struct M {
  template <typename T>
  static constexpr int v = sizeof(T);
  template <typename T>
  int h(T) const { return 10; }
  template <typename T, typename U>
  int h(T, U) const { return 20; }
};
// CUT
int use_all(const M& m) {
  int a = g<int>(1);
  B<int> b;
  int c = M::v<int>;
  int d = m.h<int>(1);
  return a + b.x + c + d;
}
}
";
    for compat in ["19", "22"] {
        parse_with(&dir, compat, "-std=c++20", true, src, |fe| {
            let g_id = ref_at(fe, src, "g<int>(1);", "");
            let b_id = ref_at(fe, src, "B<int> b;", "");
            let member_var_id = ref_at(fe, src, "M::v<int>;", "M::");
            let member_fn_id = ref_at(fe, src, "m.h<int>(1);", "m.");

            // `g<int>(1)` has two function templates (plus non-template `g(double)`):
            // full deduplicated found_templates must contain both templates.
            let g_rec = fe.ast.written_refs.template_id_recognition(g_id).unwrap();
            assert_eq!(
                fe.ast.written_refs.template_id_found_templates(g_rec).len(),
                2,
                "compat={compat}: g<int>(1) must record both function templates"
            );

            // `B<int>`: class template found set.
            let b_rec = fe.ast.written_refs.template_id_recognition(b_id).unwrap();
            assert_eq!(fe.ast.written_refs.template_id_found_templates(b_rec).len(), 1);
            assert!(matches!(
                b_rec.basis,
                TemplateIdRecognitionBasis::LookupFoundTemplate {
                    kind: TemplateDeclKind::Class,
                    ..
                }
            ));

            // `M::v<int>`: class-member variable template found set.
            let member_var_rec =
                fe.ast.written_refs.template_id_recognition(member_var_id).unwrap();
            assert_eq!(fe.ast.written_refs.template_id_found_templates(member_var_rec).len(), 1);
            assert!(matches!(
                member_var_rec.basis,
                TemplateIdRecognitionBasis::ClassMemberTemplate {
                    kind: TemplateDeclKind::Variable,
                    ..
                }
            ));

            // `m.h<int>(1)`: both member function templates recorded.
            let member_fn_rec = fe.ast.written_refs.template_id_recognition(member_fn_id).unwrap();
            assert_eq!(
                fe.ast.written_refs.template_id_found_templates(member_fn_rec).len(),
                2,
                "compat={compat}: m.h<int>(1) must record both member function templates"
            );
            assert!(matches!(
                member_fn_rec.basis,
                TemplateIdRecognitionBasis::ClassMemberTemplate {
                    kind: TemplateDeclKind::Function,
                    ..
                }
            ));

            // Split: move `use_all` into `modern`, keeping `g`, `B`, `M` in `legacy`.
            let session = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
                &[],
            );
            assert_eq!(
                template_id_parse_admissible(&session, g_id, TemplateIdObserver::CXX17),
                Err(R::RequiresCxx20AssumedTemplate)
            );
            assert_eq!(
                template_id_parse_admissible(&session, g_id, TemplateIdObserver::CXX20),
                Ok(())
            );
            // `B<int>` and `M::v<int>` lose their template / class qualifier in both modes.
            assert_eq!(
                template_id_parse_admissible(&session, b_id, TemplateIdObserver::CXX17),
                Err(R::NoTemplateFound)
            );
            assert_eq!(
                template_id_parse_admissible(&session, b_id, TemplateIdObserver::CXX20),
                Err(R::NoTemplateFound)
            );
            assert_eq!(
                template_id_parse_admissible(&session, member_var_id, TemplateIdObserver::CXX17),
                Err(R::NoTemplateFound)
            );
            assert_eq!(
                template_id_parse_admissible(&session, member_var_id, TemplateIdObserver::CXX20),
                Err(R::NoTemplateFound)
            );
            // `m.h<int>(1)` stays an unqualified member access on `M`: certifies in both modes.
            assert_eq!(
                template_id_parse_admissible(&session, member_fn_id, TemplateIdObserver::CXX17),
                Ok(())
            );
            assert_eq!(
                template_id_parse_admissible(&session, member_fn_id, TemplateIdObserver::CXX20),
                Ok(())
            );
        });
    }
}

#[test]
fn lex_pptoken_less_colon_colon_vs_digraph() {
    let dir = ScratchDir::new("lex-pptoken-digraph");
    let src = "\
int g = 0;
struct Sub {
  int operator[]() const { return 7; }
};
namespace legacy {
// CUT
int probe(int a, const int* arr, const Sub& sub) {
  bool langle_colon_colon = a<::g;
  int dig_elem = arr<:0:>;
  int dig_triple_colon = arr<:::g:>;
  int dig_empty_sub = sub<::>;
  return int(langle_colon_colon) + dig_elem + dig_triple_colon + dig_empty_sub;
}
}
";
    for compat in ["19", "22"] {
        parse_with(&dir, compat, "-std=c++23", true, src, |fe| {
            let a_lt_global = ref_at(fe, src, "a<::g;", "");
            let arr_dig = ref_at(fe, src, "arr<:0:>;", "");
            let arr_triple = ref_at(fe, src, "arr<:::g:>;", "");
            let sub_empty = ref_at(fe, src, "sub<::>;", "");

            let session = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
                &[],
            );

            // `[lex.pptoken]/3.2`: `<::g` lexes as `<` `::` `g` -> fails closed as `NoEvidence`.
            assert_eq!(
                template_id_parse_admissible(&session, a_lt_global, TemplateIdObserver::CXX20),
                Err(R::NoEvidence),
                "compat={compat}: `a<::g` starts with `<` per [lex.pptoken]/3.2"
            );
            // Digraph `<:` (not `<::` or followed by `:` / `>`) is `[`, NOT `<` -> `NotTemplateId`.
            for id in [arr_dig, arr_triple, sub_empty] {
                assert_eq!(
                    template_id_parse_admissible(&session, id, TemplateIdObserver::CXX20),
                    Err(R::NotTemplateId),
                    "compat={compat}: digraph `<:` / `<:::` / `<::>` must report NotTemplateId"
                );
            }
        });
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins found_templates, bases, C++17/C++20 verdicts, and clang 19/22 oracles across inline namespace, TTP, inherited members, and overloads"
)]
fn inline_ns_ttp_inherited_and_overloaded_found_sets_with_clang_oracles() {
    let dir = ScratchDir::new("inline-ttp-inherited");
    let src = "\
namespace legacy {
  inline namespace v1 {
    template <typename T> struct IB { int v = 1; };
    template <typename T> int ig(T) { return 1; }
  }
  struct Base {
    template <typename T> static int sf() { return 4; }
    template <class T> struct NB { int v = 5; };
  };
  template <typename T> int g3(T) { return 1; }
  template <typename T, typename U> int g3(T, U) { return 2; }
  template <typename T> int h2(T) { return 1; }
  template <typename T, typename U> int h2(T, U) { return 2; }
  struct M2 {
    template <typename T> static int sh(T) { return 1; }
    template <typename T, typename U> static int sh(T, U) { return 2; }
  };
  // CUT
  template <template <class> class TT> struct Holder { TT<int> m; };
  struct D : Base {
    int use_d() { NB<int> n; return sf<int>() + n.v; }
  };
  int use() {
    IB<int> ib;
    int (*p2)(int) = &h2<int>;
    D d;
    return ib.v + p2(1) + g3<int>(1) + M2::sh<int>(1) + d.sf<int>() + ig<int>(1);
  }
}
";
    for compat in ["19", "22"] {
        parse_with(&dir, compat, "-std=c++20", true, src, |fe| {
            let ttp_site = ref_at(fe, src, "TT<int> m;", "");
            let nested_base_site = ref_at(fe, src, "NB<int> n;", "");
            let inherited_sf_site = ref_at(fe, src, "sf<int>() + n.v;", "");
            let inline_class_site = ref_at(fe, src, "IB<int> ib;", "");
            let addr_overload_site = ref_at(fe, src, "&h2<int>;", "&");
            let call_overload_site = ref_at(fe, src, "g3<int>(1)", "");
            let qual_static_site = ref_at(fe, src, "M2::sh<int>(1)", "M2::");
            let member_sf_site = ref_at(fe, src, "d.sf<int>()", "d.");
            let inline_fn_site = ref_at(fe, src, "ig<int>(1);", "");

            // 1. Pin basis and full deduplicated found_templates counts.
            let ttp_rec = fe.ast.written_refs.template_id_recognition(ttp_site).unwrap();
            assert!(matches!(
                ttp_rec.basis,
                TemplateIdRecognitionBasis::LookupFoundTemplate {
                    kind: TemplateDeclKind::TemplateTemplateParam,
                    ..
                }
            ));
            assert_eq!(fe.ast.written_refs.template_id_found_templates(ttp_rec).len(), 1);

            let nested_base_rec =
                fe.ast.written_refs.template_id_recognition(nested_base_site).unwrap();
            assert!(matches!(
                nested_base_rec.basis,
                TemplateIdRecognitionBasis::ClassMemberTemplate {
                    kind: TemplateDeclKind::Class,
                    ..
                }
            ));
            assert_eq!(fe.ast.written_refs.template_id_found_templates(nested_base_rec).len(), 1);

            let inherited_sf_rec =
                fe.ast.written_refs.template_id_recognition(inherited_sf_site).unwrap();
            assert!(matches!(
                inherited_sf_rec.basis,
                TemplateIdRecognitionBasis::ClassMemberTemplate {
                    kind: TemplateDeclKind::Function,
                    ..
                }
            ));
            assert_eq!(fe.ast.written_refs.template_id_found_templates(inherited_sf_rec).len(), 1);

            let inline_class_rec =
                fe.ast.written_refs.template_id_recognition(inline_class_site).unwrap();
            assert!(matches!(
                inline_class_rec.basis,
                TemplateIdRecognitionBasis::LookupFoundTemplate {
                    kind: TemplateDeclKind::Class,
                    ..
                }
            ));
            assert_eq!(fe.ast.written_refs.template_id_found_templates(inline_class_rec).len(), 1);

            let addr_overload_rec =
                fe.ast.written_refs.template_id_recognition(addr_overload_site).unwrap();
            assert!(matches!(
                addr_overload_rec.basis,
                TemplateIdRecognitionBasis::LookupFoundTemplate {
                    kind: TemplateDeclKind::Function,
                    ..
                }
            ));
            assert_eq!(
                fe.ast.written_refs.template_id_found_templates(addr_overload_rec).len(),
                2,
                "compat={compat}: &h2<int> must record both function templates"
            );

            let call_overload_rec =
                fe.ast.written_refs.template_id_recognition(call_overload_site).unwrap();
            assert!(matches!(
                call_overload_rec.basis,
                TemplateIdRecognitionBasis::LookupFoundTemplate {
                    kind: TemplateDeclKind::Function,
                    ..
                }
            ));
            assert_eq!(
                fe.ast.written_refs.template_id_found_templates(call_overload_rec).len(),
                2,
                "compat={compat}: g3<int>(1) must record both function templates"
            );

            let qual_static_rec =
                fe.ast.written_refs.template_id_recognition(qual_static_site).unwrap();
            assert!(matches!(
                qual_static_rec.basis,
                TemplateIdRecognitionBasis::ClassMemberTemplate {
                    kind: TemplateDeclKind::Function,
                    ..
                }
            ));
            assert_eq!(
                fe.ast.written_refs.template_id_found_templates(qual_static_rec).len(),
                2,
                "compat={compat}: M2::sh<int>(1) must record both static member templates"
            );

            let member_sf_rec =
                fe.ast.written_refs.template_id_recognition(member_sf_site).unwrap();
            assert!(matches!(
                member_sf_rec.basis,
                TemplateIdRecognitionBasis::ClassMemberTemplate {
                    kind: TemplateDeclKind::Function,
                    ..
                }
            ));
            assert_eq!(fe.ast.written_refs.template_id_found_templates(member_sf_rec).len(), 1);

            let inline_fn_rec =
                fe.ast.written_refs.template_id_recognition(inline_fn_site).unwrap();
            assert!(matches!(
                inline_fn_rec.basis,
                TemplateIdRecognitionBasis::LookupFoundTemplate {
                    kind: TemplateDeclKind::Function,
                    ..
                }
            ));
            assert_eq!(fe.ast.written_refs.template_id_found_templates(inline_fn_rec).len(), 1);

            // 2. Retained in `legacy`: every site certifies in both C++17 and C++20.
            let retained = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Retained,
                SplitSide::Retained,
                "modern",
                &[],
            );
            for site in [
                ttp_site,
                nested_base_site,
                inherited_sf_site,
                inline_class_site,
                addr_overload_site,
                call_overload_site,
                qual_static_site,
                member_sf_site,
                inline_fn_site,
            ] {
                assert_eq!(
                    template_id_parse_admissible(&retained, site, TemplateIdObserver::CXX17),
                    Ok(()),
                    "compat={compat}: retained site must certify in C++17"
                );
                assert_eq!(
                    template_id_parse_admissible(&retained, site, TemplateIdObserver::CXX20),
                    Ok(()),
                    "compat={compat}: retained site must certify in C++20"
                );
            }

            // 3. Split: move `Holder`, `D`, and `use` into `modern` while keeping
            // `v1`, `Base`, `g3`, `h2`, `M2` in `legacy`.
            let split = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Retained,
                SplitSide::Moved,
                "modern",
                &[],
            );
            // Template-template-param `TT<int>`, inherited class members `NB<int>`
            // and `sf<int>()`, and explicit member access `d.sf<int>()` certify in
            // both C++17 and C++20.
            for site in [ttp_site, nested_base_site, inherited_sf_site, member_sf_site] {
                assert_eq!(
                    template_id_parse_admissible(&split, site, TemplateIdObserver::CXX17),
                    Ok(()),
                    "compat={compat}: TTP / class-member site must certify in C++17"
                );
                assert_eq!(
                    template_id_parse_admissible(&split, site, TemplateIdObserver::CXX20),
                    Ok(()),
                    "compat={compat}: TTP / class-member site must certify in C++20"
                );
            }
            // Inline-namespace class template `IB<int>`, non-call `&h2<int>`, and
            // class-qualified `M2::sh<int>(1)` refuse in BOTH C++17 and C++20.
            for site in [inline_class_site, addr_overload_site, qual_static_site] {
                assert_eq!(
                    template_id_parse_admissible(&split, site, TemplateIdObserver::CXX17),
                    Err(R::NoTemplateFound),
                    "compat={compat}: IB / &h2 / M2::sh must refuse in C++17"
                );
                assert_eq!(
                    template_id_parse_admissible(&split, site, TemplateIdObserver::CXX20),
                    Err(R::NoTemplateFound),
                    "compat={compat}: IB / &h2 / M2::sh must refuse in C++20"
                );
            }
            // Unqualified call-position function templates `g3<int>(1)` and
            // `ig<int>(1)` refuse in C++17 (`RequiresCxx20AssumedTemplate`) and
            // certify parse admissibility in C++20 (`Ok(())`).
            for site in [call_overload_site, inline_fn_site] {
                assert_eq!(
                    template_id_parse_admissible(&split, site, TemplateIdObserver::CXX17),
                    Err(R::RequiresCxx20AssumedTemplate),
                    "compat={compat}: g3 / ig call must refuse in C++17"
                );
                assert_eq!(
                    template_id_parse_admissible(&split, site, TemplateIdObserver::CXX20),
                    Ok(()),
                    "compat={compat}: g3 / ig call certifies C++20 parse admissibility"
                );
            }
        });

        // 4. Clang 19 & 22 oracles:
        // (a) Retained program compiles and runs in C++17 and C++20.
        let retained_prog = format!(
            "{src}\nint main() {{ legacy::Holder<legacy::IB> h; return (h.m.v == 1 && legacy::use() == 9 && legacy::D{{}}.use_d() == 9) ? 0 : 1; }}\n"
        );
        for std_flag in ["-std=c++17", "-std=c++20"] {
            if let Some(code) = clang_compile_and_run(
                &dir,
                compat,
                std_flag,
                &format!("inline-retained-{}", &std_flag[5..]),
                &retained_prog,
            ) {
                assert_eq!(code, 0, "clang++-{compat} {std_flag} retained program failed");
            }
        }
        // (b) Moved TTP (`Holder`), inherited members (`D : legacy::Base`), and
        // `d.sf<int>()` compile and run in C++17 and C++20.
        let moved_ok_prog = "\
namespace legacy {
  inline namespace v1 { template <typename T> struct IB { int v = 1; }; }
  struct Base {
    template <typename T> static int sf() { return 4; }
    template <class T> struct NB { int v = 5; };
  };
}
namespace modern {
  template <template <class> class TT> struct Holder { TT<int> m; };
  struct D : legacy::Base {
    int use_d() { NB<int> n; return sf<int>() + n.v; }
  };
  int call_member(D d) { return d.sf<int>() + d.use_d(); }
}
int main() {
  modern::Holder<legacy::IB> h;
  return (h.m.v == 1 && modern::call_member(modern::D{}) == 13) ? 0 : 1;
}
";
        for std_flag in ["-std=c++17", "-std=c++20"] {
            if let Some(code) = clang_compile_and_run(
                &dir,
                compat,
                std_flag,
                &format!("inline-moved-ok-{}", &std_flag[5..]),
                moved_ok_prog,
            ) {
                assert_eq!(code, 0, "clang++-{compat} {std_flag} moved-ok program failed");
            }
        }
        // (c) Moved `IB<int>`, `&h2<int>`, and `M2::sh<int>(1)` fail in C++17 & C++20.
        let moved_bad_prog = "\
namespace legacy {
  inline namespace v1 { template <typename T> struct IB { int v = 1; }; }
  template <typename T> int h2(T) { return 1; }
  struct M2 { template <typename T> static int sh(T) { return 1; } };
}
namespace modern {
  int f() { IB<int> ib; int (*p)(int) = &h2<int>; return ib.v + p(1) + M2::sh<int>(1); }
}
";
        for std_flag in ["-std=c++17", "-std=c++20"] {
            clang_must_fail(
                &dir,
                compat,
                std_flag,
                &[],
                &format!("inline-moved-bad-{}", &std_flag[5..]),
                moved_bad_prog,
            );
        }
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins P2841 variable/concept TTP recognition, C++26 observer gating, retained/moved splits, controls, and clang 22 oracles"
)]
fn variable_and_concept_template_template_params_require_cxx26() {
    let dir = ScratchDir::new("p2841-ttp");
    let src = "\
namespace legacy {
  template <class> inline constexpr int vt = 7;
  template <class> concept CC = true;
  template <class, class> concept PairCC = true;
  template <class> struct Box { int v = 1; };
  // CUT
  template <template <class> auto VT> struct H { int m = VT<int>; };
  template <template <class> concept C> struct K { static constexpr bool b = C<int>; };
  template <template <class, class> concept C2, C2<int> T> struct W { static constexpr int w = 1; };
  template <template <class> class TT> struct TypeHolder { TT<int> m; };
  struct MemberOwner {
    template <template <class> auto MVT> int mf() { return MVT<int>; }
    template <template <class> concept MC> bool mg() { return MC<int>; }
  };
  int use() {
    H<vt> h;
    K<CC> k;
    W<PairCC, int> w;
    TypeHolder<Box> th;
    MemberOwner mo;
    return h.m + int(k.b) + w.w + th.m.v + mo.mf<vt>() + int(mo.mg<CC>()) + vt<int> + int(CC<int>);
  }
}
";
    parse_with(&dir, "22", "-std=c++26", true, src, |fe| {
        let var_ttp = ref_at(fe, src, "VT<int>;", "");
        let concept_ttp = ref_at(fe, src, "C<int>;", "");
        let constraint_concept_ttp = ref_at(fe, src, "C2<int> T>", "");
        let member_var_ttp = ref_at(fe, src, "MVT<int>;", "");
        let member_concept_ttp = ref_at(fe, src, "MC<int>;", "");
        let type_ttp = ref_at(fe, src, "TT<int> m;", "");
        let regular_vt = ref_at(fe, src, "vt<int> +", "");
        let regular_concept = ref_at(fe, src, "CC<int>);", "");

        // 1. Pin recognition bases and found_templates for all three TTP kinds
        // (including member templates so variable/concept TTPs are never
        // misclassified as ClassMemberTemplate).
        for (label, id, expected_kind) in [
            ("VT<int>", var_ttp, TemplateDeclKind::Variable),
            ("MVT<int>", member_var_ttp, TemplateDeclKind::Variable),
            ("C<int>", concept_ttp, TemplateDeclKind::Concept),
            ("C2<int>", constraint_concept_ttp, TemplateDeclKind::Concept),
            ("MC<int>", member_concept_ttp, TemplateDeclKind::Concept),
            ("TT<int>", type_ttp, TemplateDeclKind::TemplateTemplateParam),
        ] {
            let rec = fe.ast.written_refs.template_id_recognition(id).unwrap();
            assert!(
                matches!(
                    rec.basis,
                    TemplateIdRecognitionBasis::LookupFoundTemplate { kind, .. }
                        if kind == expected_kind
                ),
                "{label}: unexpected basis {:?}",
                rec.basis
            );
            assert_eq!(
                fe.ast.written_refs.template_id_found_templates(rec).len(),
                1,
                "{label}: expected 1 found template"
            );
        }

        // 2. Test both retained and moved splits.
        for (split_label, second_side) in
            [("retained", SplitSide::Retained), ("moved", SplitSide::Moved)]
        {
            let session = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Retained,
                second_side,
                "modern",
                &[],
            );

            // Variable and concept TTPs (P2841): certify at C++26 (both
            // retained and moved), refuse below C++26 with
            // `UnsupportedLanguageMode`.
            for (site_label, site) in [
                ("VT<int>", var_ttp),
                ("C<int>", concept_ttp),
                ("C2<int>", constraint_concept_ttp),
                ("MVT<int>", member_var_ttp),
                ("MC<int>", member_concept_ttp),
            ] {
                for std in [Std::Cxx03, Std::Cxx11, Std::Cxx14, Std::Cxx17, Std::Cxx20, Std::Cxx23]
                {
                    assert_eq!(
                        template_id_parse_admissible(&session, site, TemplateIdObserver::new(std)),
                        Err(R::UnsupportedLanguageMode),
                        "{split_label} {site_label} {std:?}: P2841 TTP requires C++26"
                    );
                }
                assert_eq!(
                    template_id_parse_admissible(&session, site, TemplateIdObserver::CXX26),
                    Ok(()),
                    "{split_label} {site_label}: C++26 must certify P2841 TTP"
                );
            }

            // Type TTP (`TtpKind::Type`): unchanged across C++11..=C++26.
            assert_eq!(
                template_id_parse_admissible(
                    &session,
                    type_ttp,
                    TemplateIdObserver::new(Std::Cxx03)
                ),
                Err(R::UnsupportedLanguageMode),
                "{split_label} TT<int> C++03"
            );
            for std in [Std::Cxx11, Std::Cxx14, Std::Cxx17, Std::Cxx20, Std::Cxx23, Std::Cxx26] {
                assert_eq!(
                    template_id_parse_admissible(&session, type_ttp, TemplateIdObserver::new(std)),
                    Ok(()),
                    "{split_label} TT<int> {std:?}"
                );
            }

            // Negative/edge controls: regular variable template `vt<int>` and
            // regular concept `CC<int>` still check projected lookup normally.
            if second_side == SplitSide::Retained {
                assert_eq!(
                    template_id_parse_admissible(&session, regular_vt, TemplateIdObserver::CXX11),
                    Err(R::UnsupportedLanguageMode),
                    "retained vt<int> requires C++14+"
                );
                assert_eq!(
                    template_id_parse_admissible(&session, regular_vt, TemplateIdObserver::CXX14),
                    Ok(()),
                    "retained vt<int> certifies in C++14"
                );
                assert_eq!(
                    template_id_parse_admissible(&session, regular_vt, TemplateIdObserver::CXX26),
                    Ok(()),
                    "retained vt<int> certifies in C++26"
                );
                assert_eq!(
                    template_id_parse_admissible(
                        &session,
                        regular_concept,
                        TemplateIdObserver::CXX17
                    ),
                    Err(R::UnsupportedLanguageMode),
                    "retained CC<int> requires C++20+"
                );
                assert_eq!(
                    template_id_parse_admissible(
                        &session,
                        regular_concept,
                        TemplateIdObserver::CXX20
                    ),
                    Ok(()),
                    "retained CC<int> certifies in C++20"
                );
                assert_eq!(
                    template_id_parse_admissible(
                        &session,
                        regular_concept,
                        TemplateIdObserver::CXX26
                    ),
                    Ok(()),
                    "retained CC<int> certifies in C++26"
                );
            } else {
                assert_eq!(
                    template_id_parse_admissible(&session, regular_vt, TemplateIdObserver::CXX26),
                    Err(R::NoTemplateFound),
                    "moved vt<int> must still refuse NoTemplateFound in C++26"
                );
                assert_eq!(
                    template_id_parse_admissible(
                        &session,
                        regular_concept,
                        TemplateIdObserver::CXX26
                    ),
                    Err(R::NoTemplateFound),
                    "moved CC<int> must still refuse NoTemplateFound in C++26"
                );
            }
        }
    });

    // 3. Clang 22 oracles: retained and moved P2841 programs compile and run in
    // C++26 and fail below C++26 (C++20 and C++23).
    let retained_prog = format!("{src}\nint main() {{ return legacy::use() == 26 ? 0 : 1; }}\n");
    if let Some(code) =
        clang_compile_and_run(&dir, "22", "-std=c++26", "p2841-retained-26", &retained_prog)
    {
        assert_eq!(code, 0, "clang++-22 -std=c++26 retained P2841 program failed");
    }
    for std_flag in ["-std=c++20", "-std=c++23"] {
        clang_must_fail(
            &dir,
            "22",
            std_flag,
            &[],
            &format!("p2841-retained-{}", &std_flag[5..]),
            &retained_prog,
        );
    }

    let moved_prog = "\
namespace legacy {
  template <class> inline constexpr int vt = 7;
  template <class> concept CC = true;
  template <class, class> concept PairCC = true;
  template <class> struct Box { int v = 1; };
}
namespace modern {
  template <template <class> auto VT> struct H { int m = VT<int>; };
  template <template <class> concept C> struct K { static constexpr bool b = C<int>; };
  template <template <class, class> concept C2, C2<int> T> struct W { static constexpr int w = 1; };
  template <template <class> class TT> struct TypeHolder { TT<int> m; };
  struct MemberOwner {
    template <template <class> auto MVT> int mf() { return MVT<int>; }
    template <template <class> concept MC> bool mg() { return MC<int>; }
  };
  int use() {
    H<legacy::vt> h;
    K<legacy::CC> k;
    W<legacy::PairCC, int> w;
    TypeHolder<legacy::Box> th;
    MemberOwner mo;
    return h.m + int(k.b) + w.w + th.m.v + mo.mf<legacy::vt>() + int(mo.mg<legacy::CC>());
  }
}
int main() { return modern::use() == 18 ? 0 : 1; }
";
    if let Some(code) =
        clang_compile_and_run(&dir, "22", "-std=c++26", "p2841-moved-26", moved_prog)
    {
        assert_eq!(code, 0, "clang++-22 -std=c++26 moved P2841 program failed");
    }
    for std_flag in ["-std=c++20", "-std=c++23"] {
        clang_must_fail(
            &dir,
            "22",
            std_flag,
            &[],
            &format!("p2841-moved-{}", &std_flag[5..]),
            moved_prog,
        );
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins P2841 TTP early-Ok against same-spelled outer entities, hiding names, and clang 22 oracles"
)]
fn variable_and_concept_ttp_outer_homonyms_and_hiding_names() {
    let dir = ScratchDir::new("p2841-ttp-hiding");
    let src = "\
namespace other { template <class> inline constexpr int VU = 200; template <class> concept CU = false; constexpr int W = 3; }
namespace legacy {
  template <class> inline constexpr int vt = 7; template <class> concept CC = true;
  template <class> inline constexpr int VT = 100; int C = 5; template <class> concept NC = false;
  using other::VU; using other::CU;
  template <int> constexpr auto lam = [](int i) { return i + 10; };
  struct B { static constexpr int X = 3; };
  // CUT
  template <template <class> auto VT> struct H { static constexpr int m = VT<int>; };
  template <template <class> concept C> struct K { static constexpr bool b = C<int>; };
  template <template <class> concept NC> struct K2 { static constexpr bool b = NC<int>; };
  template <template <class> auto VU> struct H3 { static constexpr int m = VU<int>; };
  template <template <int> auto X> struct E : B { static constexpr int f() { return X < 2 > (1); } };
  template <template <int> auto W> struct G { static constexpr int f() { using other::W; return W < 2 > (1); } };
  static_assert(H<vt>::m == 7 && K<CC>::b && K2<CC>::b && H3<vt>::m == 7 && E<lam>::f() == 0 && G<lam>::f() == 0);
  int nsuse() { return VT<int> + int(NC<int>); }
  int nsuse_vu() { return VU<int>; }
}
";
    parse_with(&dir, "22", "-std=c++26", true, src, |fe| {
        let h_vt = ref_at(fe, src, "m = VT<int>;", "m = ");
        let k_c = ref_at(fe, src, "b = C<int>;", "b = ");
        let k2_nc = ref_at(fe, src, "b = NC<int>;", "b = ");
        let h3_vu = ref_at(fe, src, "m = VU<int>;", "m = ");
        let e_x = ref_at(fe, src, "return X < 2 > (1);", "return ");
        let g_w = ref_at(fe, src, "return W < 2 > (1);", "return ");
        let ns_vt = ref_at(fe, src, "return VT<int> + int(NC<int>);", "return ");
        let ns_nc = ref_at(fe, src, "int(NC<int>);", "int(");
        let using_vu = ref_at(fe, src, "return VU<int>;", "return ");

        // 1. TTP sites must resolve to TemplateTemplateParm (not same-spelled
        // outer namespace entities or using-declarations).
        for (label, id, expected_kind) in [
            ("H::VT<int>", h_vt, TemplateDeclKind::Variable),
            ("K::C<int>", k_c, TemplateDeclKind::Concept),
            ("K2::NC<int>", k2_nc, TemplateDeclKind::Concept),
            ("H3::VU<int>", h3_vu, TemplateDeclKind::Variable),
        ] {
            let rec = fe.ast.written_refs.template_id_recognition(id).unwrap();
            assert!(
                matches!(
                    rec.basis,
                    TemplateIdRecognitionBasis::LookupFoundTemplate { kind, .. }
                        if kind == expected_kind
                ),
                "{label}: unexpected basis {:?}",
                rec.basis
            );
            let found = fe.ast.written_refs.template_id_found_templates(rec);
            assert_eq!(found.len(), 1, "{label}: expected 1 found template");
            assert_eq!(
                fe.ast.decls.get(fe.ast.strip_shadow(found[0])).kind(),
                kiln_ast::decl::DeclKind::TemplateTemplateParm,
                "{label}: must resolve specifically to TemplateTemplateParm"
            );
        }

        // 2. Hiding sites (`B::X` via [temp.local], block-scope `using other::W`)
        // parse as relational comparisons and carry no template-id recognition.
        for (label, id) in [("E::f X", e_x), ("G::f W", g_w)] {
            assert!(
                fe.ast.written_refs.template_id_recognition(id).is_none(),
                "{label}: hiding non-template name must carry no template-id recognition"
            );
            let loc = fe.ast.written_refs.get(id).range.lo;
            assert!(
                fe.ast.written_refs.template_id_recognition_at(loc).is_none(),
                "{label}: hiding non-template name must carry no recognition at loc"
            );
        }

        // 3. `nsuse` and `nsuse_vu` name the namespace-scope variable template,
        // concept, and `using other::VU` variable template, not the TTPs.
        let ns_vt_rec = fe.ast.written_refs.template_id_recognition(ns_vt).unwrap();
        let ns_vt_found = fe.ast.written_refs.template_id_found_templates(ns_vt_rec);
        assert_eq!(ns_vt_found.len(), 1);
        assert_eq!(
            fe.ast.decls.get(fe.ast.strip_shadow(ns_vt_found[0])).kind(),
            kiln_ast::decl::DeclKind::VarTemplate
        );
        let ns_nc_rec = fe.ast.written_refs.template_id_recognition(ns_nc).unwrap();
        let ns_nc_found = fe.ast.written_refs.template_id_found_templates(ns_nc_rec);
        assert_eq!(ns_nc_found.len(), 1);
        assert_eq!(
            fe.ast.decls.get(fe.ast.strip_shadow(ns_nc_found[0])).kind(),
            kiln_ast::decl::DeclKind::Concept
        );
        let using_vu_rec = fe.ast.written_refs.template_id_recognition(using_vu).unwrap();
        assert!(matches!(
            using_vu_rec.basis,
            TemplateIdRecognitionBasis::LookupFoundTemplate {
                kind: TemplateDeclKind::Variable,
                ..
            }
        ));
        let using_vu_found = fe.ast.written_refs.template_id_found_templates(using_vu_rec);
        assert_eq!(using_vu_found.len(), 1);
        assert_eq!(
            fe.ast.decls.get(fe.ast.strip_shadow(using_vu_found[0])).kind(),
            kiln_ast::decl::DeclKind::VarTemplate
        );
        assert!(
            fe.ast.written_refs.routes(using_vu).iter().any(|rt| {
                fe.ast.decls.get(rt.found).kind() == kiln_ast::decl::DeclKind::UsingShadow
            }),
            "nsuse_vu VU<int> must record its using-declaration shadow route"
        );

        // 4. Test both Retained and Moved splits.
        for (split_label, second_side) in
            [("retained", SplitSide::Retained), ("moved", SplitSide::Moved)]
        {
            let session = cut_two_segments(
                fe,
                src,
                "legacy",
                "// CUT",
                SplitSide::Retained,
                second_side,
                "modern",
                &[],
            );

            for (site_label, site) in [
                ("H::VT<int>", h_vt),
                ("K::C<int>", k_c),
                ("K2::NC<int>", k2_nc),
                ("H3::VU<int>", h3_vu),
            ] {
                for std in [Std::Cxx11, Std::Cxx14, Std::Cxx17, Std::Cxx20, Std::Cxx23] {
                    assert_eq!(
                        template_id_parse_admissible(&session, site, TemplateIdObserver::new(std)),
                        Err(R::UnsupportedLanguageMode),
                        "{split_label} {site_label} {std:?}: P2841 TTP requires C++26"
                    );
                }
                assert_eq!(
                    template_id_parse_admissible(&session, site, TemplateIdObserver::CXX26),
                    Ok(()),
                    "{split_label} {site_label}: C++26 must certify TTP"
                );
            }

            // Hiding sites followed by `<` without a recognition record fail
            // closed with `NoEvidence` (never early-Ok).
            for (site_label, site) in [("E::f X", e_x), ("G::f W", g_w)] {
                assert_eq!(
                    template_id_parse_admissible(&session, site, TemplateIdObserver::CXX26),
                    Err(R::NoEvidence),
                    "{split_label} {site_label}: unrecorded name before `<` must fail closed"
                );
            }

            // Namespace-scope `VT<int>` and `NC<int>` in `nsuse` keep normal
            // lookup (no TTP early-Ok).
            if second_side == SplitSide::Retained {
                assert_eq!(
                    template_id_parse_admissible(&session, ns_vt, TemplateIdObserver::CXX11),
                    Err(R::UnsupportedLanguageMode),
                    "retained nsuse VT<int> requires C++14+"
                );
                assert_eq!(
                    template_id_parse_admissible(&session, ns_vt, TemplateIdObserver::CXX14),
                    Ok(()),
                    "retained nsuse VT<int> certifies in C++14"
                );
                assert_eq!(
                    template_id_parse_admissible(&session, ns_vt, TemplateIdObserver::CXX26),
                    Ok(()),
                    "retained nsuse VT<int> certifies in C++26"
                );
                assert_eq!(
                    template_id_parse_admissible(&session, ns_nc, TemplateIdObserver::CXX17),
                    Err(R::UnsupportedLanguageMode),
                    "retained nsuse NC<int> requires C++20+"
                );
                assert_eq!(
                    template_id_parse_admissible(&session, ns_nc, TemplateIdObserver::CXX20),
                    Ok(()),
                    "retained nsuse NC<int> certifies in C++20"
                );
                assert_eq!(
                    template_id_parse_admissible(&session, ns_nc, TemplateIdObserver::CXX26),
                    Ok(()),
                    "retained nsuse NC<int> certifies in C++26"
                );
            } else {
                assert_eq!(
                    (
                        template_id_parse_admissible(&session, ns_vt, TemplateIdObserver::CXX26),
                        template_id_parse_admissible(&session, ns_nc, TemplateIdObserver::CXX26),
                        template_id_parse_admissible(&session, using_vu, TemplateIdObserver::CXX26),
                    ),
                    (Err(R::NoTemplateFound), Err(R::NoTemplateFound), Err(R::NoTemplateFound)),
                    "moved nsuse VT<int>, NC<int>, and nsuse_vu VU<int> must refuse NoTemplateFound"
                );
            }
        }
    });

    // 5. Clang 22 compile+run oracles (-std=c++26) for retained and moved
    // programs, plus compile-fail oracles for moved `nsuse` and `nsuse_vu`.
    let retained_prog = format!(
        "{src}\nint main() {{ return (legacy::nsuse() == 100 && legacy::nsuse_vu() == 200) ? 0 : 1; }}\n"
    );
    if let Some(code) = clang_compile_and_run_extra(
        &dir,
        "22",
        "-std=c++26",
        &["-Wno-parentheses"],
        "p2841-hiding-retained-26",
        &retained_prog,
    ) {
        assert_eq!(code, 0, "clang++-22 -std=c++26 retained hiding/homonym program failed");
    }

    let moved_prog = "\
namespace other { template <class> inline constexpr int VU = 200; template <class> concept CU = false; constexpr int W = 3; }
namespace legacy {
  template <class> inline constexpr int vt = 7; template <class> concept CC = true;
  template <class> inline constexpr int VT = 100; int C = 5; template <class> concept NC = false;
  using other::VU; using other::CU;
  template <int> constexpr auto lam = [](int i) { return i + 10; };
  struct B { static constexpr int X = 3; };
}
namespace modern {
  template <template <class> auto VT> struct H { static constexpr int m = VT<int>; };
  template <template <class> concept C> struct K { static constexpr bool b = C<int>; };
  template <template <class> concept NC> struct K2 { static constexpr bool b = NC<int>; };
  template <template <class> auto VU> struct H3 { static constexpr int m = VU<int>; };
  template <template <int> auto X> struct E : legacy::B { static constexpr int f() { return X < 2 > (1); } };
  template <template <int> auto W> struct G { static constexpr int f() { using other::W; return W < 2 > (1); } };
  static_assert(H<legacy::vt>::m == 7 && K<legacy::CC>::b && K2<legacy::CC>::b && H3<legacy::vt>::m == 7 && E<legacy::lam>::f() == 0 && G<legacy::lam>::f() == 0);
}
int main() {
  return (modern::H<legacy::vt>::m == 7 && modern::K<legacy::CC>::b
          && modern::K2<legacy::CC>::b && modern::H3<legacy::vt>::m == 7
          && modern::E<legacy::lam>::f() == 0 && modern::G<legacy::lam>::f() == 0) ? 0 : 1;
}
";
    if let Some(code) = clang_compile_and_run_extra(
        &dir,
        "22",
        "-std=c++26",
        &["-Wno-parentheses"],
        "p2841-hiding-moved-26",
        moved_prog,
    ) {
        assert_eq!(code, 0, "clang++-22 -std=c++26 moved hiding/homonym program failed");
    }

    let moved_nsuse_bad = "\
namespace legacy {
  template <class> inline constexpr int VT = 100;
  template <class> concept NC = false;
}
namespace modern {
  int nsuse() { return VT<int> + int(NC<int>); }
}
";
    clang_must_fail(&dir, "22", "-std=c++26", &[], "p2841-hiding-moved-nsuse-26", moved_nsuse_bad);

    let moved_nsuse_vu_bad = "\
namespace other { template <class> inline constexpr int VU = 200; }
namespace legacy { using other::VU; }
namespace modern {
  int nsuse_vu() { return VU<int>; }
}
";
    clang_must_fail(
        &dir,
        "22",
        "-std=c++26",
        &[],
        "p2841-hiding-moved-nsuse-vu-26",
        moved_nsuse_vu_bad,
    );
}
