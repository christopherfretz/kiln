// CWG 1558 ([temp.alias], [temp.dep.type]/9, [temp.deduct.general]/5, /8,
// [except.spec], [dcl.fct.spec], [dcl.align]): valid (`T::X`) twins and SFINAE / empty-pack
// cases for instantiation-dependent but non-dependent alias specializations
// (`void_t<typename T::X>` / `void_t<typename T::Nope>`) across template-head,
// `noexcept(...)`, `explicit(...)`, `alignas(...)`, and base-specifier
// positions. Each negative `T::Nope` twin is in `cwg1558-*-neg.cpp`.
//@ expect: compile-ok
//@ strict-diags
//@ oracle: gcc
//@ args: -std=c++23

struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;

#define OK_I void_t<typename T::X>
#define NOPE_I void_t<typename T::Nope>

// 1. Class template NTTP.
template <class T, OK_I *P = nullptr> struct ClassNttp {};
ClassNttp<n::S> c_nttp;

// 2. Variable template NTTP.
template <class T, OK_I *P = nullptr> int var_nttp = 0;
int u_var = var_nttp<n::S>;

// 3. Alias template NTTP.
template <class T, OK_I *P = nullptr> using AliasNttp = T;
AliasNttp<n::S> a_nttp;

// 4. Member function template NTTP.
struct MemberHolder {
  template <class T, OK_I *P = nullptr> int g(T) { return 0; }
  template <class T, OK_I *...Ps> int g_pack(T) { return 0; }
};
int u_mem = MemberHolder{}.g(n::S{});
int u_mem_pack = MemberHolder{}.g_pack(n::S{});

// 5. Concept NTTP.
template <class T, OK_I *P = nullptr> concept ConceptNttp = true;
static_assert(ConceptNttp<n::S>);

// 6. Function template noexcept(sizeof(I *) > 0) and == 0.
template <class T> int fn_nx_true(T) noexcept(sizeof(OK_I *) > 0) { return 0; }
template <class T> int fn_nx_false(T) noexcept(sizeof(OK_I *) == 0) { return 0; }
int u_fn_nx = fn_nx_true(n::S{}) + fn_nx_false(n::S{});
static_assert(noexcept(fn_nx_true(n::S{})));
static_assert(!noexcept(fn_nx_false(n::S{})));

// 7. Member function noexcept(sizeof(I *) > 0) — used, queried, and unused Nope.
template <class T> struct MemNx {
  int m() noexcept(sizeof(OK_I *) > 0) { return 0; }
  int unused_nope() noexcept(sizeof(NOPE_I *) > 0) { return 0; }
};
MemNx<n::S> mem_nx_obj;
int u_mem_nx = mem_nx_obj.m();
static_assert(noexcept(mem_nx_obj.m()));

// 7b. Function pointer type carrying instantiation-dependent noexcept.
template <class T> struct FnPtrNx {
  void (*fp)() noexcept(sizeof(OK_I *) > 0) = nullptr;
};
FnPtrNx<n::S> fn_ptr_nx;

// 7c. Lambda and generic lambda noexcept / NTTP.
template <class T> int lambda_nx(T) {
  auto l = []() noexcept(sizeof(OK_I *) > 0) { return 1; };
  return l();
}
int u_lam_nx = lambda_nx(n::S{});
auto gen_lam_nx = []<class T>(T) noexcept(sizeof(OK_I *) > 0) { return 1; };
int u_glam_nx = gen_lam_nx(n::S{});
auto gen_lam_nttp = []<class T, OK_I *P = nullptr>(T) { return 1; };
int u_glam_nttp = gen_lam_nttp(n::S{});

// 8. Constructor template explicit(sizeof(I *) > 0) and == 0.
struct CtorExpl {
  template <class T> explicit(sizeof(OK_I *) > 0) CtorExpl(T) {}
};
CtorExpl ce_direct{n::S{}};

struct CtorExplFalse {
  template <class T> explicit(sizeof(OK_I *) == 0) CtorExplFalse(T) {}
};
CtorExplFalse ce_copy = n::S{};

// 8b. Conversion function template and class template ctor explicit(...).
struct ConvExpl {
  template <class T> explicit(sizeof(OK_I *) > 0) operator T() { return {}; }
};
n::S u_conv = static_cast<n::S>(ConvExpl{});

template <class T> struct ClsCtorExplFalse {
  explicit(sizeof(OK_I *) == 0) ClsCtorExplFalse(int) {}
};
ClsCtorExplFalse<n::S> cls_ce_copy = 0;

// 9. SFINAE on NTTP type: T::X selects #1, T::Nope SFINAEs to #2.
template <class T, OK_I * = nullptr> constexpr int sfinae_ok(T) { return 1; }
constexpr int sfinae_ok(...) { return 2; }
static_assert(sfinae_ok(n::S{}) == 1);

template <class T, NOPE_I * = nullptr> constexpr int sfinae_nope(T) { return 1; }
constexpr int sfinae_nope(...) { return 2; }
static_assert(sfinae_nope(n::S{}) == 2);

// 10. SFINAE on pack NTTP: T::X selects #1, T::Nope SFINAEs to #2.
template <class T, OK_I *...Ps> constexpr int sfinae_pack_ok(T) { return 1; }
constexpr int sfinae_pack_ok(...) { return 2; }
static_assert(sfinae_pack_ok(n::S{}) == 1);

template <class T, NOPE_I *...Ps> constexpr int sfinae_pack_nope(T) { return 1; }
constexpr int sfinae_pack_nope(...) { return 2; }
static_assert(sfinae_pack_nope(n::S{}) == 2);

// 10b. SFINAE on deduced NTTP: T::X selects #1, T::Nope SFINAEs to #2.
template <void *> struct PtrBox {};
template <class T, OK_I *P> constexpr int sfinae_ded_ok(T, PtrBox<P>) { return 1; }
constexpr int sfinae_ded_ok(...) { return 2; }
static_assert(sfinae_ded_ok(n::S{}, PtrBox<nullptr>{}) == 1);

template <class T, NOPE_I *P> constexpr int sfinae_ded_nope(T, PtrBox<P>) { return 1; }
constexpr int sfinae_ded_nope(...) { return 2; }
static_assert(sfinae_ded_nope(n::S{}, PtrBox<nullptr>{}) == 2);

// 11. Empty pack NTTP on class/var/alias/concept accepts both X and Nope;
// non-empty pack accepts X.
template <class T, NOPE_I *...Ps> struct PackClsNope {};
PackClsNope<n::S> pc_empty_nope;
template <class T, OK_I *...Ps> struct PackClsOk {};
PackClsOk<n::S, nullptr> pc_one_ok;

template <class T, NOPE_I *...Ps> int pack_var_nope = 0;
int u_pv_empty_nope = pack_var_nope<n::S>;
template <class T, OK_I *...Ps> int pack_var_ok = 0;
int u_pv_one_ok = pack_var_ok<n::S, nullptr>;

template <class T, NOPE_I *...Ps> using PackAliasNope = T;
PackAliasNope<n::S> pa_empty_nope;
template <class T, OK_I *...Ps> using PackAliasOk = T;
PackAliasOk<n::S, nullptr> pa_one_ok;

template <class T, NOPE_I *...Ps> concept PackConceptNope = true;
static_assert(PackConceptNope<n::S>);
template <class T, OK_I *...Ps> concept PackConceptOk = true;
static_assert(PackConceptOk<n::S, nullptr>);

// 12. User-declared deduction guide NTTP and explicit(...).
template <class T> struct GuideBox { GuideBox(n::S) {} };
template <class T, OK_I *P = nullptr> GuideBox(T) -> GuideBox<int>;
GuideBox gb1(n::S{});

template <class T> struct GuideExplBox { GuideExplBox(n::S) {} };
template <class T> explicit(sizeof(OK_I *) > 0) GuideExplBox(T) -> GuideExplBox<int>;
GuideExplBox gb2{n::S{}};

template <class T> struct GuideExplFalseBox { GuideExplFalseBox(n::S) {} };
template <class T> explicit(sizeof(OK_I *) == 0) GuideExplFalseBox(T) -> GuideExplFalseBox<int>;
GuideExplFalseBox gb3 = n::S{};

// 13. alignas(sizeof(I *)) and base-specifier B<sizeof(I *)> (valid X twins).
template <class T> struct AlignW { alignas(sizeof(OK_I *)) char c; };
AlignW<n::S> align_w;

template <int> struct BaseB {};
template <class T> struct BaseW : BaseB<sizeof(OK_I *)> {};
BaseW<n::S> base_w;
