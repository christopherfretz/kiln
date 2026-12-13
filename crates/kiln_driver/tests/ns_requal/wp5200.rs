//! Root-boundary classification for leading `::` edits
//! ([lex.key], [lex.digraph], [lex.pptoken], [expr.prim.id.qual], [over.oper]).

use std::process::Command;

use kiln_driver::{OpeningWrapSegment, SplitSide, placement_certificate};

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

/// Repro (`friend`, `constexpr`, `public` before an added `::` when `Base::legacy`
/// shadows relative `legacy::`): all sites certify rooted `::legacy::` under a
/// `legacy` -> `acme` split where `Code` and `Base` stay in `legacy`.
#[test]
fn repro_keyword_specifiers_admit_rooted_qualifier() {
    const SRC: &str = "\
namespace legacy {
struct Code { int c; };
struct Base { struct legacy { int unused; }; int b = 1; };
class User : public Base {
public:
  friend Code code_of(const User &u) { return Code{u.b}; }
  static int twice() { static constexpr Code K{2}; return K.c; }
};
}
int main() {
  legacy::User u;
  return code_of(u).c == 1 && legacy::User::twice() == 2 ? 0 : 1;
}
";
    let scratch = Scratch::new();
    let path = scratch.write("repro.cpp", SRC);
    for compat in [19, 22] {
        let prefixes = parse_at_compat(&path, SRC, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = ns(ast, &["legacy"]);
            let opening = ast.namespace_defs().find(|n| ast.first(n.decl) == legacy).unwrap();
            let cut = fe.sm.loc(
                fe.main_file.unwrap(),
                u32::try_from(SRC.find("class User").unwrap()).unwrap(),
            );
            let segments = [
                OpeningWrapSegment {
                    opening: opening.decl,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Retained,
                },
                OpeningWrapSegment {
                    opening: opening.decl,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Moved,
                },
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[opening.decl],
                &segments,
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let target = NsRef::Real(legacy);
            let sites = [
                (SRC.find("public Base").unwrap() + "public ".len(), RefRole::Base),
                (SRC.find("friend Code").unwrap() + "friend ".len(), RefRole::Type),
                (SRC.find("return Code").unwrap() + "return ".len(), RefRole::Type),
                (SRC.find("constexpr Code").unwrap() + "constexpr ".len(), RefRole::Type),
            ];
            sites.map(|(off, role)| {
                let id = row(fe, off, role);
                // Inside `User`'s body, `Base::legacy` shadows relative
                // `legacy::Code` so unrooted fails; rooted `::legacy::`
                // bypasses class scope and certifies after `public`, `friend`,
                // `return`, and `constexpr`.
                if role != RefRole::Base {
                    assert!(
                        requal_admissible(&session, id, target, false).is_err(),
                        "compat {compat} offset {off} unrooted should not certify"
                    );
                }
                let path = requal_admissible(&session, id, target, true)
                    .unwrap_or_else(|r| panic!("compat {compat} offset {off}: {r:?}"));
                spell(ast, &path, true)
            })
        });
        assert_eq!(prefixes, ["::legacy::", "::legacy::", "::legacy::", "::legacy::"]);
        let edited = SRC
            .replace(
                "class User : public Base",
                "}\nnamespace acme {\nclass User : public ::legacy::Base",
            )
            .replace("friend Code", "friend ::legacy::Code")
            .replace("return Code", "return ::legacy::Code")
            .replace("constexpr Code", "constexpr ::legacy::Code")
            .replace("legacy::User", "acme::User");
        let edited_path = scratch.write(&format!("repro-edited-{compat}.cpp"), &edited);
        clang_check(&edited_path, "-std=c++20", compat, true, true);
        parse_at_compat(&edited_path, &edited, compat, |_, _, _| {});
    }
}

const ADMITTED_SRC: &str = "\
namespace std {
  template<class R, class... Args> struct coroutine_traits {
    using promise_type = typename R::promise_type;
  };
  template<class P = void> struct coroutine_handle;
  template<> struct coroutine_handle<void> {
    static coroutine_handle from_address(void*) noexcept { return {}; }
    void* address() const noexcept { return nullptr; }
  };
  template<class P> struct coroutine_handle {
    static coroutine_handle from_address(void*) noexcept { return {}; }
    void* address() const noexcept { return nullptr; }
    operator coroutine_handle<void>() const noexcept { return {}; }
  };
  struct suspend_never {
    bool await_ready() const noexcept { return true; }
    void await_suspend(coroutine_handle<>) const noexcept {}
    int await_resume() const noexcept { return 1; }
  };
}
namespace legacy {
  struct Code { int c; };
  struct Other { int z; };
  struct Base1 { int a = 1; };
  struct Base2 { int b = 2; };
  struct Base3 { int d = 3; };
  union Uni { int u; };
  enum Kind { K1 = 5 };
  template<class T> struct Pred { using Type = T; };
  template<class T> concept Any = true;
  struct Awaitable {
    bool await_ready() const noexcept { return true; }
    void await_suspend(std::coroutine_handle<>) const noexcept {}
    int await_resume() const noexcept { return 4; }
  };
  Awaitable aw{};
  int val = 6;
  bool flag = true;
  int *heap_p = nullptr;
  namespace sub { constexpr int sub_v = 7; }
  void touch() {}
  int r_int();
  void r_void();
  bool r_bool();
  char r_char();
  char16_t r_c16();
  char32_t r_c32();
  short r_short();
  long r_long();
  signed r_signed();
  unsigned r_unsigned();
  float r_float();
  double r_double();
  wchar_t r_wchar();
}
using namespace legacy;
struct Coro {
  struct promise_type {
    Coro get_return_object() { return {}; }
    std::suspend_never initial_suspend() { return {}; }
    std::suspend_never final_suspend() noexcept { return {}; }
    void unhandled_exception() {}
    std::suspend_never yield_value(int) { return {}; }
    void return_value(int) {}
  };
};
struct Derived : public Base1, protected Base2, private Base3 {
  friend Code mk_friend() { return Code{1}; }
  static constexpr Code k_constexpr{2};
  static consteval Code mk_consteval() { return Code{3}; }
  inline static constinit Code k_constinit{4};
  mutable Code m_mut{5};
  virtual Code mk_virtual() { return Code{6}; }
  explicit Derived(Code) {}
  Derived() = default;
  operator Code() const { return Code{a + b + d}; }
  operator Other() const { return Other{a}; }
};
typedef Code CodeAlias;
namespace use_ns { using legacy::Code; }
inline Code inl_code{7};
static Code st_code{8};
extern Code ext_code;
Code ext_code{9};
thread_local Code tl_code{10};
const Code c_code{11};
volatile Code v_code{12};
extern \"C\" Code c_link_fn() { return Code{13}; }
struct Code s_elab{14};
class Code c_elab{15};
union Uni u_elab{16};
enum Kind e_elab = K1;
template<class T>
auto dep_fn(typename Pred<T>::Type x) -> typename Pred<T>::Type { return x; }
bool req_ok() { return requires { requires Any<int>; }; }
Coro coro_fn() {
  int x = co_await aw;
  co_yield val;
  co_return val + x;
}
int expr_checks(int v) {
  Code *p = new Code{20};
  int out = p->c;
  delete p;
  delete heap_p;
  auto sz = sizeof val;
  int cpl = compl val;
  bool logic = not flag and flag or flag;
  int bits = ((v bitand val) bitor val) xor val;
  bits and_eq val;
  bits or_eq val;
  bits xor_eq val;
  bool ne = v not_eq val;
  switch (v) {
    case K1: out += 1; break;
    default: break;
  }
  if (v == 0) {} else touch();
  do touch(); while (false);
  if (v < 0) throw Code{99};
  using namespace sub;
  return out + static_cast<int>(sz) + (cpl == ~6 ? 1 : 0) + (logic ? 1 : 0)
       + (ne ? 1 : 0) + sub_v + bits;
}
int legacy::r_int() { return 1; }
void legacy::r_void() {}
bool legacy::r_bool() { return true; }
char legacy::r_char() { return 'a'; }
char16_t legacy::r_c16() { return u'a'; }
char32_t legacy::r_c32() { return U'a'; }
short legacy::r_short() { return 1; }
long legacy::r_long() { return 1; }
signed legacy::r_signed() { return 1; }
unsigned legacy::r_unsigned() { return 1; }
float legacy::r_float() { return 1.0f; }
double legacy::r_double() { return 1.0; }
wchar_t legacy::r_wchar() { return L'a'; }
int main() {
  Derived d;
  Code cv = d;
  coro_fn();
  int e = expr_checks(5);
  return cv.c == 6 && req_ok() && dep_fn<int>(2) == 2 && c_link_fn().c == 13
      && Derived::mk_consteval().c == 3 && e > 0 ? 0 : 1;
}
";

const ADMITTED_UNQUALIFIED_SITES: &[(&str, &str, RefRole)] = &[
    ("public Base1", "public ", RefRole::Base),
    ("protected Base2", "protected ", RefRole::Base),
    ("private Base3", "private ", RefRole::Base),
    ("friend Code", "friend ", RefRole::Type),
    ("constexpr Code", "constexpr ", RefRole::Type),
    ("consteval Code", "consteval ", RefRole::Type),
    ("constinit Code", "constinit ", RefRole::Type),
    ("mutable Code", "mutable ", RefRole::Type),
    ("virtual Code", "virtual ", RefRole::Type),
    ("operator Code()", "operator ", RefRole::Type),
    ("typedef Code", "typedef ", RefRole::Type),
    ("inline Code inl_code", "inline ", RefRole::Type),
    ("static Code st_code", "static ", RefRole::Type),
    ("extern Code", "extern ", RefRole::Type),
    ("thread_local Code", "thread_local ", RefRole::Type),
    ("const Code c_code", "const ", RefRole::Type),
    ("volatile Code v_code", "volatile ", RefRole::Type),
    ("extern \"C\" Code", "extern \"C\" ", RefRole::Type),
    ("struct Code s_elab", "struct ", RefRole::Type),
    ("class Code c_elab", "class ", RefRole::Type),
    ("union Uni u_elab", "union ", RefRole::Type),
    ("enum Kind e_elab", "enum ", RefRole::Type),
    ("typename Pred<T>::Type x", "typename ", RefRole::Nns),
    ("requires Any<int>", "requires ", RefRole::Concept),
    ("co_await aw", "co_await ", RefRole::Expr),
    ("co_yield val", "co_yield ", RefRole::Expr),
    ("co_return val", "co_return ", RefRole::Expr),
    ("new Code{20}", "new ", RefRole::Type),
    ("delete heap_p", "delete ", RefRole::Expr),
    ("sizeof val", "sizeof ", RefRole::Expr),
    ("compl val", "compl ", RefRole::Expr),
    ("not flag", "not ", RefRole::Expr),
    ("and flag", "and ", RefRole::Expr),
    ("or flag", "or ", RefRole::Expr),
    ("bitand val", "bitand ", RefRole::Expr),
    ("bitor val", "bitor ", RefRole::Expr),
    ("xor val", "xor ", RefRole::Expr),
    ("and_eq val", "and_eq ", RefRole::Expr),
    ("or_eq val", "or_eq ", RefRole::Expr),
    ("xor_eq val", "xor_eq ", RefRole::Expr),
    ("not_eq val", "not_eq ", RefRole::Expr),
    ("case K1:", "case ", RefRole::Expr),
    ("else touch()", "else ", RefRole::Expr),
    ("do touch()", "do ", RefRole::Expr),
    ("throw Code{99}", "throw ", RefRole::Type),
];

const ADMITTED_BUILTIN_DECLS: &[&str] = &[
    "int legacy::r_int",
    "void legacy::r_void",
    "bool legacy::r_bool",
    "char legacy::r_char",
    "char16_t legacy::r_c16",
    "char32_t legacy::r_c32",
    "short legacy::r_short",
    "long legacy::r_long",
    "signed legacy::r_signed",
    "unsigned legacy::r_unsigned",
    "float legacy::r_float",
    "double legacy::r_double",
    "wchar_t legacy::r_wchar",
];

/// Every admitted keyword class (decl-specifiers, access specifiers, elaborated
/// and `typename` type introducers, builtin simple-type-specifiers, statement /
/// expression / constraint / operator keywords, alternative operator tokens, and
/// linkage-specification string literals) admits an added leading `::` and
/// compiles and executes under both clang 19 and clang 22.
#[test]
fn admitted_keyword_classes_and_alternative_tokens() {
    let scratch = Scratch::new();
    let path = scratch.write("admitted.cpp", ADMITTED_SRC);
    for compat in [19, 22] {
        let edits = parse_at_compat(&path, ADMITTED_SRC, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = NsRef::Real(ns(ast, &["legacy"]));
            let tu = NsRef::Real(ast.tu);
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);

            let mut replacements: Vec<(usize, String)> = Vec::new();
            for &(needle, prefix, role) in ADMITTED_UNQUALIFIED_SITES {
                let off = ADMITTED_SRC.find(needle).unwrap_or_else(|| panic!("no {needle}"))
                    + prefix.len();
                let id = row(fe, off, role);
                let got = requal_admissible(&session, id, legacy, true)
                    .unwrap_or_else(|r| panic!("compat {compat} `{needle}`: {r:?}"));
                let spelled = spell(ast, &got, true);
                assert_eq!(spelled, "::legacy::", "compat {compat} `{needle}`");
                replacements.push((off, spelled));
            }
            // Verify `using ::legacy::Code;` (after `using`):
            let using_qual = ADMITTED_SRC.find("using legacy::Code;").unwrap() + "using ".len();
            let using_id = row(fe, using_qual + "legacy::".len(), RefRole::UsingDecl);
            let using_path = respell_admissible(&session, using_id, 0, tu, true)
                .unwrap_or_else(|r| panic!("compat {compat} using legacy::Code: {r:?}"));
            assert_eq!(spell(ast, &using_path, true), "::");
            replacements.push((using_qual, "::".to_owned()));
            // Verify `using namespace ::legacy::sub;`:
            let sub_off =
                ADMITTED_SRC.find("using namespace sub;").unwrap() + "using namespace ".len();
            let sub_id = row(fe, sub_off, RefRole::UsingDirective);
            let sub_path = respell_admissible(&session, sub_id, 0, legacy, true)
                .unwrap_or_else(|r| panic!("compat {compat} using namespace sub: {r:?}"));
            assert_eq!(spell(ast, &sub_path, true), "::legacy::");
            replacements.push((sub_off, "::legacy::".to_owned()));

            for needle in ADMITTED_BUILTIN_DECLS {
                let start = ADMITTED_SRC.find(needle).unwrap();
                let qual_off = start + needle.find("legacy::").unwrap();
                let redecl_off = qual_off + "legacy::".len();
                let id = row(fe, redecl_off, RefRole::Redecl);
                let got = respell_admissible(&session, id, 0, tu, true)
                    .unwrap_or_else(|r| panic!("compat {compat} `{needle}`: {r:?}"));
                assert_eq!(spell(ast, &got, true), "::", "compat {compat} `{needle}`");
                replacements.push((qual_off, "::".to_owned()));
            }
            replacements
        });

        let mut edited = ADMITTED_SRC.to_owned();
        let mut sorted = edits;
        sorted.sort_unstable_by_key(|b| std::cmp::Reverse(b.0));
        for (off, ins) in sorted {
            edited.insert_str(off, &ins);
        }
        // Also test tight `operator::legacy::Other()` (no space after `operator`).
        let edited = edited.replace("operator Other()", "operator::legacy::Other()");
        let edited_path = scratch.write(&format!("admitted-edited-{compat}.cpp"), &edited);
        clang_check(&edited_path, "-std=c++20", compat, true, true);
        parse_at_compat(&edited_path, &edited, compat, |_, _, _| {});
    }
}

const GLUE_CXX20_SRC: &str = "\
struct Ret {};
struct final {};
struct override {};
struct import {};
struct module {};
template<class T> struct Box {};
namespace legacy {
  struct Code { int c; };
  Ret f_ident();
  final f_final();
  override f_override();
  inline import f_import();
  inline module f_module();
  Box<int> f_angle();
  Box<Box<int>> f_angle2();
  decltype(Code{}) f_decltype();
  template<class T> Code f_templ(T) { return Code{0}; }
}
Ret legacy::f_ident() { return {}; }
inline final legacy::f_final() { return {}; }
inline override legacy::f_override() { return {}; }
inline import legacy::f_import() { return {}; }
inline module legacy::f_module() { return {}; }
Box<int> legacy::f_angle() { return {}; }
Box<Box<int>> legacy::f_angle2() { return {}; }
decltype(legacy::Code{}) legacy::f_decltype() { return {}; }
template legacy::Code legacy::f_templ<int>(int);
";

const GLUE_CXX17_SRC: &str = "\
struct consteval {};
struct constinit {};
struct requires {};
namespace legacy {
  consteval f1();
  constinit f2();
  requires f3();
}
consteval legacy::f1() { return {}; }
constinit legacy::f2() { return {}; }
requires legacy::f3() { return {}; }
";

/// Ordinary identifiers, contextual keywords (`final`, `override`, `import`,
/// `module`), `template`, `decltype(...)`, template angle closers (`>`, `>>`),
/// and C++20 keywords used as identifiers in C++17 MUST all refuse an added
/// leading `::` with `QualifierGlues`.
#[test]
fn gluing_identifiers_contextual_keywords_and_refused_keywords() {
    let scratch = Scratch::new();
    let path = scratch.write("glue-cxx20.cpp", GLUE_CXX20_SRC);
    for compat in [19, 22] {
        parse_at_compat(&path, GLUE_CXX20_SRC, compat, |fe, _, _| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            for needle in [
                "Ret legacy::f_ident",
                "final legacy::f_final",
                "override legacy::f_override",
                "import legacy::f_import",
                "module legacy::f_module",
                "Box<int> legacy::f_angle",
                "Box<Box<int>> legacy::f_angle2",
                "decltype(legacy::Code{}) legacy::f_decltype",
            ] {
                let off = GLUE_CXX20_SRC.find(needle).unwrap()
                    + needle.rfind("legacy::").unwrap()
                    + "legacy::".len();
                let id = row(fe, off, RefRole::Redecl);
                assert_eq!(
                    respell_admissible(&session, id, 0, tu, true),
                    Err(RequalReason::QualifierGlues),
                    "compat {compat} `{needle}` must refuse as QualifierGlues"
                );
            }
            let tpl_off =
                GLUE_CXX20_SRC.find("template legacy::Code").unwrap() + "template legacy::".len();
            let tpl_id = row(fe, tpl_off, RefRole::Type);
            assert_eq!(
                respell_admissible(&session, tpl_id, 0, tu, true),
                Err(RequalReason::QualifierGlues),
                "compat {compat} `template` must refuse as QualifierGlues"
            );
        });
        for (old, bad) in [
            ("Ret legacy::f_ident", "Ret ::legacy::f_ident"),
            ("final legacy::f_final", "final ::legacy::f_final"),
            ("override legacy::f_override", "override ::legacy::f_override"),
            ("import legacy::f_import", "import ::legacy::f_import"),
            ("module legacy::f_module", "module ::legacy::f_module"),
            ("Box<int> legacy::f_angle", "Box<int> ::legacy::f_angle"),
            ("Box<Box<int>> legacy::f_angle2", "Box<Box<int>> ::legacy::f_angle2"),
            (
                "decltype(legacy::Code{}) legacy::f_decltype",
                "decltype(legacy::Code{}) ::legacy::f_decltype",
            ),
        ] {
            let bad_src = GLUE_CXX20_SRC.replace(old, bad);
            let bad_path = scratch.write(&format!("bad-{compat}.cpp"), &bad_src);
            clang_check(&bad_path, "-std=c++20", compat, false, false);
        }
    }

    let path17 = scratch.write("glue-cxx17.cpp", GLUE_CXX17_SRC);
    for compat in [19, 22] {
        parse_with_std(&path17, GLUE_CXX17_SRC, "-std=c++17", compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            for needle in ["consteval legacy::f1", "constinit legacy::f2", "requires legacy::f3"] {
                let off = GLUE_CXX17_SRC.find(needle).unwrap()
                    + needle.find("legacy::").unwrap()
                    + "legacy::".len();
                let id = row(fe, off, RefRole::Redecl);
                assert_eq!(
                    respell_admissible(&session, id, 0, tu, true),
                    Err(RequalReason::QualifierGlues),
                    "compat {compat} C++17 `{needle}` must refuse as QualifierGlues"
                );
            }
        });
        let bad17 = GLUE_CXX17_SRC.replace("consteval legacy::f1", "consteval ::legacy::f1");
        let bad17_path = scratch.write(&format!("bad17-{compat}.cpp"), &bad17);
        clang_check(&bad17_path, "-std=c++17", compat, false, false);
    }
}

const DIGRAPH_MOD_SRC: &str = "\
namespace legacy {
  int val = 3;
  int idx = 1;
  struct S { int x; };
  int *heap_arr = nullptr;
  int *heap_arr2 = nullptr;
  int *heap_arr3 = nullptr;
}
using namespace legacy;
template<class T> struct Vec { T v; };
int f_tight(int x) { return x%val; }
int f_spaced(int x) { return x % val; }
int f_digraph_sub(const int *a) <% return a<:idx:>; %>
Vec<S> v_angle{{5}};
[[nodiscard]] S f_attr() { return S{1}; }
[[nodiscard(\"msg[0]\")]] S f_attr_msg() { return S{2}; }
[[gnu::warn_unused_result]] S f_attr_gnu() { return S{3}; }
[[nodiscard]][[maybe_unused]] S f_attr_pair() { return S{4}; }
void del_arrays() {
  delete[] heap_arr;
  delete [] heap_arr2;
  delete<::> heap_arr3;
}
int main() {
  int arr[2] = {10, 20};
  del_arrays();
  return f_tight(10) == 1 && f_spaced(10) == 1 && f_digraph_sub(arr) == 20
      && v_angle.v.x == 5 && f_attr().x == 1 && f_attr_msg().x == 2
      && f_attr_gnu().x == 3 && f_attr_pair().x == 4 ? 0 : 1;
}
";

const DIGRAPH_RSQ_SRC: &str = "\
namespace legacy { struct Code { int c; }; }
using namespace legacy;
#define AFTER_DIGRAPH(T) int arr<:1:>; T x;
void use() {
  int a = 0;
  (void)a;
  AFTER_DIGRAPH(Code)
  (void)arr;
  (void)x;
}
";

const DIGRAPH_CXX98_SRC: &str = "\
namespace legacy { struct S {}; }
using namespace legacy;
template<class T> struct Vec {};
Vec<S> v;
";

/// Digraphs and lexical punctuator boundaries:
/// - `%` + `::` without space forms digraph `%:` (`#`) + `:` -> refused!
/// - `<` + `::` without space in C++98 forms digraph `<:` (`[`) + `:` -> refused!
/// - `[[...]]` attribute-specifiers and `delete[]` / `delete []` / `delete<::>` -> admitted!
/// - `<:` + `::`, `<%` + `::`, and separated `% ::` / C++20 `<::` -> admitted!
#[test]
fn digraphs_and_punctuator_boundaries() {
    let scratch = Scratch::new();
    let path = scratch.write("digraphs.cpp", DIGRAPH_MOD_SRC);
    for compat in [19, 22] {
        parse_at_compat(&path, DIGRAPH_MOD_SRC, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = NsRef::Real(ns(ast, &["legacy"]));
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);

            let tight = row(fe, DIGRAPH_MOD_SRC.find("x%val").unwrap() + 2, RefRole::Expr);
            assert_eq!(
                requal_admissible(&session, tight, legacy, true),
                Err(RequalReason::QualifierGlues),
                "compat {compat}: tight `%::` must refuse as QualifierGlues"
            );

            for (needle, prefix, role) in [
                ("x % val", "x % ", RefRole::Expr),
                ("a<:idx:>", "a<:", RefRole::Expr),
                ("Vec<S>", "Vec<", RefRole::Type),
                ("[[nodiscard]] S f_attr", "[[nodiscard]] ", RefRole::Type),
                ("[[nodiscard(\"msg[0]\")]] S", "[[nodiscard(\"msg[0]\")]] ", RefRole::Type),
                ("[[gnu::warn_unused_result]] S", "[[gnu::warn_unused_result]] ", RefRole::Type),
                (
                    "[[nodiscard]][[maybe_unused]] S",
                    "[[nodiscard]][[maybe_unused]] ",
                    RefRole::Type,
                ),
                ("delete[] heap_arr;", "delete[] ", RefRole::Expr),
                ("delete [] heap_arr2;", "delete [] ", RefRole::Expr),
                ("delete<::> heap_arr3;", "delete<::> ", RefRole::Expr),
            ] {
                let off = DIGRAPH_MOD_SRC.find(needle).unwrap() + prefix.len();
                let id = row(fe, off, role);
                let got = requal_admissible(&session, id, legacy, true)
                    .unwrap_or_else(|r| panic!("compat {compat} `{needle}`: {r:?}"));
                assert_eq!(spell(ast, &got, true), "::legacy::", "compat {compat} `{needle}`");
            }
        });

        let bad_mod = DIGRAPH_MOD_SRC.replace("x%val", "x%::legacy::val");
        let bad_path = scratch.write(&format!("bad-mod-{compat}.cpp"), &bad_mod);
        clang_check(&bad_path, "-std=c++20", compat, false, false);

        let good = DIGRAPH_MOD_SRC
            .replace("x % val", "x % ::legacy::val")
            .replace("a<:idx:>", "a<:::legacy::idx:>")
            .replace("Vec<S>", "Vec<::legacy::S>")
            .replace("[[nodiscard]] S f_attr", "[[nodiscard]] ::legacy::S f_attr")
            .replace("[[nodiscard(\"msg[0]\")]] S", "[[nodiscard(\"msg[0]\")]] ::legacy::S")
            .replace("[[gnu::warn_unused_result]] S", "[[gnu::warn_unused_result]] ::legacy::S")
            .replace("[[nodiscard]][[maybe_unused]] S", "[[nodiscard]][[maybe_unused]] ::legacy::S")
            .replace("delete[] heap_arr;", "delete[] ::legacy::heap_arr;")
            .replace("delete [] heap_arr2;", "delete [] ::legacy::heap_arr2;")
            .replace("delete<::> heap_arr3;", "delete<::> ::legacy::heap_arr3;");
        let good_path = scratch.write(&format!("good-digraph-{compat}.cpp"), &good);
        clang_check(&good_path, "-std=c++20", compat, true, true);
    }

    let rsq_path = scratch.write("digraph-rsq.cpp", DIGRAPH_RSQ_SRC);
    for compat in [19, 22] {
        parse_at_compat(&rsq_path, DIGRAPH_RSQ_SRC, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = NsRef::Real(ns(ast, &["legacy"]));
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let rows = spelled_rows(
                fe,
                DIGRAPH_RSQ_SRC.find("AFTER_DIGRAPH(Code)").unwrap() + "AFTER_DIGRAPH(".len(),
                RefRole::Type,
            );
            assert_eq!(rows.len(), 1);
            let cert = placement_certificate(&session, rows[0], 0, legacy, true).unwrap();
            assert_eq!(cert.admissible(), Ok(()));
        });
    }

    let path98 = scratch.write("digraph-cxx98.cpp", DIGRAPH_CXX98_SRC);
    for compat in [19, 22] {
        parse_with_std(&path98, DIGRAPH_CXX98_SRC, "-std=c++98", compat, |fe| {
            let ast = fe.ast;
            let legacy = NsRef::Real(ns(ast, &["legacy"]));
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let angle = row(fe, DIGRAPH_CXX98_SRC.find("Vec<S>").unwrap() + 4, RefRole::Type);
            assert_eq!(
                requal_admissible(&session, angle, legacy, true),
                Err(RequalReason::QualifierGlues),
                "compat {compat} C++98: tight `<::` must refuse as QualifierGlues"
            );
        });
        let bad98 = DIGRAPH_CXX98_SRC.replace("Vec<S>", "Vec<::legacy::S>");
        let bad98_path = scratch.write(&format!("bad98-{compat}.cpp"), &bad98);
        clang_check(&bad98_path, "-std=c++98", compat, false, false);
    }
}

const PACK_INDEX_CXX26_SRC: &str = "\
constexpr int arr[1] = {0};
namespace legacy {
  template<class... Ts> Ts...[0] pf(Ts... ts);
  template<class... Ts> Ts...<:0:> pf_dg(Ts... ts);
  template<class... Ts> Ts...[arr[0]] pf_nested(Ts... ts);
}
template<class... Ts> Ts...[0] legacy::pf(Ts... ts) { return ts...[0]; }
template<class... Ts> Ts...<:0:> legacy::pf_dg(Ts... ts) { return ts...[0]; }
template<class... Ts> Ts...[arr[0]] legacy::pf_nested(Ts... ts) { return ts...[0]; }
int main() { return legacy::pf(0) + legacy::pf_dg(0) + legacy::pf_nested(0); }
";

/// C++26 pack-index-specifiers (`Ts...[0]`, digraph `Ts...<:0:>`, and nested
/// `Ts...[arr[0]]` ending in `]]`) MUST all refuse an added leading `::` as
/// `QualifierGlues` because `Ts...[...]::` forms a nested-name-specifier.
#[test]
fn pack_index_rsquare_and_digraph_refuse_as_glue() {
    let scratch = Scratch::new();
    let path = scratch.write("pack-index.cpp", PACK_INDEX_CXX26_SRC);
    for compat in [19, 22] {
        parse_with_std(&path, PACK_INDEX_CXX26_SRC, "-std=c++26", compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            for needle in [
                "Ts...[0] legacy::pf",
                "Ts...<:0:> legacy::pf_dg",
                "Ts...[arr[0]] legacy::pf_nested",
            ] {
                let off = PACK_INDEX_CXX26_SRC.find(needle).unwrap()
                    + needle.find("legacy::").unwrap()
                    + "legacy::".len();
                let id = row(fe, off, RefRole::Redecl);
                assert_eq!(
                    respell_admissible(&session, id, 0, tu, true),
                    Err(RequalReason::QualifierGlues),
                    "compat {compat} `{needle}` must refuse as QualifierGlues"
                );
            }
        });
        if compat == 22 {
            clang_check(&path, "-std=c++2c", compat, true, true);
        }
        for (old, bad) in [
            ("Ts...[0] legacy::pf", "Ts...[0] ::legacy::pf"),
            ("Ts...<:0:> legacy::pf_dg", "Ts...<:0:> ::legacy::pf_dg"),
            ("Ts...[arr[0]] legacy::pf_nested", "Ts...[arr[0]] ::legacy::pf_nested"),
        ] {
            let bad_src = PACK_INDEX_CXX26_SRC.replace(old, bad);
            let bad_path = scratch.write(&format!("bad-pack-{compat}.cpp"), &bad_src);
            clang_check(&bad_path, "-std=c++2c", compat, false, false);
        }
    }
}

const MACRO_BOUNDARY_SRC: &str = "\
namespace legacy {
  struct Code { int c; };
  int fn();
}
using namespace legacy;
struct Ret {};
#define KW friend
#define CALL(x) friend
#define MSG \"old\"
struct S1 {
  KW Code f1();
  CALL(1) Code f2();
  [[nodiscard(MSG)]] Code f4();
};
#define static friend
struct S2 {
  static Code f3();
};
#undef static
#define inline
namespace legacy { Ret m_fn(); }
Ret inline legacy::m_fn() { return {}; }
#undef inline
#define MK_FRIEND(T) friend T mk_from_macro();
#define MK_GLUE(T) Ret T::m() { return {}; }
namespace legacy { struct Host { Ret m(); }; }
struct S3 {
  MK_FRIEND(Code)
};
MK_GLUE(Host)
";

/// Macro-expanded preceding tokens (where raw spelling and expansion boundary
/// differ) MUST refuse as `QualifierGlues`:
/// - object-like macro spelling a non-keyword (`#define KW friend`)
/// - function-like macro (`#define CALL(x) friend`)
/// - attribute-specifier containing a macro invocation (`[[nodiscard(MSG)]]`)
/// - C++ keyword redefined as a macro (`#define static friend`, `#define inline`)
///
/// Also verify macro landings via `placement_certificate` share the updated
/// keyword table (`friend` admitted; `Ret` refused).
#[test]
fn macro_expanded_preceding_tokens_refuse_as_glue() {
    let scratch = Scratch::new();
    let path = scratch.write("macro-boundary.cpp", MACRO_BOUNDARY_SRC);
    for compat in [19, 22] {
        parse_at_compat(&path, MACRO_BOUNDARY_SRC, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = NsRef::Real(ns(ast, &["legacy"]));
            let tu = NsRef::Real(ast.tu);
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);

            for (needle, prefix) in [
                ("KW Code f1", "KW "),
                ("CALL(1) Code f2", "CALL(1) "),
                ("static Code f3", "static "),
                ("[[nodiscard(MSG)]] Code f4", "[[nodiscard(MSG)]] "),
            ] {
                let off = MACRO_BOUNDARY_SRC.find(needle).unwrap() + prefix.len();
                let id = row(fe, off, RefRole::Type);
                assert_eq!(
                    requal_admissible(&session, id, legacy, true),
                    Err(RequalReason::QualifierGlues),
                    "compat {compat} `{needle}` must refuse as QualifierGlues"
                );
            }

            // `Ret inline legacy::m_fn()` with `#define inline` (empty macro):
            // inserting `::` produces `Ret inline ::legacy::m_fn()`, which
            // expands to `Ret ::legacy::m_fn()` (silent miscompile!).
            let empty_off = MACRO_BOUNDARY_SRC.find("Ret inline legacy::m_fn").unwrap()
                + "Ret inline legacy::".len();
            let empty_id = row(fe, empty_off, RefRole::Redecl);
            assert_eq!(
                respell_admissible(&session, empty_id, 0, tu, true),
                Err(RequalReason::QualifierGlues),
                "compat {compat}: empty-macro `inline` before `::` must refuse as QualifierGlues"
            );

            // Macro landing after `friend` in `MK_FRIEND(Code)` admits rooted `::legacy::`.
            let friend_rows = spelled_rows(
                fe,
                MACRO_BOUNDARY_SRC.find("MK_FRIEND(Code)").unwrap() + "MK_FRIEND(".len(),
                RefRole::Type,
            );
            assert_eq!(friend_rows.len(), 1);
            let cert = placement_certificate(&session, friend_rows[0], 0, legacy, true).unwrap();
            assert_eq!(cert.admissible(), Ok(()));

            // Macro landing after identifier `Ret` in `MK_GLUE(Host)` refuses as `QualifierGlues`.
            let glue_rows = spelled_rows(
                fe,
                MACRO_BOUNDARY_SRC.find("MK_GLUE(Host)").unwrap() + "MK_GLUE(".len(),
                RefRole::Nns,
            );
            assert_eq!(glue_rows.len(), 1);
            let glue_cert = placement_certificate(&session, glue_rows[0], 0, legacy, true).unwrap();
            assert_eq!(glue_cert.admissible(), Err(RequalReason::QualifierGlues));
        });

        let bad_empty =
            MACRO_BOUNDARY_SRC.replace("Ret inline legacy::m_fn", "Ret inline ::legacy::m_fn");
        let bad_path = scratch.write(&format!("bad-empty-macro-{compat}.cpp"), &bad_empty);
        clang_check(&bad_path, "-std=c++20", compat, false, false);
    }
}
