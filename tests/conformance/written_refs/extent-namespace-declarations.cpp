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
// `c` rows are clean twins, which stay complete; `o` rows are conservative
// charges (no flip). `g7`, a constexpr body, was a known gap; it charges
// through the body closure of the evaluation that calls it (WP-4641), as
// the generic lambda bodies (`k45`..`k48`) do in every order (WP-5089).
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
// written return type is not the closure's declaration, but it charges a
// use naming the call operator (`o13`: conservative, the call's type does
// not read it).
inline auto lam = []() -> TrB<long>::type { return {}; };
using k12 = Call<decltype(lam)>;
inline auto lamc = []() -> TrBC<long>::type { return {}; };
using c12 = Call<decltype(lamc)>;
inline auto lamd = [] { return TrB<long>::type{}; };
using k13 = Call<decltype(lamd)>;
inline auto lamw = []() -> Meta { (void)TrB<long>::type{}; return {}; };
using o13 = Call<decltype(lamw)>;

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

// Structured bindings: a binding reads its decomposition's declaration,
// through an initializer that missed, a missed variable it binds to, and
// the tuple-like protocol.
template <class T> struct Box { T t; };
auto [sb] = Box<TrB<long>::type>{};
struct US { decltype(sb) f() const; };
using k28 = Ret<US>;
inline Box<TrB<long>::type> bx{};
auto &[sb2] = bx;
template <class T> using DB2 = decltype((T{}, sb2));
using k29 = DB2<int>;
auto [sbc] = Box<TrBC<long>::type>{};
struct USC { decltype(sbc) f() const; };
using c28 = Ret<USC>;
namespace std {
template <class> struct tuple_size;
template <decltype(sizeof 0), class> struct tuple_element;
} // namespace std
template <class T> struct TB {
  template <decltype(sizeof 0) I> T get() const { return {}; }
};
template <class T> struct std::tuple_size<TB<T>> { static constexpr decltype(sizeof 0) value = 1; };
template <class T> struct std::tuple_element<0, TB<T>> { using type = T; };
auto [tb] = TB<TrB<long>::type>{};
struct UT { decltype(tb) f() const; };
using k30 = Ret<UT>;
template <class T> using DT = decltype((T{}, tb));
using k31 = DT<int>;
auto [tbc] = TB<TrBC<long>::type>{};
struct UTC { decltype(tbc) f() const; };
using c30 = Ret<UTC>;

// Conservative charges (`o` rows, charged while the value does not flip):
// a use of a `constexpr` variable whose initializer missed charges even
// when it reads only the variable's type or address.
struct UD { decltype(vb) f() const; };
using o1 = Ret<UD>;
template <class T> using AD = decltype((T{}, &vb));
using o2 = AD<int>;

// A lambda body under a written return type is not the declaration of a
// variable holding the closure: the closure type does not depend on it.
struct UL { decltype(lamw) f() const; };
using c32 = Ret<UL>;
// A body called by a constant evaluation in the declaration is read by it
// (an immediately invoked lambda); a body called later charges through the
// call operator, the static invoker or the conversion function it names,
// whatever object the closure is (the variable, a copy, a prvalue).
constexpr bool iv = []() -> bool { return noexcept(W<long>()); }();
template <class T> using IV = IC<bool, iv && sizeof(T)>;
using k33 = IV<int>;
inline auto ic = IC<bool, []() -> bool { return noexcept(W<long>()); }()>{};
struct UIC { decltype(ic) f() const; };
using k34 = Ret<UIC>;
inline auto lamv = []() -> bool { return noexcept(W<long>()); };
template <class T> using CLV = IC<bool, lamv() && sizeof(T)>;
using k35 = CLV<int>;
constexpr auto lamx = []() -> bool { return noexcept(W<long>()); };
template <class T> using CLX = IC<bool, lamx() && sizeof(T)>;
using k36 = CLX<int>;
constexpr auto lamz = decltype(lamv){};
template <class T> using CLZ = IC<bool, lamz() && sizeof(T)>;
using k37 = CLZ<int>;
template <class T> using CLP = IC<bool, decltype(lamv){}() && sizeof(T)>;
using k38 = CLP<int>;
template <class T> using CLF = IC<bool, (+decltype(lamv){})() && sizeof(T)>;
using k39 = CLF<int>;
// `k40` charges because its body reads a dependent part (`sizeof(x)`);
// a generic body's non-dependent reads alone charge too (`k45`).
inline auto lamg = [](auto x) -> bool { return noexcept(W<long>()) && sizeof(x); };
template <class T> using CLG = IC<bool, decltype(lamg){}(0) && sizeof(T)>;
using k40 = CLG<int>;
inline auto lamq = ((void)0, []() -> bool { return noexcept(W<long>()); });
template <class T> using CLQ = IC<bool, decltype(lamq){}() && sizeof(T)>;
using k41 = CLQ<int>;
inline auto lamvc = []() -> bool { return sizeof(int) == 4; };
constexpr auto lamzc = decltype(lamvc){};
template <class T> using CLZC = IC<bool, lamzc() && sizeof(T)>;
using c37 = CLZC<int>;
template <class T> using CLPC = IC<bool, decltype(lamvc){}() && sizeof(T)>;
using c38 = CLPC<int>;
struct ULV { decltype(lamv) f() const; };
using c42 = Ret<ULV>;
inline const auto lamk = []() -> bool { return noexcept(W<long>()); };
struct UK { decltype(lamk) f() const; };
using c43 = Ret<UK>;
template <class F> using Inv = decltype((void)(*(F *)0)(), true);
using o44 = Inv<decltype(lamv)>;

// `k45`..`k47`: a generic lambda's call operator is a template specialized
// after the declaration has ended. `vb` read `noexcept(W<long>())` first,
// so the body's read raises no charge where it is written, but a constant
// evaluation that calls the operator walks its body (WP-4641): these calls
// charge in every order, written and deduced return type alike; a body that
// missed where written sets its call operator template's bit (WP-5089).
inline auto lg1 = [](auto) -> bool { return noexcept(W<long>()); };
template <class T> using G1 = IC<bool, decltype(lg1){}(0) && sizeof(T)>;
using k45 = G1<int>;
template <class T> using G1V = IC<bool, lg1(0) && sizeof(T)>;
using k46 = G1V<int>;
inline auto lg3 = [](auto) { return noexcept(W<long>()); };
template <class T> using G3V = IC<bool, lg3(0) && sizeof(T)>;
using k47 = G3V<int>;
// The same for a closure returned from an inline function (`k48`); the
// non-generic twin (`k49`) charges. A call through a constexpr static
// data member (`k50`) or a constexpr variable template (`k51`) holding a
// generic lambda charges, conservatively (a clean closure there charges
// too). The other positions are pinned in
// `extent-namespace-read-coverage.cpp`.
inline auto mk() { return [](auto) -> bool { return noexcept(W<long>()); }; }
template <class T> using P1 = IC<bool, decltype(mk()){}(0) && sizeof(T)>;
using k48 = P1<int>;
inline auto mk5() { return []() -> bool { return noexcept(W<long>()); }; }
template <class T> using P5 = IC<bool, decltype(mk5()){}() && sizeof(T)>;
using k49 = P5<int>;
struct SG { static constexpr auto sg = [](auto) -> bool { return noexcept(W<long>()); }; };
template <class T> using PS = IC<bool, SG::sg(0) && sizeof(T)>;
using k50 = PS<int>;
template <class U> constexpr auto vg = [](auto) -> bool { return noexcept(W<long>()); };
template <class T> using PV = IC<bool, vg<int>(0) && sizeof(T)>;
using k51 = PV<int>;

// A typedef or alias written as a nested-name-specifier component is a use
// of it ([basic.lookup.qual.general]/1): an alias (`k56`), a typedef
// (`k57`), an alias in a namespace (`k58`), one over a closure (`k59`),
// one named through a using-declaration (`k61`), in a base-specifier
// (`k62`), in an elaborated-type-specifier (`k63`) and a member typedef of
// a closure (`k64`); `c60` is the clean twin.
template <class X> struct NB { using type = X; };
using NGT = NB<TrB<long>::type>;
struct UN1 { NGT::type f() const; };
using k56 = Ret<UN1>;
typedef NB<TrB<long>::type> NTG;
struct UN2 { NTG::type f() const; };
using k57 = Ret<UN2>;
namespace nq {
using NQG = NB<TrB<long>::type>;
} // namespace nq
struct UN3 { nq::NQG::type f() const; };
using k58 = Ret<UN3>;
using NLT = NB<decltype([]() -> bool { return noexcept(W<long>()); })>;
template <class T> using NL = IC<bool, NLT::type{}() && sizeof(T)>;
using k59 = NL<int>;
using NGTC = NB<TrBC<long>::type>;
struct UN4 { NGTC::type f() const; };
using c60 = Ret<UN4>;
namespace nu {
using ::NGT;
} // namespace nu
struct UN5 { nu::NGT::type f() const; };
using k61 = Ret<UN5>;
struct UN6 : NGT::type {};
template <class T> using NBS = IC<bool, __is_base_of(Meta, UN6) && sizeof(T)>;
using k62 = NBS<int>;
template <class X> struct NI { struct In { X x; }; };
using NGI = NI<TrB<long>::type>;
struct UN7 { struct NGI::In *f() const; };
using k63 = Ret<UN7>;
using NLC = decltype([]() -> bool { return noexcept(W<long>()); });
using NHL = NB<NLC>;
template <class T> using NH = IC<bool, NHL::type{}() && sizeof(T)>;
using k64 = NH<int>;
