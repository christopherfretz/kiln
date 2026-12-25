// Rule H (spec/ast.md §18.14.11, WP-5106): what a template head reads charges
// the extent open around its declaration, and a missed head part sets head
// bits (a class template's own; a partial specialization's own and its
// primary template's; an explicit specialization's primary template's). Each
// X row reads a missed base choice (`SN<long>`'s base follows `W`'s
// `noexcept`) in a head, so its value flips with `W`; its key charges
// (`cert=0`) in both worlds. Certified on purpose: X13b (a nested lambda's
// body is not the head), X14 (a qualifier naming the declarator's own class
// is not a read), X17 (a partial specialization's initializer binds only
// that partial specialization), and the O rows formed before the declaration
// that sets the bit (O1a, O5a, O9a; O9c is a clean twin), O5b (it reads
// `Od5<char, int>`, whose pattern was chosen before the partial
// specialization that misses was declared: an identity-only name does not
// read a partial specialization's head bit, an instantiation does), X19 (a class
// body's miss is not its head's, late-parsed member parts included) and X20
// (a head that reads a certified variable template or satisfaction key, and
// an explicit specialization whose arguments name such a class), and X22
// (the clean twins of the X21 qualifier rows), X8k1 and X8k10 (below). O7a
// charges for another reason: its value is delegated to a `constexpr` body.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-head-rule-h.refs
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> T &&decl() noexcept;
template <class X> using GetMine = typename X::mine;
struct MB {
  static constexpr int v = 1;
  using q = Meta;
  using type = Meta;
};
struct OB {
  static constexpr int v = 2;
  using type = Other;
};
using q = Other;
template <class T> struct SN : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {};
constexpr int zz = sizeof(SN<long>);
template <class T> using TA = typename TrB<T>::type;
struct NF8 : SN<long> { using t = q; static constexpr int k = v; };
// X1 identity-only readers of a default
template <class U, class V = SN<long>::type> struct In9 {};
template <class U> using X1a = IC<bool, __is_same(In9<U>, In9<U, Meta>)>;
using x1a = X1a<char>;
template <class U> using X1b = In9<U> *;
using x1b = X1b<char>;
template <class U, class V = SN<long>::type> struct In9d;
template <class U> using X1c = IC<bool, __is_same(In9d<U> *, In9d<U, Meta> *)>;
using x1c = X1c<char>;
template <class U, class V = SN<long>::type> using Al9 = V;
template <class U> using X1d = Al9<U>;
using x1d = X1d<char>;
template <class U, class V = SN<long>::type> constexpr bool vt9 = __is_same(V, Meta);
template <class U> using X1e = IC<bool, vt9<U>>;
using x1e = X1e<char>;
// X2 deduction guide with a default
template <class T> struct DG4 { template <class A> DG4(A, int = 0); };
template <class U, class V = TA<long>> DG4(U, V = V()) -> DG4<V>;
template <class U> using X2 = decltype(DG4(decl<U>()));
using x2 = X2<char>;
// X4 alias of alias
template <class U> using AA1 = TA<long>;
template <class U> using AA2 = AA1<U>;
template <class U> using X4a = AA2<U>;
using x4a = X4a<char>;
template <class U, class V = AA1<U>> struct In4 { using mine = V; };
template <class U> using X4b = GetMine<In4<U>>;
using x4b = X4b<char>;
// X5 template template parameter default
template <bool B> struct PickT { template <class> struct tt { using mine = Meta; }; };
template <> struct PickT<false> { template <class> struct tt { using mine = Other; }; };
template <class U, template <class> class TT = PickT<__is_same(SN<long>::type, Meta)>::template tt>
struct In5 { using mine = typename TT<U>::mine; };
template <class U> using X5 = GetMine<In5<U>>;
using x5 = X5<char>;
// X6 redeclaration through another namespace
namespace N1 { template <class U, class V> struct RU6 { using mine = V; }; }
namespace N1 { template <class U, class V = SN<long>::type> struct RU6; }
namespace N2 { using N1::RU6; template <class U> using X6 = GetMine<RU6<U>>; }
using x6 = N2::X6<char>;
// X8 partial specialization argument list on a rejected match
template <class X, class Y> struct PS { static constexpr int val = 0; };
template <class X> struct PS<X, SN<long>::type> { static constexpr int val = 1; };
template <class U> using X8 = IC<int, PS<U, Other>::val>;
using x8 = X8<char>;
template <class X, class Y> constexpr int vps = 0;
template <class X> constexpr int vps<X, SN<long>::type> = 1;
template <class U> using X8v = IC<int, vps<U, Other>>;
using x8v = X8v<char>;
template <class X, int N> struct PSn { static constexpr int val = 0; };
template <class X> struct PSn<X, SN<long>::v> { static constexpr int val = 1; };
template <class U> using X8n = IC<int, PSn<U, 1>::val>;
using x8n = X8n<char>;
// X9 out-of-line members of a class template
template <class T> struct OC {
  static const int sdm;
  template <class U> struct MC;
  enum class E : int;
  template <class U> static const int sdt;
};
template <class T> const int OC<T>::sdm = SN<long>::v;
template <class U> using X9a = IC<int, OC<U>::sdm>;
using x9a = X9a<char>;
template <class T> template <class U> struct OC<T>::MC : SN<long> {};
template <class U> using X9b = IC<int, OC<U>::template MC<U>::v>;
using x9b = X9b<char>;
template <class T> enum class OC<T>::E : int { e = SN<long>::v };
template <class U> using X9c = IC<int, (int)OC<U>::E::e>;
using x9c = X9c<char>;
template <class T> template <class U> const int OC<T>::sdt = SN<long>::v;
template <class U> using X9d = IC<int, OC<U>::template sdt<U>>;
using x9d = X9d<char>;
// X10 explicit specializations
template <class X> constexpr int ev = 0;
template <> constexpr int ev<SN<long>::type> = 1;
template <class U> using X10a = IC<int, ev<U>>;
using x10a = X10a<Other>;
template <class X> constexpr int ef(X) { return 0; }
template <> constexpr int ef<SN<long>::type>(SN<long>::type) { return 1; }
template <class U> using X10b = IC<int, ef(U{})>;
using x10b = X10b<Other>;
template <class X> constexpr int eg(X) { return 0; }
template <> constexpr int eg(SN<long>::type) { return 1; }
template <class U> using X10c = IC<int, eg(U{})>;
using x10c = X10c<Other>;
template <class X> struct ESD { static const int s; };
template <class X> const int ESD<X>::s = 0;
template <> const int ESD<SN<long>::type>::s = 1;
template <class U> using X10d = IC<int, ESD<U>::s>;
using x10d = X10d<Other>;
template <class X> struct EMF { static constexpr int f() { return 0; } };
template <> constexpr int EMF<SN<long>::type>::f() { return 1; }
template <class U> using X10e = IC<int, EMF<U>::f()>;
using x10e = X10e<Other>;
template <class X> struct EMC { template <class Y> struct In { static constexpr int val = 0; }; };
template <> template <class Y> struct EMC<SN<long>::type>::In { static constexpr int val = 1; };
template <class U> using X10f = IC<int, EMC<U>::template In<U>::val>;
using x10f = X10f<Other>;
// X11 lambdas
constexpr auto lam1 = []() -> SN<long>::type { return {}; };
template <class U> using X11a = decltype(lam1());
using x11a = X11a<char>;
constexpr auto lam2 = [](auto) { return TA<long>{}; };
template <class U> using X11b = decltype(lam2(U{}));
using x11b = X11b<char>;
template <class U, class V = decltype([] { return TA<long>{}; }())> struct In11 { using mine = V; };
template <class U> using X11c = GetMine<In11<U>>;
using x11c = X11c<char>;
struct AM { static auto f(auto) -> SN<long>::type; };
template <class U> using X11d = decltype(AM::f(U{}));
using x11d = X11d<char>;
// X12 member template heads of a class template; extern then defined
template <class T> struct MT12 { template <class U, class V = SN<long>::type> struct In { using mine = V; }; };
template <class U> using X12a = GetMine<typename MT12<int>::template In<U>>;
using x12a = X12a<char>;
template <class T> struct MV12 { template <class U> static constexpr int v = SN<long>::v; };
template <class U> using X12b = IC<int, MV12<int>::template v<U>>;
using x12b = X12b<char>;
template <class U> extern const int ve12;
template <class U> const int ve12 = SN<long>::v;
template <class U> using X12c = IC<int, ve12<U>>;
using x12c = X12c<char>;
// X13 nested lambda body before the read; initializer precision
template <class U, class L = decltype([] { struct Lc {}; return Lc{}; }()), class V = NF8::t>
struct In13 { using mine = V; };
template <class U> using X13a = GetMine<In13<U>>;
using x13a = X13a<char>;
template <class U> constexpr int vp = 0;
template <class U> constexpr int vp<U *> = SN<long>::v;
template <class U> using X13b = IC<int, vp<U>>;
using x13b = X13b<int>;
template <class U> using X13c = IC<int, vp<U *>>;
using x13c = X13c<char>;
// X14 the declarator's own class
struct QC : SN<long> { template <class U> struct In; };
template <class U> struct QC::In { using mine = U; };
template <class U> using X14 = GetMine<QC::In<U>>;
using x14 = X14<char>;
// X16 an implicit instantiation inside a head before the read
template <class T> struct Fresh2 { int x; };
template <class U, int N = sizeof(Fresh2<int>), class V = NF8::t> V f16(U);
template <class U> using X16 = decltype(f16(decl<U>()));
using x16 = X16<char>;
// X17 a partial specialization of a member template outside a class with a miss
struct QE : SN<long> { template <class U, class V> struct Inp { static constexpr int val = 0; }; };
template <class U> struct QE::Inp<U, U *> { static constexpr int val = 1; };
template <class U> using X17 = IC<int, QE::Inp<U, int>::val>;
using x17 = X17<char>;
// O1 default added after a use
template <class U, class V> struct Od1 { using mine = V; };
template <class U> using O1a = Od1<U, int> *;
using o1a = O1a<char>;
template <class U, class V = SN<long>::type> struct Od1;
template <class U> using O1b = Od1<U> *;
using o1b = O1b<char>;
// O5 partial specialization after a use
template <class X, class Y> struct Od5 { static constexpr int val = 0; };
template <class U> using O5a = IC<int, Od5<U, int>::val>;
using o5a = O5a<char>;
template <class X> struct Od5<X, TA<long>> { static constexpr int val = 1; };
template <class U> using O5b = IC<int, Od5<U, int>::val>;
using o5b = O5b<char>;
// O7 function template default added after a use
template <class U, class V> constexpr int od7(U, V = V()) { return sizeof(V); }
template <class U> using O7a = IC<int, od7<U, int>(U{})>;
using o7a = O7a<char>;
template <class U, class V = SN<long>::type> constexpr int od7(U, V);
template <class U> using O7b = IC<int, od7(U{})>;
using o7b = O7b<char>;
// O9 variable template partial specialization after a use
template <class U> constexpr int od9 = 0;
template <class U> using O9a = IC<int, od9<U>>;
using o9a = O9a<char>;
template <class U> constexpr int od9<U *> = SN<long>::v;
template <class U> using O9b = IC<int, od9<U *>>;
using o9b = O9b<char>;
template <class U> using O9c = IC<int, od9<U>>;
using o9c = O9c<int>;
// X18 explicit specializations reached through a dependent selection
template <class U> using Sel = typename Pick<sizeof(U) != 0, Meta, int>::type;
template <class X> constexpr int eh() { return 1; }
template <> constexpr int eh<SN<long>::type>() { return 2; }
template <class U> using X18a = IC<int, eh<Sel<U>>()>;
using x18a = X18a<char>;
template <class X> constexpr int ek(X) { return 1; }
template <> constexpr int ek(SN<long>::type) { return 2; }
template <class U> using X18b = IC<int, ek(Sel<U>{})>;
using x18b = X18b<char>;
template <class T> struct S18 { static const int sv; static constexpr int f() { return 1; } };
template <class T> const int S18<T>::sv = 1;
template <> const int S18<SN<long>::type>::sv = 2;
template <> constexpr int S18<SN<long>::type>::f() { return 2; }
template <class U> using X18c = IC<int, S18<Sel<U>>::sv>;
using x18c = X18c<char>;
template <class U> using X18d = IC<int, S18<Sel<U>>::f()>;
using x18d = X18d<char>;
// X19 a class body (not its head) that misses, with late-parsed member parts
template <class A = int> struct T19a { SN<long> m; unsigned long n = 0; };
template <class U> using X19a = T19a<> *;
using x19a = X19a<char>;
template <class A = int> struct T19b { SN<long> m; unsigned long n; };
template <class U> using X19b = T19b<> *;
using x19b = X19b<char>;
template <class A = int> struct T19c { SN<long> m; void f(int = 0); };
template <class U> using X19c = T19c<> *;
using x19c = X19c<char>;
template <class X> struct FM19 { static constexpr int v = 1; };
template <> struct FM19<int> { SN<long> m; int n = 0; };
template <class U> using X19d = IC<int, FM19<U>::v>;
using x19d = X19d<char>;
// X20 a head that reads a certified variable template or concept
template <class T> inline constexpr bool nt_v = __is_nothrow_constructible(T, T &&);
struct Str { Str(Str &&) noexcept; };
template <class T, bool B = nt_v<Str>> struct UO1 { using mine = T; };
template <class U> using X20a = typename UO1<U, true>::mine;
using x20a = X20a<char>;
struct RM { int *begin(); };
template <class T> concept HasBegin = requires(T t) { t.begin(); };
template <class T, bool B = HasBegin<RM>> struct UO2 { using mine = T; };
template <class U> using X20b = typename UO2<U, true>::mine;
using x20b = X20b<char>;
template <class X> struct HH { static constexpr int v = 1; };
template <> struct HH<UO1<int>> { static constexpr int v = 2; };
template <class U> using X20c = IC<int, HH<U>::v>;
using x20c = X20c<int>;
// X21 a qualifier naming a class in `extent_miss` (`QF`, whose member alias
// reads a missed base choice) charges a declaration that does not declare
// a member of it: a variable's decl-specifiers (with and without an
// initializer, and for every declarator after an out-of-line member
// definition of the same decl-specifiers), a variable template's type, a
// variable template partial specialization's argument list (read where the
// primary is used, whichever specialization is chosen), a function
// template's return type and head, and a class template partial
// specialization's argument list. X22 are the clean twins (`QG` has no
// miss).
struct QF { using T = SN<long>::type; static T a; };
QF::T n21a;
template <class U> using X21a = IC<bool, __is_same(decltype(n21a), Meta) && sizeof(U)>;
using x21a = X21a<char>;
QF::T QF::a{}, n21b{};
template <class U> using X21b = IC<bool, __is_same(decltype(n21b), Meta) && sizeof(U)>;
using x21b = X21b<char>;
template <class U> QF::T vt21 = {};
template <class U> using X21c = decltype(vt21<U>);
using x21c = X21c<char>;
template <class U> constexpr int vp21 = 1;
template <class U> constexpr int vp21<Pick<true, U, QF::T>> = 2;
template <class U> using X21d = IC<int, vp21<Pick<true, U, Other>>>;
using x21d = X21d<char>;
template <class U> QF::T ff21(U);
template <class U> using X21e = decltype(ff21(U{}));
using x21e = X21e<char>;
template <class U, class V = QF::T> V fh21(U);
template <class U> using X21f = decltype(fh21(U{}));
using x21f = X21f<char>;
template <class X, class Y> struct PS21 { static constexpr int val = 0; };
template <class X> struct PS21<X, QF::T> { static constexpr int val = 1; };
template <class U> using X21g = IC<int, PS21<U, Other>::val>;
using x21g = X21g<char>;
struct QG { using T = Meta; static T a; };
QG::T n22a;
template <class U> using X22a = IC<bool, __is_same(decltype(n22a), Meta) && sizeof(U)>;
using x22a = X22a<char>;
QG::T QG::a{}, n22b{};
template <class U> using X22b = IC<bool, __is_same(decltype(n22b), Meta) && sizeof(U)>;
using x22b = X22b<char>;
template <class U> QG::T vt22 = {};
template <class U> using X22c = decltype(vt22<U>);
using x22c = X22c<char>;
template <class U> constexpr int vp22 = 1;
template <class U> constexpr int vp22<Pick<true, U, QG::T>> = 2;
template <class U> using X22d = IC<int, vp22<Pick<true, U, Other>>>;
using x22d = X22d<char>;
template <class U> QG::T ff22(U);
template <class U> using X22e = decltype(ff22(U{}));
using x22e = X22e<char>;
template <class U, class V = QG::T> V fh22(U);
template <class U> using X22f = decltype(fh22(U{}));
using x22f = X22f<char>;
template <class X, class Y> struct PS22 { static constexpr int val = 0; };
template <class X> struct PS22<X, QG::T> { static constexpr int val = 1; };
template <class U> using X22g = IC<int, PS22<U, Meta>::val>;
using x22g = X22g<char>;
// X23 a lambda-expression in a class template's default argument, whose
// body reads a missed alias: the head misses and sets the template's head
// bit, which every formation of `D23<>` reads. The default substitutes to
// a new closure type each time, and opens no key of its own: no repeat of
// it diverges.
using GT23 = Pick<noexcept(W<long>()), MB, OB>::type;
template <class L = decltype([](auto...) -> bool { return __is_same(GT23::type, Meta); })> struct D23 { using type = L; };
static_assert(D23<>::type{}() || !D23<>::type{}());
template <class T> using X23 = IC<bool, D23<>::type{}() && sizeof(T)>;
using x23 = X23<int>;
// X8 (continued) a class template partial specialization's head bit is read
// where the specialization's pattern is chosen, whatever comes of the choice
// (accepted, rejected, ambiguous, or chosen with no definition), not only
// where a body is instantiated. The primary of X8c1 to X8c12 is declared
// only, so no pattern definition exists when the partial specialization
// that misses is rejected (`Meta` against `SN<long>::type` in one world):
// X8c1 and X8c1b (two readers of one specialization), X8c6 (an out-of-line
// member template partial specialization), X8c8 (a non-type parameter's
// type), X8c11 (a partial specialization of an explicitly specialized
// member template), X8c12 (declared partial specializations, the definition
// on the one that misses). X8d1 to X8d9 choose the pattern under a trap or
// another reader: a deduction (X8d1), a pointer conversion (X8d2), a
// template template parameter (X8d3), a default template argument (X8d6), a
// requires-clause (X8d7), a name formed before the reader (X8d8), a
// `noexcept` operand (X8d9). Clean twins, charged only for the argument `T`
// that IsC leaves out: X8k1 (the rejected partial specialization's head is
// clean) and X8k10 (a clean declared-only one, incomplete in both worlds).
template <class T, class = void> struct IsC : IC<bool, false> {};
template <class T> struct IsC<T, decltype(void(sizeof(T)))> : IC<bool, true> {};
struct Base8 {};
template <class A, class B> struct P8c1;
template <class U> struct P8c1<U, SN<long>::type> { static constexpr int v = 2; };
template <class U> using X8c1 = IC<bool, IsC<P8c1<U, Meta>>::value>;
using x8c1 = X8c1<char>;
template <class U> using X8c1b = IC<bool, IsC<P8c1<U, Meta>>::value || sizeof(U) == 7>;
using x8c1b = X8c1b<char>;
template <class T> struct P8c6 { template <class A, class B> struct I; };
template <class T> template <class U> struct P8c6<T>::I<U, SN<long>::type> {};
template <class U> using X8c6 = IC<bool, IsC<typename P8c6<int>::template I<U, Meta>>::value>;
using x8c6 = X8c6<char>;
template <class A, auto P> struct P8c8;
template <class U, SN<long>::type *P> struct P8c8<U, P> {};
template <class U> using X8c8 = IC<bool, IsC<P8c8<U, (Meta *)nullptr>>::value>;
using x8c8 = X8c8<char>;
template <class T> struct P8c11 { template <class A, class B> struct I; };
template <> template <class A, class B> struct P8c11<int>::I;
template <> template <class U> struct P8c11<int>::I<U, SN<long>::type> {};
template <class U> using X8c11 = IC<bool, IsC<P8c11<int>::I<U, Meta>>::value>;
using x8c11 = X8c11<char>;
template <class A, class B> struct P8c12;
template <class U> struct P8c12<U, Meta>;
template <class U> struct P8c12<U, Other>;
template <class U> struct P8c12<U, SN<long>::type> {};
template <class U> using X8c12 = IC<bool, IsC<P8c12<U, Meta>>::value>;
using x8c12 = X8c12<char>;
template <class A, class B> struct P8d1;
template <class U> struct P8d1<U, SN<long>::type> {};
template <class T, class = decltype(sizeof(P8d1<T, Meta>))> constexpr bool g8d1(int) { return true; }
template <class T> constexpr bool g8d1(long) { return false; }
template <class U> using X8d1 = IC<bool, g8d1<U>(0)>;
using x8d1 = X8d1<char>;
template <class A, class B> struct P8d2;
template <class U> struct P8d2<U, SN<long>::type> : Base8 {};
template <class U> using X8d2 = IC<bool, __is_convertible(P8d2<U, Meta> *, Base8 *)>;
using x8d2 = X8d2<char>;
template <class A, class B> struct P8d3;
template <class U> struct P8d3<U, SN<long>::type> {};
template <template <class, class> class TT, class U> using X8d3 = IC<bool, IsC<TT<U, Meta>>::value>;
using x8d3 = X8d3<P8d3, char>;
template <class A, class B> struct P8d6;
template <class U> struct P8d6<U, SN<long>::type> {};
template <class U, bool = IsC<P8d6<U, Meta>>::value> struct DD8d6 {};
template <class U> using X8d6 = IC<bool, __is_same(DD8d6<U>, DD8d6<U, true>)>;
using x8d6 = X8d6<char>;
template <class A, class B> struct P8d7;
template <class U> struct P8d7<U, SN<long>::type> {};
template <class T> requires requires { sizeof(P8d7<T, Meta>); } constexpr bool g8d7(int) { return true; }
template <class T> constexpr bool g8d7(long) { return false; }
template <class U> using X8d7 = IC<bool, g8d7<U>(0)>;
using x8d7 = X8d7<char>;
template <class A, class B> struct P8d8;
template <class U> struct P8d8<U, SN<long>::type> {};
using p8d8m = P8d8<char, Meta>;
template <class T> using X8d8 = IC<bool, IsC<T>::value>;
using x8d8 = X8d8<p8d8m>;
template <class A, class B> struct P8d9;
template <class U> struct P8d9<U, SN<long>::type> { P8d9() noexcept; };
template <class A> constexpr bool n8d9(...) { return false; }
template <class A> constexpr auto n8d9(int) -> decltype(A(), true) { return noexcept(A()); }
template <class U> using X8d9 = IC<bool, n8d9<P8d9<U, Meta>>(0)>;
using x8d9 = X8d9<char>;
template <class A, class B> struct P8k1;
template <class U> struct P8k1<U, Other> {};
template <class U> using X8k1 = IC<bool, IsC<P8k1<U, Meta>>::value>;
using x8k1 = X8k1<char>;
template <class A, class B> struct P8k10 {};
template <class U> struct P8k10<U, Meta>;
template <class U> using X8k10 = IC<bool, !IsC<P8k10<U, Meta>>::value>;
using x8k10 = X8k10<char>;
