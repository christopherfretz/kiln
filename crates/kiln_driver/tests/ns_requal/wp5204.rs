//! Parse-classified `)` root-boundary checks for leading `::` edits
//! ([stmt.select], [stmt.iter], [expr.new], [expr.cast], [temp.pre],
//! [dcl.align], [dcl.type.decltype]).

use std::process::Command;

use kiln_driver::placement_certificate;

use super::*;

fn parse_with_std<T: Send>(
    path: &Path,
    src: &str,
    std_flag: &str,
    compat: u8,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let args = [
        std_flag.to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let report = run_front_end("kiln++", &args, options(), |fe| check(fe)).unwrap();
    assert_eq!(report.errors, 0, "{:?}\n{src}", report.first_error);
    report.value.expect("no translation unit")
}

fn clang_check(path: &Path, std_flag: &str, compat: u8, accept: bool, run: bool) {
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let mut cmd = Command::new(&compiler);
    cmd.arg(std_flag);
    if run && accept {
        cmd.arg(path).arg("-o").arg(&exe);
    } else {
        cmd.arg("-fsyntax-only").arg(path);
    }
    let result = match cmd.output() {
        Ok(result) => result,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => panic!("{compiler}: {e}"),
    };
    assert_eq!(
        result.status.success(),
        accept,
        "{compiler} {std_flag} {}: {}",
        path.display(),
        String::from_utf8_lossy(&result.stderr)
    );
    if accept && run {
        let status = Command::new(&exe).status().unwrap();
        assert!(status.success(), "edited program failed under {compiler}: {status}");
    }
}

fn spelled_rows(fe: &FrontEnd<'_, '_>, offset: usize, role: RefRole) -> Vec<WrittenRefId> {
    let at = Some((fe.main_file.unwrap(), u32::try_from(offset).unwrap()));
    let mut rows: Vec<_> = fe
        .ast
        .written_refs
        .iter()
        .filter(|(_, r)| {
            r.role == role
                && !r.range.lo.is_file()
                && fe.sm.offset_of(fe.sm.spelling_loc(r.range.lo)) == at
        })
        .map(|(id, r)| (r.range.lo, id))
        .collect();
    rows.sort_unstable();
    rows.into_iter().map(|(_, id)| id).collect()
}

const CONTROL_FLOW_AND_NEW_SRC: &str = "\
using size_t = decltype(sizeof(0));
void* operator new(size_t, void* p) noexcept { return p; }
void* operator new(size_t, void* p, int) noexcept { return p; }
void* operator new[](size_t, void* p) noexcept { return p; }

namespace legacy {
struct S { int v = 0; };
int counter = 0;
int val = 7;
bool flag() { return true; }
void hit() { ++counter; }
void add(int x) { counter += x; }
}
using Alias = long;

int main() {
  bool cond = true;
  if (cond) legacy::hit();
  if (cond)legacy::hit();
  if constexpr (true) legacy::hit();
  if (int k = 1; k > 0) legacy::hit();
  if (cond) legacy::S local_s{1};
  if (legacy::flag()) legacy::hit();
  if (sizeof(int)) legacy::hit();
  if ((cond)) legacy::hit();
  int loop_n = 2;
  while (loop_n-- > 0) legacy::hit();
  for (int i = 0; i < 1; ++i) legacy::hit();
  if (false) for (;;) legacy::hit();
  int arr[2] = {1, 2};
  for (int v : arr) legacy::add(v);
  for (int base = 1; int v : arr) legacy::add(base + v);
  switch (0) legacy::hit();
  switch (int s = 0; s) legacy::hit();

  alignas(legacy::S) char buf[sizeof(legacy::S) * 4];
  legacy::S* p1 = new (buf) legacy::S{10};
  int v1 = p1->v;
  legacy::S* p2 = new (buf)legacy::S{11};
  int v2 = p2->v;
  legacy::S* p3 = ::new (buf) legacy::S{12};
  int v3 = p3->v;
  legacy::S* p4 = new (buf, 7) legacy::S{13};
  int v4 = p4->v;
  legacy::S* p5 = new (buf) legacy::S[2];

  int c1 = (int) legacy::val;
  long c2 = (long)legacy::val;
  Alias c3 = (Alias) legacy::val;

  return (legacy::counter == 18 && v1 == 10 && v2 == 11 && v3 == 12 && v4 == 13
          && p5[0].v == 0 && c1 + c2 + c3 == 21) ? 0 : 1;
}
";

/// `)` closing `if`/`if constexpr`/`while`/`for`/range-`for`/`switch`
/// conditions, placement-`new` argument lists, and C-style casts all admit
/// an added leading `::` (both spaced and adjacent `)::` forms).
#[test]
fn control_flow_and_placement_new_admit_rooted_qualifier() {
    let scratch = Scratch::new();
    let path = scratch.write("control-flow-and-new.cpp", CONTROL_FLOW_AND_NEW_SRC);
    let cases = [
        ("if (cond) legacy::hit();", "if (cond) legacy::", RefRole::Expr),
        ("if (cond)legacy::hit();", "if (cond)legacy::", RefRole::Expr),
        ("if constexpr (true) legacy::hit();", "if constexpr (true) legacy::", RefRole::Expr),
        ("if (int k = 1; k > 0) legacy::hit();", "if (int k = 1; k > 0) legacy::", RefRole::Expr),
        ("if (cond) legacy::S local_s{1};", "if (cond) legacy::", RefRole::Type),
        ("if (legacy::flag()) legacy::hit();", "if (legacy::flag()) legacy::", RefRole::Expr),
        ("if (sizeof(int)) legacy::hit();", "if (sizeof(int)) legacy::", RefRole::Expr),
        ("if ((cond)) legacy::hit();", "if ((cond)) legacy::", RefRole::Expr),
        ("while (loop_n-- > 0) legacy::hit();", "while (loop_n-- > 0) legacy::", RefRole::Expr),
        (
            "for (int i = 0; i < 1; ++i) legacy::hit();",
            "for (int i = 0; i < 1; ++i) legacy::",
            RefRole::Expr,
        ),
        ("for (;;) legacy::hit();", "for (;;) legacy::", RefRole::Expr),
        ("for (int v : arr) legacy::add(v);", "for (int v : arr) legacy::", RefRole::Expr),
        (
            "for (int base = 1; int v : arr) legacy::add(base + v);",
            "for (int base = 1; int v : arr) legacy::",
            RefRole::Expr,
        ),
        ("switch (0) legacy::hit();", "switch (0) legacy::", RefRole::Expr),
        ("switch (int s = 0; s) legacy::hit();", "switch (int s = 0; s) legacy::", RefRole::Expr),
        ("new (buf) legacy::S{10};", "new (buf) legacy::", RefRole::Type),
        ("new (buf)legacy::S{11};", "new (buf)legacy::", RefRole::Type),
        ("::new (buf) legacy::S{12};", "::new (buf) legacy::", RefRole::Type),
        ("new (buf, 7) legacy::S{13};", "new (buf, 7) legacy::", RefRole::Type),
        ("new (buf) legacy::S[2];", "new (buf) legacy::", RefRole::Type),
        ("(int) legacy::val;", "(int) legacy::", RefRole::Expr),
        ("(long)legacy::val;", "(long)legacy::", RefRole::Expr),
        ("(Alias) legacy::val;", "(Alias) legacy::", RefRole::Expr),
    ];

    for compat in [19, 22] {
        parse_at_compat(&path, CONTROL_FLOW_AND_NEW_SRC, compat, |fe, _, _| {
            let ast = fe.ast;
            let target = NsRef::Real(ns(ast, &["legacy"]));
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            for (needle, prefix, role) in cases {
                let off = CONTROL_FLOW_AND_NEW_SRC.find(needle).unwrap() + prefix.len();
                let id = row(fe, off, role);
                let spelled = respell_admissible(&session, id, 1, target, true)
                    .unwrap_or_else(|r| panic!("compat {compat} `{needle}` refused: {r:?}"));
                assert_eq!(spell(ast, &spelled, true), "::legacy::", "compat {compat} `{needle}`");
            }
        });

        let rewritten = CONTROL_FLOW_AND_NEW_SRC
            .replace(") legacy::", ") ::legacy::")
            .replace(")legacy::", ")::legacy::");
        let rewritten_path =
            scratch.write(&format!("control-flow-rewritten-{compat}.cpp"), &rewritten);
        clang_check(&rewritten_path, "-std=c++20", compat, true, true);
        parse_at_compat(&rewritten_path, &rewritten, compat, |_, _, _| {});
    }
}

const ATTR_AND_REQ_SRC: &str = "\
namespace legacy {
struct S { int v = 0; };
template<class T> concept Any = true;
}

alignas(16) legacy::S aligned_var{1};
alignas(sizeof(int))legacy::S aligned_adj{2};
__attribute__((unused)) legacy::S attr_var{3};
__attribute__((aligned(16)))legacy::S attr_adj{4};

template <class T> requires (sizeof(T) > 0) legacy::S req_paren() { return {5}; }
template <class T> requires (sizeof(T) > 0)legacy::S req_paren_adj() { return {6}; }
template <class T> requires true && (sizeof(T) > 0) legacy::S req_and_paren() { return {7}; }
template <class... Ts> requires (legacy::Any<Ts> && ...) legacy::S req_fold() { return {8}; }
template <class T> requires __is_trivially_destructible(T) legacy::S req_trait() { return {9}; }

int main() {
  int sum = aligned_var.v + aligned_adj.v + attr_var.v + attr_adj.v
      + req_paren<int>().v + req_paren_adj<int>().v + req_and_paren<int>().v
      + req_fold<int, long>().v + req_trait<int>().v;
  return sum == 45 ? 0 : 1;
}
";

/// `)` closing `alignas(...)`, GNU `__attribute__((...))`, and parenthesized,
/// fold, or builtin-trait `requires`-clauses admit an added leading `::`.
#[test]
fn attributes_and_requires_clauses_admit_rooted_qualifier() {
    let scratch = Scratch::new();
    let path = scratch.write("attrs-and-requires.cpp", ATTR_AND_REQ_SRC);
    let cases = [
        ("alignas(16) legacy::S aligned_var", "alignas(16) legacy::"),
        ("alignas(sizeof(int))legacy::S aligned_adj", "alignas(sizeof(int))legacy::"),
        ("__attribute__((unused)) legacy::S attr_var", "__attribute__((unused)) legacy::"),
        ("__attribute__((aligned(16)))legacy::S attr_adj", "__attribute__((aligned(16)))legacy::"),
        ("requires (sizeof(T) > 0) legacy::S req_paren", "requires (sizeof(T) > 0) legacy::"),
        ("requires (sizeof(T) > 0)legacy::S req_paren_adj", "requires (sizeof(T) > 0)legacy::"),
        (
            "requires true && (sizeof(T) > 0) legacy::S req_and_paren",
            "requires true && (sizeof(T) > 0) legacy::",
        ),
        (
            "requires (legacy::Any<Ts> && ...) legacy::S req_fold",
            "requires (legacy::Any<Ts> && ...) legacy::",
        ),
        (
            "requires __is_trivially_destructible(T) legacy::S req_trait",
            "requires __is_trivially_destructible(T) legacy::",
        ),
    ];

    for compat in [19, 22] {
        parse_at_compat(&path, ATTR_AND_REQ_SRC, compat, |fe, _, _| {
            let ast = fe.ast;
            let target = NsRef::Real(ns(ast, &["legacy"]));
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            for (needle, prefix) in cases {
                let off = ATTR_AND_REQ_SRC.find(needle).unwrap() + prefix.len();
                let id = row(fe, off, RefRole::Type);
                let spelled = respell_admissible(&session, id, 1, target, true)
                    .unwrap_or_else(|r| panic!("compat {compat} `{needle}` refused: {r:?}"));
                assert_eq!(spell(ast, &spelled, true), "::legacy::", "compat {compat} `{needle}`");
            }
        });

        let rewritten = ATTR_AND_REQ_SRC
            .replace(") legacy::", ") ::legacy::")
            .replace(")legacy::", ")::legacy::");
        let rewritten_path =
            scratch.write(&format!("attrs-and-requires-rewritten-{compat}.cpp"), &rewritten);
        clang_check(&rewritten_path, "-std=c++20", compat, true, true);
        parse_at_compat(&rewritten_path, &rewritten, compat, |_, _, _| {});
    }
}

const NEGATIVE_SRC: &str = "\
using size_t = decltype(sizeof(0));
void* operator new(size_t, void* p) noexcept { return p; }

namespace legacy {
struct S { int v = 0; };
enum E : int { E0 = 0 };
int val = 1;
void hit() {}
S make_dt();
decltype(auto) make_dta();
int make_ut();
S make_attr_dt();
template <class T> requires (sizeof(T) > 0) decltype(T{}) make_req_dt();
S make_macro_dt();
}

decltype(legacy::S{}) legacy::make_dt() { return {}; }
decltype(auto) legacy::make_dta() { return 0; }
__underlying_type(legacy::E) legacy::make_ut() { return 0; }
__attribute__((unused)) decltype(legacy::S{}) legacy::make_attr_dt() { return {}; }
template <class T> requires (sizeof(T) > 0) decltype(T{}) legacy::make_req_dt() { return {}; }

#define IF(c) if (c)
#define DT(x) decltype(x)
#define CAST(T) (T)
#define ALIGN(n) alignas(n)
#define ATTR(a) __attribute__((a))
#define REQ(e) requires (e)
#define PLACE(p) (p)
#define EMPTY(x)

DT(legacy::S{}) legacy::make_macro_dt() { return {}; }
ALIGN(16) legacy::S m_aligned{0};
ATTR(unused) legacy::S m_attr{0};
template <class T> REQ(sizeof(T) > 0) legacy::S m_req() { return {0}; }

int main() {
  alignas(legacy::S) char buf[sizeof(legacy::S)];
  IF(true) legacy::hit();
  if (true) EMPTY(1) legacy::hit();
  auto* p = new PLACE(buf) legacy::S{1};
  (void)p;
  return CAST(int) legacy::val - 1 + m_req<legacy::S>().v + legacy::make_req_dt<legacy::S>().v;
}
";

/// `decltype(...)`, `decltype(auto)`, builtin type-transform traits,
/// `decltype(...)` preceded by a safe attribute or `requires`-clause, and
/// macro-produced or macro-intervening `)` MUST refuse with `QualifierGlues`.
#[test]
fn gluing_and_macro_rparens_refuse_as_glue() {
    let scratch = Scratch::new();
    let path = scratch.write("negative-rparens.cpp", NEGATIVE_SRC);
    let refused = [
        (
            "decltype(legacy::S{}) legacy::make_dt",
            "decltype(legacy::S{}) legacy::",
            RefRole::Redecl,
        ),
        ("decltype(auto) legacy::make_dta", "decltype(auto) legacy::", RefRole::Redecl),
        (
            "__underlying_type(legacy::E) legacy::make_ut",
            "__underlying_type(legacy::E) legacy::",
            RefRole::Redecl,
        ),
        (
            "__attribute__((unused)) decltype(legacy::S{}) legacy::make_attr_dt",
            "__attribute__((unused)) decltype(legacy::S{}) legacy::",
            RefRole::Redecl,
        ),
        (
            "requires (sizeof(T) > 0) decltype(T{}) legacy::make_req_dt",
            "requires (sizeof(T) > 0) decltype(T{}) legacy::",
            RefRole::Redecl,
        ),
        ("DT(legacy::S{}) legacy::make_macro_dt", "DT(legacy::S{}) legacy::", RefRole::Redecl),
        ("ALIGN(16) legacy::S m_aligned", "ALIGN(16) legacy::", RefRole::Type),
        ("ATTR(unused) legacy::S m_attr", "ATTR(unused) legacy::", RefRole::Type),
        ("REQ(sizeof(T) > 0) legacy::S m_req", "REQ(sizeof(T) > 0) legacy::", RefRole::Type),
        ("IF(true) legacy::hit();", "IF(true) legacy::", RefRole::Expr),
        ("if (true) EMPTY(1) legacy::hit();", "if (true) EMPTY(1) legacy::", RefRole::Expr),
        ("new PLACE(buf) legacy::S{1};", "new PLACE(buf) legacy::", RefRole::Type),
        ("CAST(int) legacy::val", "CAST(int) legacy::", RefRole::Expr),
    ];

    for compat in [19, 22] {
        parse_at_compat(&path, NEGATIVE_SRC, compat, |fe, _, _| {
            let ast = fe.ast;
            let target = NsRef::Real(ns(ast, &["legacy"]));
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            for (needle, prefix, role) in refused {
                let off = NEGATIVE_SRC.find(needle).unwrap() + prefix.len();
                let id = row(fe, off, role);
                assert_eq!(
                    respell_admissible(&session, id, 1, target, true),
                    Err(RequalReason::QualifierGlues),
                    "compat {compat} `{needle}` must refuse as QualifierGlues"
                );
            }
        });

        clang_check(&path, "-std=c++20", compat, true, true);
        for (label, from, to) in [
            (
                "dt",
                "decltype(legacy::S{}) legacy::make_dt",
                "decltype(legacy::S{}) ::legacy::make_dt",
            ),
            (
                "attr-dt",
                "decltype(legacy::S{}) legacy::make_attr_dt",
                "decltype(legacy::S{}) ::legacy::make_attr_dt",
            ),
            ("req-dt", "decltype(T{}) legacy::make_req_dt", "decltype(T{}) ::legacy::make_req_dt"),
        ] {
            let bad = NEGATIVE_SRC.replace(from, to);
            let bad_path = scratch.write(&format!("bad-{label}-{compat}.cpp"), &bad);
            clang_check(&bad_path, "-std=c++20", compat, false, false);
        }
    }
}

/// GNU `__typeof__(...)` stays fail-closed (`QualifierGlues`).
#[test]
fn gnu_typeof_rparen_refuses_as_glue() {
    const SRC: &str = "\
namespace legacy {
struct S { int v = 0; };
S make_to();
}
__typeof__(legacy::S{}) legacy::make_to() { return {0}; }
int main() { return legacy::make_to().v; }
";
    let scratch = Scratch::new();
    let path = scratch.write("gnu-typeof.cpp", SRC);
    for compat in [19, 22] {
        parse_with_std(&path, SRC, "-std=gnu++20", compat, |fe| {
            let ast = fe.ast;
            let target = NsRef::Real(ns(ast, &["legacy"]));
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let off = SRC.find("__typeof__(legacy::S{}) legacy::make_to").unwrap()
                + "__typeof__(legacy::S{}) legacy::".len();
            let id = row(fe, off, RefRole::Redecl);
            assert_eq!(
                respell_admissible(&session, id, 1, target, true),
                Err(RequalReason::QualifierGlues),
                "compat {compat}: __typeof__ must refuse as QualifierGlues"
            );
        });
        clang_check(&path, "-std=gnu++20", compat, true, true);
    }
}

const MACRO_LANDING_SRC: &str = "\
namespace legacy {
struct S { int v = 0; };
int counter = 0;
int val = 5;
void hit() { ++counter; }
S make_dt();
}

#define CALL(fn) fn()
#define USE(x) x
#define IF(c) if (c)
#define BODY_IF(c) if (c) legacy::hit()
#define DECL(fn) fn()

decltype(legacy::S{}) DECL(legacy::make_dt) { return {0}; }

int main() {
  if (true) CALL(legacy::hit);
  IF(true) CALL(legacy::hit);
  BODY_IF(true);
  int x = (int) USE(legacy::val);
  return (legacy::counter == 3 && x == 5) ? 0 : 1;
}
";

/// Macro landings (`placement_certificate`) admit a file-spelled parsed
/// non-gluing `)` predecessor (`if (...)`, `(int)`) and refuse `decltype(...)`,
/// macro-produced `)`, and replacement-list `)`.
#[test]
fn macro_landings_respect_parsed_rparen_classification() {
    let scratch = Scratch::new();
    let path = scratch.write("macro-landing-rparen.cpp", MACRO_LANDING_SRC);
    for compat in [19, 22] {
        parse_at_compat(&path, MACRO_LANDING_SRC, compat, |fe, _, _| {
            let ast = fe.ast;
            let target = NsRef::Real(ns(ast, &["legacy"]));
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);

            // Admitted: file-spelled `if (true)` `)` before `CALL(legacy::hit)`.
            let ok_if_rows = spelled_rows(
                fe,
                MACRO_LANDING_SRC.find("if (true) CALL(legacy::hit)").unwrap()
                    + "if (true) CALL(legacy::".len(),
                RefRole::Expr,
            );
            assert_eq!(ok_if_rows.len(), 1);
            let cert = placement_certificate(&session, ok_if_rows[0], 1, target, true).unwrap();
            assert_eq!(cert.admissible(), Ok(()), "compat {compat}: if-landing should certify");

            // Admitted: file-spelled `(int)` `)` before `USE(legacy::val)`.
            let ok_cast_rows = spelled_rows(
                fe,
                MACRO_LANDING_SRC.find("(int) USE(legacy::val)").unwrap()
                    + "(int) USE(legacy::".len(),
                RefRole::Expr,
            );
            assert_eq!(ok_cast_rows.len(), 1);
            let cert = placement_certificate(&session, ok_cast_rows[0], 1, target, true).unwrap();
            assert_eq!(cert.admissible(), Ok(()), "compat {compat}: cast-landing should certify");

            // Refused: `decltype(...)` `)` before `DECL(legacy::make_dt)`.
            let bad_dt_rows = spelled_rows(
                fe,
                MACRO_LANDING_SRC.find("DECL(legacy::make_dt)").unwrap() + "DECL(legacy::".len(),
                RefRole::Redecl,
            );
            assert_eq!(bad_dt_rows.len(), 1);
            let cert = placement_certificate(&session, bad_dt_rows[0], 1, target, true).unwrap();
            assert_eq!(
                cert.admissible(),
                Err(RequalReason::QualifierGlues),
                "compat {compat}: decltype-landing must refuse"
            );

            // Refused: macro-produced `)` from `IF(true)` before `CALL(legacy::hit)`.
            let bad_if_rows = spelled_rows(
                fe,
                MACRO_LANDING_SRC.find("IF(true) CALL(legacy::hit)").unwrap()
                    + "IF(true) CALL(legacy::".len(),
                RefRole::Expr,
            );
            assert_eq!(bad_if_rows.len(), 1);
            let cert = placement_certificate(&session, bad_if_rows[0], 1, target, true).unwrap();
            assert_eq!(
                cert.admissible(),
                Err(RequalReason::QualifierGlues),
                "compat {compat}: macro-produced if-landing must refuse"
            );

            // Refused: replacement-list `)` in `#define BODY_IF(c) if (c) legacy::hit()`.
            let bad_body_rows = spelled_rows(
                fe,
                MACRO_LANDING_SRC.find("if (c) legacy::hit()").unwrap() + "if (c) legacy::".len(),
                RefRole::Expr,
            );
            assert_eq!(bad_body_rows.len(), 1);
            assert_eq!(
                placement_certificate(&session, bad_body_rows[0], 1, target, true),
                Err(RequalReason::QualifierGlues),
                "compat {compat}: macro-body ) must refuse"
            );
        });

        let rewritten = MACRO_LANDING_SRC
            .replace("if (true) CALL(legacy::hit);", "if (true) CALL(::legacy::hit);")
            .replace("USE(legacy::val)", "USE(::legacy::val)");
        let rewritten_path = scratch.write(&format!("macro-landing-ok-{compat}.cpp"), &rewritten);
        clang_check(&rewritten_path, "-std=c++20", compat, true, true);
        let bad_dt = MACRO_LANDING_SRC.replace("DECL(legacy::make_dt)", "DECL(::legacy::make_dt)");
        let bad_dt_path = scratch.write(&format!("macro-landing-bad-dt-{compat}.cpp"), &bad_dt);
        clang_check(&bad_dt_path, "-std=c++20", compat, false, false);
    }
}
