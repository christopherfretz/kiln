// A declaration at namespace scope is accounted like a specialization with
// no arguments (spec/ast.md §18.14.11): its extent opens at its head
// (before a template head and the decl-specifiers) and is kept through its
// declarators and initializers, and through a function body only when the
// body decides the function's type (a placeholder return type). A miss puts
// what the
// declaration declares in `extent_miss`: a function (one found by ADL or
// through a using-declaration, a deduction guide, an out-of-line member
// definition), a variable, a typedef or alias, an enumeration (its
// enumerators), a concept and a function, variable or alias template. A
// key charges where it names such an entity, where it substitutes such a
// template (an alias template's pattern, a concept's constraint) and where
// a specialization of it is declared. A declarator's own part charges that
// declarator alone, and a miss in the initializer of a variable whose
// value no constant expression reads is not read by its uses. A
// lambda-expression's closure has an extent of its own, open from its
// introducer through its declarator and, for a deduced return type, its
// body. Each `k` row charges (its value flips with `W`'s `noexcept`); the
// `c` rows are clean twins, which stay complete. Known gap (`g7`,
// `unaccounted=0` while the value flips): a constexpr function's body read
// by a constant evaluation, outside the declaration as a member's is.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-namespace-declarations.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
// `TrB<long>` reads an unkeyed `noexcept` (`extent_miss`); `TrBC` is clean.
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
template <class T> using Ret = decltype(((T *)0)->f());
template <class F> using Call = decltype((*(F *)0)());

// Functions: found by ADL, through a using-declaration, a function
// template's non-dependent return type, a deduced return type, a
// deduction guide, an out-of-line placeholder member.
struct Tg {};
TrB<long>::type adl_g(Tg);
template <class T> using AdlG = decltype(adl_g(T{}));
using k1 = AdlG<Tg>;
struct TgC {};
TrBC<long>::type adl_gc(TgC);
template <class T> using AdlGC = decltype(adl_gc(T{}));
using c1 = AdlGC<TgC>;
namespace ns {
struct Tn {};
TrB<long>::type adl_n(Tn);
} // namespace ns
using ns::adl_n;
template <class T> using AdlN = decltype(adl_n(T{}));
using k2 = AdlN<ns::Tn>;
template <class U> TrB<long>::type ft(U);
template <class T> using FT = decltype(ft(T{}));
using k3 = FT<int>;
template <class U> TrBC<long>::type ftc(U);
template <class T> using FTC = decltype(ftc(T{}));
using c3 = FTC<int>;
template <class U> auto fd(U) { return TrB<long>::type{}; }
template <class T> using FD = decltype(fd(T{}));
using k4 = FD<int>;
template <class T> struct DG {
  template <class U> DG(U) {}
};
DG(int) -> DG<TrB<long>::type>;
template <class T> using DGT = decltype(DG(T{}));
using k5 = DGT<int>;
struct DS { auto f() const; };
auto DS::f() const { return TrB<long>::type{}; }
using k6 = Ret<DS>;
struct DSC { auto f() const; };
auto DSC::f() const { return TrBC<long>::type{}; }
using c6 = Ret<DSC>;
// A written return type: the body is not read.
struct DSW { Meta f() const; };
Meta DSW::f() const { (void)TrB<long>::type{}; return {}; }
using c7 = Ret<DSW>;
inline Meta fw() { (void)TrB<long>::type{}; return {}; }
template <class T> using FW = decltype(fw(), T{});
using c8 = FW<Meta>;
constexpr bool cf() { return noexcept(W<long>()); }
template <class T> using CF = IC<bool, cf() && sizeof(T)>;
using g7 = CF<int>;
struct Tq {};
int pq(Tq, TrB<long>::type);
template <class T, class = void> struct HasPQ { static constexpr bool value = false; };
template <class T> struct HasPQ<T, decltype((void)pq(T{}, Meta{}))> {
  static constexpr bool value = true;
};
using k8 = IC<bool, HasPQ<Tq>::value>;

// Aliases and typedefs, read as a member's return type.
using GT = TrB<long>::type;
struct UG { GT f() const; };
using k9 = Ret<UG>;
using GTC = TrBC<long>::type;
struct UGC { GTC f() const; };
using c9 = Ret<UGC>;
typedef TrB<long>::type GT2;
struct UG2 { GT2 f() const; };
using k10 = Ret<UG2>;
using GT3 = GT;
struct UG3 { GT3 f() const; };
using k11 = Ret<UG3>;

// Lambdas: a written and a deduced return type; a body read under a
// written return type is not the closure's declaration.
inline auto lam = []() -> TrB<long>::type { return {}; };
using k12 = Call<decltype(lam)>;
inline auto lamc = []() -> TrBC<long>::type { return {}; };
using c12 = Call<decltype(lamc)>;
inline auto lamd = [] { return TrB<long>::type{}; };
using k13 = Call<decltype(lamd)>;
inline auto lamw = []() -> Meta { (void)TrB<long>::type{}; return {}; };
using c13 = Call<decltype(lamw)>;

// An alias template's pattern, read by every substitution.
template <class U> using NG = TrB<long>::type;
using k14 = NG<int>;
template <class U> using NGC = TrBC<long>::type;
using c14 = NGC<int>;

// Variables: a type, a value, an auto type, a variable template, an
// explicit specialization, an out-of-line static data member.
extern TrB<long>::type gv;
template <class T> using DV = decltype((T{}, gv));
using k15 = DV<int>;
extern TrBC<long>::type gvc;
template <class T> using DVC = decltype((T{}, gvc));
using c15 = DVC<int>;
constexpr bool vb = noexcept(W<long>());
template <class T> using VB = IC<bool, vb && sizeof(T)>;
using k16 = VB<int>;
constexpr bool vbc = __is_same(TrBC<long>::type, Meta);
template <class T> using VBC = IC<bool, vbc && sizeof(T)>;
using c16 = VBC<int>;
inline auto gv3 = TrB<long>::type{};
struct UU { decltype(gv3) f() const; };
using k17 = Ret<UU>;
template <class T> constexpr bool vt = noexcept(W<long>());
template <class T> using VT = IC<bool, vt<T>>;
using k18 = VT<int>;
template <class T> constexpr bool vs = false;
template <> constexpr bool vs<int> = noexcept(W<long>());
template <class T> using VS = IC<bool, vs<T>>;
using k19 = VS<int>;
struct SM { static const bool v; };
const bool SM::v = noexcept(W<long>());
template <class T> using SMV = IC<bool, SM::v && sizeof(T)>;
using k20 = SMV<int>;
// Per declarator: the clean declarator of a declaration whose other
// declarator reads stays clean, and so does a variable whose initializer
// alone reads when no constant expression reads its value.
inline TrBC<long>::type gva{}, gvb{};
struct UV { decltype(gvb) f() const; };
using c21 = Ret<UV>;
inline int gvm = sizeof(TrB<long>::type), gvn = 0;
struct UV2 { decltype(gvn) f() const; };
using c22 = Ret<UV2>;
inline int gvi = noexcept(W<long>());
struct UI { decltype(gvi) f() const; };
using c23 = Ret<UI>;

// Enumerators, concepts and noexcept.
enum { en = noexcept(W<long>()) };
template <class T> using EN = IC<int, en + sizeof(T) * 0>;
using k24 = EN<int>;
template <class T> concept Cn = __is_same(typename TrB<long>::type, Meta) && sizeof(T) > 0;
template <class T> using CN = IC<bool, Cn<T>>;
using k25 = CN<int>;
void nf(int) noexcept(noexcept(W<long>()));
template <class T> using NF = IC<bool, noexcept(nf(T{}))>;
using k26 = NF<int>;

// A lambda in a function body: its closure's extent is the same.
inline auto blk() { return [] { return TrB<long>::type{}; }; }
using k27 = Call<decltype(blk())>;
inline auto blkc() { return [] { return TrBC<long>::type{}; }; }
using c27 = Call<decltype(blkc())>;
