// Substitution keys (spec/ast.md §18.14.2, §18.14.3, WP-4254): a partial
// specialization match completing through a `false` requires-expression in its
// arguments still commits its `PartialMatch` key and records an `(unresolved)`
// keyed row for the failing requirement's name instead of poisoning the scope.
// Subsequent unreached requirements stay rowless; `specs()` is unchanged with
// `-fkiln-written-ref-keys` on vs off.
//@ written-refs: subst-partial-requires-false.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20

struct S {
  struct X {
    int m;
  };
  static constexpr int k = 1;
};

struct HasAll {
  struct Nope {};
  struct X {};
  static constexpr int k = 2;
};

// 1. Failing type requirement (`typename T::Nope`) followed by unreached
//    requirements (`typename T::X`, `T::k`).
template <class T, bool B> struct PP {
  static constexpr int v = 0;
};
template <class T>
struct PP<T, requires {
  typename T::Nope;
  typename T::X;
  T::k;
}> {
  static constexpr int v = 1;
};

// 2. Failing simple-expression requirement (`T::missing`) after a passing
//    type requirement (`typename T::X`).
template <class T, bool B> struct PE {
  static constexpr int v = 0;
};
template <class T>
struct PE<T, requires {
  typename T::X;
  T::missing;
  T::k;
}> {
  static constexpr int v = 1;
};

// 3. Failing nested requirement (`requires T::k == 0`) with true/false value.
template <class T, bool B> struct PN {
  static constexpr int v = 0;
};
template <class T>
struct PN<T, requires {
  typename T::X;
  requires T::k == 0;
}> {
  static constexpr int v = 1;
};

static_assert(PP<S, false>::v == 1);
static_assert(PP<int, false>::v == 1);
static_assert(PP<HasAll, true>::v == 1);
static_assert(PE<S, false>::v == 1);
static_assert(PN<S, false>::v == 1);

// 4. Pack expansions inside passing requirements (H1: pack probe must not
//    record spurious `(unresolved)` rows).
template <class...> struct L {};
template <int...> struct IL {};
void vf(int);
void vf(int, int);

template <class Q, bool B> struct PFold {
  static constexpr int v = 0;
};
template <class... Ts>
struct PFold<L<Ts...>, requires { (Ts::k + ...); }> {
  static constexpr int v = 1;
};

template <class Q, bool B> struct PCall {
  static constexpr int v = 0;
};
template <class... Ts>
struct PCall<L<Ts...>, requires { vf(Ts::k...); }> {
  static constexpr int v = 1;
};

template <class Q, bool B> struct PInit {
  static constexpr int v = 0;
};
template <class... Ts>
struct PInit<L<Ts...>, requires { IL<Ts::k...>{}; }> {
  static constexpr int v = 1;
};

template <class Q, bool B> struct PNestedPack {
  static constexpr int v = 0;
};
template <class... Ts>
struct PNestedPack<L<Ts...>, requires { requires ((Ts::k + ...) > 0); }> {
  static constexpr int v = 1;
};

static_assert(PFold<L<S>, true>::v == 1);
static_assert(PFold<L<S, HasAll>, true>::v == 1);
static_assert(PCall<L<S>, true>::v == 1);
static_assert(PCall<L<S, HasAll>, true>::v == 1);
static_assert(PInit<L<S>, true>::v == 1);
static_assert(PNestedPack<L<S>, true>::v == 1);

// 5. Failing middle nested-name-specifier components (H2: `(unresolved)` lands
//    on the failing component `Nope`/`Miss`, never dropped or blamed on the
//    trailing unreached name).
template <class T, bool B> struct PMidType {
  static constexpr int v = 0;
};
template <class T>
struct PMidType<T, requires { typename T::Nope::Deeper; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PMidTmplType {
  static constexpr int v = 0;
};
template <class T>
struct PMidTmplType<T, requires { typename T::template Miss<int>::type; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PMidExpr {
  static constexpr int v = 0;
};
template <class T>
struct PMidExpr<T, requires { T::Nope::v; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PMidTmplExpr {
  static constexpr int v = 0;
};
template <class T>
struct PMidTmplExpr<T, requires { T::template Miss<int>::v; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PMidPrefix {
  static constexpr int v = 0;
};
template <class T>
struct PMidPrefix<T, requires { typename T::X::Nope::Deeper; }> {
  static constexpr int v = 1;
};

static_assert(PMidType<S, false>::v == 1);
static_assert(PMidType<int, false>::v == 1);
static_assert(PMidTmplType<S, false>::v == 1);
static_assert(PMidTmplType<int, false>::v == 1);
static_assert(PMidExpr<S, false>::v == 1);
static_assert(PMidExpr<int, false>::v == 1);
static_assert(PMidTmplExpr<S, false>::v == 1);
static_assert(PMidTmplExpr<int, false>::v == 1);
static_assert(PMidPrefix<S, false>::v == 1);

// 6. Qualified expressions failing on their LAST component (H3: bound prefix
//    components keep their resolved rows beside the terminal `(unresolved)`
//    row).
struct D4 {
  struct A {
    struct B {};
    using w = int;
  };
};
struct TAnoc {
  template <class U> struct A {};
  struct B {};
};

template <class T, bool B> struct PQualLast {
  static constexpr int v = 0;
};
template <class T>
struct PQualLast<T, requires { T::A::nope; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PQualCallLast {
  static constexpr int v = 0;
};
template <class T>
struct PQualCallLast<T, requires { T::A::B::nope(); }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PQualAddrLast {
  static constexpr int v = 0;
};
template <class T>
struct PQualAddrLast<T, requires { &T::A::nope; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PQualTypeAsExpr {
  static constexpr int v = 0;
};
template <class T>
struct PQualTypeAsExpr<T, requires { T::A::w; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PQualTmplNnsLast {
  static constexpr int v = 0;
};
template <class T>
struct PQualTmplNnsLast<T, requires { T::template A<typename T::B>::v; }> {
  static constexpr int v = 1;
};

static_assert(PQualLast<D4, false>::v == 1);
static_assert(PQualCallLast<D4, false>::v == 1);
static_assert(PQualAddrLast<D4, false>::v == 1);
static_assert(PQualTypeAsExpr<D4, false>::v == 1);
static_assert(PQualTmplNnsLast<TAnoc, false>::v == 1);

// 7. Failing template-id arguments and systematic qualifier-prefix audit (H4):
//    bound prefix components to the left of a failing template-id argument
//    keep their resolved rows while the unreached template-id stays rowless;
//    non-type / class-template-without-args typename failures and non-scope
//    member qualifiers keep their bound prefix rows beside `(unresolved)`.
struct H4 {
  struct A {
    template <class X> struct M {
      using x = X;
      static constexpr int v = 1;
    };
    template <class X> static constexpr int ok = 1;
    template <class X> static int g() { return 0; }
    static constexpr int k = 1;
  };
  struct AInt {
    using A = int;
  };
};
struct H4Obj : H4::A {};
struct H4U {
  struct Z {};
};

template <class T, class U, bool B> struct PMArgExpr {
  static constexpr int v = 0;
};
template <class T, class U>
struct PMArgExpr<T, U, requires { T::A::template M<typename U::Nope>::v; }> {
  static constexpr int v = 1;
};

template <class T, class U, bool B> struct PMArgType {
  static constexpr int v = 0;
};
template <class T, class U>
struct PMArgType<T, U, requires { typename T::A::template M<typename U::Nope>::x; }> {
  static constexpr int v = 1;
};

template <class T, class U, bool B> struct PMArgDirectType {
  static constexpr int v = 0;
};
template <class T, class U>
struct PMArgDirectType<T, U, requires { typename T::A::template M<typename U::Nope>; }> {
  static constexpr int v = 1;
};

template <class T, class U, bool B> struct PTidArgVar {
  static constexpr int v = 0;
};
template <class T, class U>
struct PTidArgVar<T, U, requires { T::A::template ok<typename U::Nope>; }> {
  static constexpr int v = 1;
};

template <class T, class U, bool B> struct PTidArgDecltype {
  static constexpr int v = 0;
};
template <class T, class U>
struct PTidArgDecltype<T, U, requires { T::A::template g<decltype(U::Z::nope)>(); }> {
  static constexpr int v = 1;
};

template <class T, class U, bool B> struct PMemTidArg {
  static constexpr int v = 0;
};
template <class T, class U>
struct PMemTidArg<T, U, requires(H4Obj t) { t.T::A::template g<typename U::Nope>(); }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PNonTypeAsTypename {
  static constexpr int v = 0;
};
template <class T>
struct PNonTypeAsTypename<T, requires { typename T::A::k; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PTmplNoArgsAsTypename {
  static constexpr int v = 0;
};
template <class T>
struct PTmplNoArgsAsTypename<T, requires { typename T::A::M; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PMBadArityInNns {
  static constexpr int v = 0;
};
template <class T>
struct PMBadArityInNns<T, requires { typename T::A::template M<int, int>::x; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PMemNonScopeQual {
  static constexpr int v = 0;
};
template <class T>
struct PMemNonScopeQual<T, requires(H4Obj t) { t.T::A::x; }> {
  static constexpr int v = 1;
};

static_assert(PMArgExpr<H4, H4U, false>::v == 1);
static_assert(PMArgType<H4, H4U, false>::v == 1);
static_assert(PMArgDirectType<H4, H4U, false>::v == 1);
static_assert(PTidArgVar<H4, H4U, false>::v == 1);
static_assert(PTidArgDecltype<H4, H4U, false>::v == 1);
static_assert(PMemTidArg<H4, H4U, false>::v == 1);
static_assert(PNonTypeAsTypename<H4, false>::v == 1);
static_assert(PTmplNoArgsAsTypename<H4, false>::v == 1);
static_assert(PMBadArityInNns<H4, false>::v == 1);
static_assert(PMemNonScopeQual<H4::AInt, false>::v == 1);

// 9. Round 5 fail-closed families + H5 + M1 (nested requires-expressions).
template <template <class> class> struct W {};

template <class T, bool B> struct PW {
  static constexpr int v = 0;
};
template <class T>
struct PW<T, requires { typename W<T::A::template Nope>; }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PPseudoDtor {
  static constexpr int v = 0;
};
template <class T>
struct PPseudoDtor<T, requires(H4Obj t) { t.T::A::~nope(); }> {
  static constexpr int v = 1;
};

template <class T, class U, bool B> struct PMemConv {
  static constexpr int v = 0;
};
template <class T, class U>
struct PMemConv<T, U, requires(H4Obj t) { t.T::A::operator typename U::Nope(); }> {
  static constexpr int v = 1;
};

namespace RelookA {
struct Other {};
}
struct RelookObj {
  struct RelookA {
    struct B {
      int m;
    };
  };
};
template <class T, bool B> struct PRelookFail {
  static constexpr int v = 0;
};
template <class T>
struct PRelookFail<T, requires(T t) { t.RelookA::Other::m; }> {
  static constexpr int v = 1;
};

struct H5Obj {
  struct OnlyInObj {
    template <class X> struct Xm {
      int m;
    };
  };
};
template <class T, class U, bool B> struct PH5MemRoot {
  static constexpr int v = 0;
};
template <class T, class U>
struct PH5MemRoot<T, U, requires(T t) { t.OnlyInObj::template Xm<typename U::Nope>::m; }> {
  static constexpr int v = 1;
};

struct H4Bool {
  struct A {
    template <bool B> struct MBool {};
  };
};
template <class T, class U, bool B> struct PNestedReqInnerThenOuter {
  static constexpr int v = 0;
};
template <class T, class U>
struct PNestedReqInnerThenOuter<
    T, U,
    requires {
      requires(!requires { typename U::Nope::x; });
      typename T::A::nope;
    }> {
  static constexpr int v = 1;
};

template <class T, class U, bool B> struct PNestedReqInTmplArg {
  static constexpr int v = 0;
};
template <class T, class U>
struct PNestedReqInTmplArg<
    T, U,
    requires {
      typename T::A::template MBool<requires { typename U::Nope::x; }>::Nope2;
    }> {
  static constexpr int v = 1;
};

template <class T, class U, bool B> struct PNestedReqInnerThenSilentOuter {
  static constexpr int v = 0;
};
template <class T, class U>
struct PNestedReqInnerThenSilentOuter<
    T, U,
    requires(H4Obj t) {
      (requires { typename U::Nope; }, t.T::A::~nope());
    }> {
  static constexpr int v = 1;
};

static_assert(PW<H4, false>::v == 1);
static_assert(PPseudoDtor<H4, false>::v == 1);
static_assert(PMemConv<H4, H4U, false>::v == 1);
static_assert(PRelookFail<RelookObj, false>::v == 1);
static_assert(PH5MemRoot<H5Obj, H4U, false>::v == 1);
static_assert(PNestedReqInnerThenOuter<H4, H4U, false>::v == 1);
static_assert(PNestedReqInTmplArg<H4Bool, H4U, false>::v == 1);
static_assert(PNestedReqInnerThenSilentOuter<H4, H4U, false>::v == 1);

// 10. Round 6 H6 (semantic failures after all names resolve MUST keep their
//     keys and complete rows), H7 (pack requires-expressions MUST keep their
//     keys), and additional silent-exit / return-type-requirement coverage.
struct H6Obj {
  int f(int);
  int g();
  int size;
  using fn_type = void();
};
struct H6Priv {
private:
  int secret();
};
struct H6NoCopy {
  H6NoCopy() = default;
  H6NoCopy(const H6NoCopy&) = delete;
};

template <class T, bool B> struct PWrongArityExtra {
  static constexpr int v = 0;
};
template <class T>
struct PWrongArityExtra<T, requires(T t) { t.g(1); }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PWrongArityFew {
  static constexpr int v = 0;
};
template <class T>
struct PWrongArityFew<T, requires(T t) { t.f(); }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PCallDataMember {
  static constexpr int v = 0;
};
template <class T>
struct PCallDataMember<T, requires(T t) { t.size(); }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PPrivateMember {
  static constexpr int v = 0;
};
template <class T>
struct PPrivateMember<T, requires(T t) { t.secret(); }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PDeletedCopy {
  static constexpr int v = 0;
};
template <class T>
struct PDeletedCopy<T, requires(T t) { T(t); }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PSizeofFn {
  static constexpr int v = 0;
};
template <class T>
struct PSizeofFn<T, requires { sizeof(typename T::fn_type); }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct PWNnsFail {
  static constexpr int v = 0;
};
template <class T>
struct PWNnsFail<T, requires { typename W<T::Nope::template M>; }> {
  static constexpr int v = 1;
};

template <class A, class B> concept H6Same = false;
template <class T, bool B> struct PRetTypeFalse {
  static constexpr int v = 0;
};
template <class T>
struct PRetTypeFalse<T, requires(T t) { { t.g() } -> H6Same<int>; }> {
  static constexpr int v = 1;
};

struct H6RetFailObj {
  struct A {};
  int g();
};
template <class T, bool B> struct PRetTypeArgFail {
  static constexpr int v = 0;
};
template <class T>
struct PRetTypeArgFail<
    T,
    requires(T t) { requires requires { { t.g() } -> H6Same<W<T::A::template Nope>>; }; }> {
  static constexpr int v = 1;
};

template <class Q, bool B> struct PPackReqTrue {
  static constexpr int v = 0;
};
template <class... Ts>
struct PPackReqTrue<L<Ts...>, requires { requires (requires { typename Ts::X; } && ...); }> {
  static constexpr int v = 1;
};

template <class Q, bool B> struct PPackReqFalse {
  static constexpr int v = 0;
};
template <class... Ts>
struct PPackReqFalse<L<Ts...>, requires { requires (requires { typename Ts::Nope; } && ...); }> {
  static constexpr int v = 1;
};

static_assert(PWrongArityExtra<H6Obj, false>::v == 1);
static_assert(PWrongArityFew<H6Obj, false>::v == 1);
static_assert(PCallDataMember<H6Obj, false>::v == 1);
static_assert(PPrivateMember<H6Priv, false>::v == 1);
static_assert(PDeletedCopy<H6NoCopy, false>::v == 1);
static_assert(PSizeofFn<H6Obj, false>::v == 1);
static_assert(PWNnsFail<H4, false>::v == 1);
static_assert(PRetTypeFalse<H6Obj, false>::v == 1);
static_assert(PRetTypeArgFail<H6RetFailObj, false>::v == 1);
static_assert(PPackReqTrue<L<S, HasAll>, true>::v == 1);
static_assert(PPackReqFalse<L<HasAll, S>, false>::v == 1);

// 11. Round 7 H8 (empty-pack fold containing a nested requires-expression must
//     mark entries not-reached without emitting a `spec-miss` or breaking
//     verifier check 3) and M1 (return-type-requirement non-name failures such
//     as `void&` / `int&*` commit keys cleanly while fail-closed name failures
//     like `PRetTypeArgFail` stay absent).
template <class T, class P, bool B> struct IE {
  static constexpr int v = 0;
};
template <class T, class... Ts>
struct IE<
    T, L<Ts...>,
    requires { requires ((requires { typename Ts::X; T::k; }) && ...); }> {
  static constexpr int v = 1;
};

template <class T, class U> concept Any2 = true;
struct NXX {
  int g();
  using X = int;
};

template <class T, class U, bool B> struct R8 {
  static constexpr int v = 0;
};
template <class T, class U>
struct R8<
    T, U,
    requires(T t) {
      t.g();
      typename T::X;
      requires requires { { t.g() } -> Any2<U&>; };
    }> {
  static constexpr int v = 1;
};

template <class T, bool B> struct R2 {
  static constexpr int v = 0;
};
template <class T>
struct R2<T, requires { requires requires { { 0 } -> Any2<T&>; }; }> {
  static constexpr int v = 1;
};

template <class T, class U, bool B> struct R9 {
  static constexpr int v = 0;
};
template <class T, class U>
struct R9<
    T, U,
    requires(T t) { requires requires { { t.g() } -> Any2<U*>; }; }> {
  static constexpr int v = 1;
};

template <class T, class U, bool B> struct R8Top {
  static constexpr int v = 0;
};
template <class T, class U>
struct R8Top<
    T, U,
    requires(T t) {
      t.g();
      typename T::X;
      { t.g() } -> Any2<U&>;
    }> {
  static constexpr int v = 1;
};

template <class T, class U, bool B> struct PRetTypeNameFail {
  static constexpr int v = 0;
};
template <class T, class U>
struct PRetTypeNameFail<
    T, U,
    requires(T t) { { t.g() } -> Any2<typename U::Nope>; }> {
  static constexpr int v = 1;
};

static_assert(IE<S, L<>, true>::v == 1);
static_assert(IE<S, L<S, HasAll>, true>::v == 1);
static_assert(IE<S, L<int, S>, false>::v == 1);
static_assert(R8<NXX, void, false>::v == 1);
static_assert(R2<void, false>::v == 1);
static_assert(R9<NXX, int&, false>::v == 1);
static_assert(R8Top<NXX, void, false>::v == 1);
static_assert(PRetTypeNameFail<NXX, H4, false>::v == 1);
