// [dcl.attr.grammar], [namespace.udecl], [namespace.udir], [enum.udecl],
// [dcl.typedef], and GNU attribute extension (WP-4954): leading GNU
// `__attribute__((...))` specifiers before non-template `using` are dispatched
// to `using` at translation-unit scope and after a braceless linkage
// specification (`extern "C++"` / `extern "C"`), but rejected with
// `expected unqualified-id` inside namespace bodies (including inline and
// nested namespaces) and after `__extension__` (where any leading attribute
// list before `using` is rejected). Pure C++11/`alignas` prefixes inside
// namespace bodies, namespace-scope alias templates with leading GNU
// attributes, and block-scope forms keep matching clang 19 and clang 22.
//@ std: c++23
//@ verify
//@ args: -ferror-limit=0

namespace N {
  int x;
  int y;
}
enum class E { a };

// Top-level translation unit: GNU attributes before `using` are dispatched.
__attribute__(()) using N::x;
__attribute__((aligned(3))) using N::x; // expected-error {{requested alignment is not a power of 2}}
__attribute__((using_if_exists)) using N::missing_tu;
__attribute__((bogus_tu_attr)) using N::x; // expected-warning {{unknown attribute 'bogus_tu_attr' ignored}}
[[]] __attribute__(()) using N::x;
__attribute__(()) [[]] using N::x;
__attribute__(()) [[clang::using_if_exists]] using N::missing_tu2; // expected-warning {{ISO C++ does not allow an attribute list to appear here}}

__attribute__(()) using namespace N;
__attribute__((aligned(3))) using namespace N; // expected-error {{requested alignment is not a power of 2}}
__attribute__((bogus_tu_dir)) using namespace N; // expected-warning {{unknown attribute 'bogus_tu_dir' ignored}}
[[]] __attribute__(()) using namespace N;
__attribute__(()) [[]] using namespace N;
alignas(8) using namespace N; // expected-error {{'alignas' attribute only applies to variables, data members and tag types}}

__attribute__((unused)) using enum E;
__attribute__((aligned(3))) using enum E;
__attribute__((bogus_tu_enum)) using enum E;
__attribute__(()) using enum E;
__attribute__((deprecated(123))) using enum E; // expected-error {{expected string literal as argument of 'deprecated' attribute}}
[[maybe_unused]] __attribute__((unused)) using enum E; // expected-warning {{ISO C++ does not allow an attribute list to appear here}}
__attribute__((unused)) [[maybe_unused]] using enum E; // expected-warning {{ISO C++ does not allow an attribute list to appear here}}

__attribute__((unused)) using TuAlias1 = int; // expected-error {{an attribute list cannot appear here}}
__attribute__((aligned(3))) using TuAlias2 = int; // expected-error {{an attribute list cannot appear here}}
__attribute__(()) using TuAlias3 = int; // expected-error {{an attribute list cannot appear here}}
[[maybe_unused]] __attribute__((unused)) using TuAlias4 = int; // expected-error {{an attribute list cannot appear here}}
__attribute__((unused)) [[maybe_unused]] using TuAlias5 = int; // expected-error {{an attribute list cannot appear here}}
TuAlias1 tu_a1 = 0;

// Namespace body: leading GNU attributes before non-template `using` are
// rejected with `expected unqualified-id` without running semantic checks.
namespace Q {
  __attribute__((unused)) using RejectedNsType1 = int; // expected-error {{expected unqualified-id}}
  __attribute__((aligned(3))) using RejectedNsType2 = int; // expected-error {{expected unqualified-id}}
  __attribute__(()) using RejectedNsType3 = int; // expected-error {{expected unqualified-id}}
  __attribute__((bogus_ns_attr)) using RejectedNsType4 = int; // expected-error {{expected unqualified-id}}
  [[maybe_unused]] __attribute__((unused)) using RejectedNsType5 = int; // expected-error {{expected unqualified-id}}
  [[]] __attribute__((unused)) using RejectedNsType6 = int; // expected-error {{expected unqualified-id}}
  alignas(8) __attribute__((unused)) using RejectedNsType7 = int; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) [[maybe_unused]] using RejectedNsType8 = int; // expected-error {{'maybe_unused' attribute cannot be applied to types}} expected-error {{expected unqualified-id}}
  __attribute__((unused)) alignas(8) using RejectedNsType9 = int; // expected-error {{'alignas' attribute cannot be applied to types}} expected-error {{expected unqualified-id}}
  __attribute__((unused)) [[]] using RejectedNsType10 = int; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) [[bogus_ns_cxx11]] using RejectedNsType11 = int; // expected-error {{expected unqualified-id}}

  __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
  __attribute__((aligned(3))) using N::x; // expected-error {{expected unqualified-id}}
  __attribute__(()) using N::x; // expected-error {{expected unqualified-id}}
  __attribute__((bogus_ns_udecl)) using N::x; // expected-error {{expected unqualified-id}}
  __attribute__((deprecated(123))) using N::x; // expected-error {{expected string literal as argument of 'deprecated' attribute}} expected-error {{expected unqualified-id}}
  [[maybe_unused]] __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
  [[gnu::aligned(3)]] __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
  [[deprecated(123)]] __attribute__((unused)) using N::x; // expected-error {{expected string literal as argument of 'deprecated' attribute}} expected-error {{expected unqualified-id}}
  __attribute__((unused)) [[maybe_unused]] using N::x; // expected-error {{'maybe_unused' attribute cannot be applied to types}} expected-error {{expected unqualified-id}}
  __attribute__((unused)) [[deprecated(123)]] using N::x; // expected-error {{expected string literal as argument of 'deprecated' attribute}} expected-error {{expected unqualified-id}}
  __attribute__((unused)) [[maybe_unused]] __attribute__((unused)) using N::x; // expected-error {{'maybe_unused' attribute cannot be applied to types}} expected-error {{expected unqualified-id}}
  [[maybe_unused]] __attribute__((unused)) [[nodiscard]] using N::x; // expected-error {{'nodiscard' attribute cannot be applied to types}} expected-error {{expected unqualified-id}}
  __attribute__((using_if_exists)) using N::missing_ns; // expected-error {{expected unqualified-id}}

  __attribute__((unused)) using namespace N; // expected-error {{expected unqualified-id}}
  __attribute__((aligned(3))) using namespace N; // expected-error {{expected unqualified-id}}
  __attribute__(()) using namespace N; // expected-error {{expected unqualified-id}}
  __attribute__((bogus_ns_udir)) using namespace N; // expected-error {{expected unqualified-id}}
  [[maybe_unused]] __attribute__((unused)) using namespace N; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) [[maybe_unused]] using namespace N; // expected-error {{'maybe_unused' attribute cannot be applied to types}} expected-error {{expected unqualified-id}}

  __attribute__((unused)) using enum E; // expected-error {{expected unqualified-id}}
  __attribute__((aligned(3))) using enum E; // expected-error {{expected unqualified-id}}
  __attribute__(()) using enum E; // expected-error {{expected unqualified-id}}
  __attribute__((bogus_ns_uenum)) using enum E; // expected-error {{expected unqualified-id}}
  [[maybe_unused]] __attribute__((unused)) using enum E; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) [[maybe_unused]] using enum E; // expected-error {{'maybe_unused' attribute cannot be applied to types}} expected-error {{expected unqualified-id}}

  // Pure C++11/`alignas` prefixes still dispatch to `using` in namespace bodies.
  [[]] using GoodCxxAlias = int; // expected-error {{an attribute list cannot appear here}}
  [[maybe_unused]] using GoodCxxAlias2 = int; // expected-error {{an attribute list cannot appear here}}
  alignas(8) using GoodCxxAlias3 = int; // expected-error {{an attribute list cannot appear here}}
  [[]] using N::y;
  [[clang::using_if_exists]] using N::missing_cxx; // expected-warning {{ISO C++ does not allow an attribute list to appear here}}
  [[]] using namespace N;
  [[nodiscard]] using namespace N; // expected-warning {{'nodiscard' attribute only applies to}}
  alignas(8) using namespace N; // expected-error {{'alignas' attribute only applies to variables, data members and tag types}}
  [[]] using enum E;
  [[maybe_unused]] using enum E; // expected-warning {{ISO C++ does not allow an attribute list to appear here}}

  // Alias templates with leading GNU attributes remain accepted inside namespaces.
  template<class T> __attribute__((unused)) using NsAT = T;

  int after_rejected = 1;
}

// Rejected non-template aliases are not declared; accepted ones still work.
Q::RejectedNsType1 bad_a1; // expected-error {{no type named 'RejectedNsType1' in namespace 'Q'}}
Q::GoodCxxAlias good_a1 = 0;
Q::NsAT<int> ns_at = 0;
int q_ok = Q::after_rejected;

// Verify rejected `using namespace` and `using enum` did not take effect.
namespace MOnly { struct Shadow { static constexpr int v = 1; }; }
struct Shadow { static constexpr int v = 2; };
enum class EOnly { e_val };
constexpr int e_val = 7;
namespace QNoEffect {
  __attribute__((unused)) using namespace MOnly; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) using enum EOnly; // expected-error {{expected unqualified-id}}
  static_assert(Shadow::v == 2);
  static_assert(e_val == 7);
}

// Inline and nested namespaces behave identically to ordinary namespaces.
inline namespace IQ {
  __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) using namespace N; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) using enum E; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) using IQAlias = int; // expected-error {{expected unqualified-id}}
  [[]] using N::x;
}

namespace P::R {
  __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) using namespace N; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) using enum E; // expected-error {{expected unqualified-id}}
  __attribute__((unused)) using PRAlias = int; // expected-error {{expected unqualified-id}}
  [[]] using N::x;
}

// Braceless linkage specifications dispatch GNU-attributed `using` at both
// translation-unit scope and inside namespace bodies.
extern "C++" __attribute__(()) using N::x;
extern "C++" __attribute__((aligned(3))) using N::x; // expected-error {{requested alignment is not a power of 2}}
extern "C++" __attribute__(()) using namespace N;
extern "C++" __attribute__((unused)) using enum E;
extern "C++" __attribute__((unused)) using ExtSingleA = int; // expected-error {{an attribute list cannot appear here}}
extern "C" __attribute__(()) using N::x;
extern "C" __attribute__((unused)) using enum E;

namespace QExtSingle {
  extern "C++" __attribute__(()) using N::x;
  extern "C++" __attribute__(()) using namespace N;
  extern "C++" __attribute__((unused)) using enum E;
  extern "C++" __attribute__((unused)) using InNsExtA = int; // expected-error {{an attribute list cannot appear here}}
  int ok_x = x;
  E ok_a = a;
}

// `__extension__` enters decl-specifiers, so attributed `using` after it is
// rejected, while unattributed `using` and templated aliases remain accepted.
__extension__ __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
__extension__ [[maybe_unused]] using N::x; // expected-error {{'maybe_unused' attribute cannot be applied to types}} expected-error {{expected unqualified-id}}
__extension__ [[]] using N::x; // expected-error {{expected unqualified-id}}
__extension__ using N::x;
__extension__ template<class T> __attribute__((unused)) using ExtTempl = T;
ExtTempl<int> ext_templ = 0;

namespace QExt {
  __extension__ __attribute__((unused)) using N::x; // expected-error {{expected unqualified-id}}
  __extension__ using N::x;
}

// Block-scope controls common to clang 19 and clang 22.
void block_controls() {
  __attribute__((unused)) using BA1 = int; // expected-error {{an attribute list cannot appear here}}
  __attribute__(()) using BA2 = int; // expected-error {{an attribute list cannot appear here}}
  [[]] using BA3 = int; // expected-error {{an attribute list cannot appear here}}
  __attribute__(()) using N::x;
  __attribute__(()) using namespace N;
  __attribute__(()) using enum E;
  [[]] using N::x;
  [[]] using namespace N;
  [[]] using enum E;
  BA1 b1 = 0;
  (void)b1;
  (void)x;
  E e = a;
  (void)e;
}
