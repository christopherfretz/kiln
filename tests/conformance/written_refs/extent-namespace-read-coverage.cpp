// Read coverage of namespace-scope declaration extents (spec/ast.md
// §18.14.11), pinned on both sides of the rule. A namespace-scope
// declaration's extent holds every non-dependent read made between the
// start and the end of that declaration, and a reader is charged where it
// names the declaration (here: a typedef or alias written as a
// nested-name-specifier component, the `kA` rows; `cA1` is their clean
// twin). Not held: a non-dependent read made while parsing a template
// pattern at a point that is not itself a namespace-scope declaration
// head, and the body of a call operator specialized after the declaration
// containing its lambda-expression has ended. Those, and the other open
// paths below, are `g` rows. Every `g` row here now charges through a
// class template's member extents (WP-5068), the body closure (WP-4641), a
// variable's initialization bit (WP-5058), an enum-base's extent (WP-5078),
// a template's head bit (WP-5106), a concept's bit (WP-5125), or a
// template pattern's requires-clause and default-argument bits (WP-5095),
// and keeps its name; generic lambdas' rows are `k` rows (WP-5089, at the
// end). `o` rows began as conservative charges (`oO1`, `oO2`, `oO4` are
// now complete under WP-5099); `c` rows are clean and complete.
// (All former open `g` rows in this file are now closed and charged.)
//@ std: c++20
//@ args: -fclang-compat=22 -fkiln-written-ref-keys
//@ written-refs: extent-namespace-read-coverage.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrBC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
template <class T> using Ret = decltype(((T *)0)->f());
template <class T> struct Box { T t; using type = T; };
struct D6 : TrB<long>::type {};
struct S { constexpr operator D6 *() const { return nullptr; } };
struct X { int v; constexpr X(Meta *) : v(1) {} constexpr X(Other *) : v(2) {} };
using GT = Box<TrB<long>::type>;
namespace NS {
using QGT = Box<TrB<long>::type>;
} // namespace NS
constexpr bool vb = noexcept(W<long>());

// A typedef or alias named in a nested-name-specifier is read: directly,
// qualified, after `typename`, through a using-declaration, in an
// expression, in a pointer to member, in a key's own pattern, in an alias
// template's pattern, and over a closure.
struct UA1 { GT::type f() const; };
using kA1 = Ret<UA1>;
struct UA2 { NS::QGT::type f() const; };
using kA2 = Ret<UA2>;
struct UA3 { typename GT::type f() const; };
using kA3 = Ret<UA3>;
namespace N9 {
using NS::QGT;
} // namespace N9
struct UA4 { N9::QGT::type f() const; };
using kA4 = Ret<UA4>;
struct UA5 { decltype(GT::type{}) f() const; };
using kA5 = Ret<UA5>;
struct UA6 { decltype(&GT::t) f() const; };
using kA6 = Ret<UA6>;
template <class T> using XA7 = decltype((T{}, GT::type{}));
using kA7 = XA7<int>;
template <class U> using NG2 = GT::type;
struct UA8 { NG2<int> f() const; };
using kA8 = Ret<UA8>;
template <class L> struct DT { using type = L; };
using LT = DT<decltype([]() -> bool { return noexcept(W<long>()); })>;
template <class T> using XA9 = IC<bool, LT::type{}() && sizeof(T)>;
using kA9 = XA9<int>;
using GTC = Box<TrBC<long>::type>;
struct UC1 { GTC::type f() const; };
using cA1 = Ret<UC1>;

// These formerly open paths now charge in both noexcept worlds (WP-5111).
// The layout read in `XA10<E9>` sees the miss from E9's enum-base (WP-5078).
// The readers in `XA11` and `XA11S` bind the first declaration and see the
// miss that the initializer later publishes there (WP-5058). The missed
// explicit specialization heads charge through the primary template's bit.
// Choosing a class pattern reads the partial specialization's bit, even
// when it does not match (rule H, WP-5106). The clean and order controls
// below keep theirs, but `XA12Early` (WP-5834). The `gA` names identify the
// original gap rows.
enum E9 : Pick<noexcept(W<long>()), char, int>::type {};
template <class U> using XA10 = IC<unsigned long, sizeof(U)>;
using gA10 = XA10<E9>;
extern const bool eb;
template <class T> using XA11 = IC<bool, eb && sizeof(T)>;
constexpr bool eb = noexcept(W<long>());
using gA11 = XA11<int>;
struct SE { static const bool eb; };
template <class T> using XA11S = IC<bool, SE::eb && sizeof(T)>;
const bool SE::eb = noexcept(W<long>());
using gA11s = XA11S<int>;
template <class T> struct X30 { using type = Other; };
template <> struct X30<TrB<long>::type> { using type = Meta; };
template <class U> using XA12 = typename X30<U>::type;
using gA12 = XA12<Meta>;
template <class T> constexpr int v12 = 2;
template <> constexpr int v12<TrB<long>::type> = 1;
template <class U> using XA12V = IC<int, v12<U>>;
using gA12v = XA12V<Meta>;
template <class T, class = Meta> struct P13 { using type = Other; };
template <class T> struct P13<T, TrB<long>::type> { using type = Meta; };
template <class U> using XA13 = typename P13<U>::type;
using gA13 = XA13<int>;

// Template pattern non-dependent reads (a class template's members, a
// function template's default argument or requires-clause, a template-head
// default argument, a concept definition). Requires-clause non-dependent
// operands (`gB9`, `gB13`) charge the declaring template and its reader
// directly (WP-5095). A concept definition's reads charge through its bit
// (`gB12`, `gB16h`, WP-5125). A class template's members (`gB1`-`gB3`,
// `gB5`-`gB7`) are held by their member extents (WP-5068) and charge; so do
// a `constexpr` function template's default argument (`gB8`) and a lambda
// in a template-head default argument (`gB11`), through the body closure
// (WP-4641). A template-head default argument naming a missed variable
// (`gB4`) charges through the variable's bit (WP-5058).
template <class T> struct K1 { static constexpr bool k = vb; };
template <class T> using XB1 = IC<bool, K1<T>::k>;
using gB1 = XB1<int>;
template <class T> struct K2 { enum { k = vb }; };
template <class T> using XB2 = IC<int, K2<T>::k>;
using gB2 = XB2<int>;
template <class T> struct K3 { bool m = vb; };
template <class T> using XB3 = IC<bool, K3<T>{}.m>;
using gB3 = XB3<int>;
template <class T, bool B = vb> struct K4 { using type = IC<bool, B>; };
template <class T> using XB4 = typename K4<T>::type;
using gB4 = XB4<int>;
template <class T, int N = X(S{}).v> struct K4b { using type = IC<int, N>; };
template <class T> using XB4B = typename K4b<T>::type;
using gB4b = XB4B<int>;
template <class T> struct K5 : Pick<vb, Meta, Other>::type {};
template <class T> using XB5 = IC<bool, __is_base_of(Meta, K5<T>)>;
using gB5 = XB5<int>;
template <class T> struct K6 { using type = typename Pick<vb, Meta, Other>::type; };
template <class T> using XB6 = typename K6<T>::type;
using gB6 = XB6<int>;
template <class T> struct C7 { static TrB<long>::type f(); };
template <class U> using XB7 = decltype(C7<U>::f());
using gB7 = XB7<int>;
template <class T> constexpr bool f8(T, bool b = noexcept(W<long>())) { return b; }
template <class U> using XB8 = IC<bool, f8(U{})>;
using gB8 = XB8<int>;
template <class T>
  requires(noexcept(W<long>()))
Meta f9(T);
Other f9(...);
template <class U> using XB9 = decltype(f9(U{}));
using gB9 = XB9<int>;
template <class T, class U = GT::type> struct C10 { using type = U; };
template <class V> using XB10 = typename C10<V>::type;
using gB10 = XB10<int>;
template <class L = decltype([]() -> bool { return noexcept(W<long>()); })> struct D11 { using type = L; };
template <class T> using XB11 = IC<bool, D11<>::type{}() && sizeof(T)>;
using gB11 = XB11<int>;
template <class T> concept C12 = []() -> bool { return noexcept(W<long>()); }() && sizeof(T) > 0;
template <class T> using XB12 = IC<bool, C12<T>>;
using gB12 = XB12<int>;
template <class T>
Meta f13(T)
  requires([]() -> bool { return noexcept(W<long>()); }());
Other f13(...);
template <class T> using XB13 = decltype(f13(T{}));
using gB13 = XB13<int>;

// A generic lambda's body whose call operator is specialized after the
// declaration containing the lambda-expression has ended, after `vb`'s
// earlier read: a namespace-scope variable, a `static inline` member, a
// data member's closure type, a member alias, a namespace-scope alias of
// the closure type, a closure returned from an inline function, a default
// template argument and a concept definition. A constant evaluation that
// calls the operator walks its body (WP-4641), so all charge in every
// order; the concept definition's (`gB16h`) through the concept's bit
// (WP-5125). A call through a `constexpr` variable or static data member
// holding the closure charges (`kSG`, `kLC`); a clean one too (`oLCC`).
inline auto l16 = [](auto...) -> bool { return noexcept(W<long>()); };
template <class T> using XB16A = IC<bool, l16() && sizeof(T)>;
using kB16a = XB16A<int>;
struct SI16 { static inline auto sg = [](auto...) -> bool { return noexcept(W<long>()); }; };
template <class T> using XB16B = IC<bool, SI16::sg() && sizeof(T)>;
using kB16b = XB16B<int>;
struct NM16 { decltype([](auto...) -> bool { return noexcept(W<long>()); }) f; };
template <class T> using XB16C = IC<bool, NM16{}.f() && sizeof(T)>;
using kB16c = XB16C<int>;
struct AM16 { using L = decltype([](auto...) -> bool { return noexcept(W<long>()); }); };
template <class T> using XB16D = IC<bool, AM16::L{}() && sizeof(T)>;
using kB16d = XB16D<int>;
using LA16 = decltype([](auto...) -> bool { return noexcept(W<long>()); });
template <class T> using XB16E = IC<bool, LA16{}() && sizeof(T)>;
using kB16e = XB16E<int>;
inline auto mk16() { return [](auto...) -> bool { return noexcept(W<long>()); }; }
template <class T> using XB16F = IC<bool, decltype(mk16()){}() && sizeof(T)>;
using kB16f = XB16F<int>;
template <class L = decltype([](auto...) -> bool { return noexcept(W<long>()); })> struct D16 { using type = L; };
template <class T> using XB16G = IC<bool, D16<>::type{}() && sizeof(T)>;
using kB16g = XB16G<int>;
template <class T> concept C16 = ([](auto...) -> bool { return noexcept(W<long>()); })() && sizeof(T) > 0;
template <class T> using XB16H = IC<bool, C16<T>>;
using gB16h = XB16H<int>;
struct SG16 { static constexpr auto sg = [](auto...) -> bool { return noexcept(W<long>()); }; };
template <class T> using XSG = IC<bool, SG16::sg() && sizeof(T)>;
using kSG = XSG<int>;
constexpr auto lc = [](auto...) -> bool { return noexcept(W<long>()); };
template <class T> using XLC = IC<bool, lc() && sizeof(T)>;
using kLC = XLC<int>;
constexpr auto lcc = [](auto...) -> bool { return sizeof(int) == 4; };
template <class T> using XLCC = IC<bool, lcc() && sizeof(T)>;
using oLCC = XLCC<int>;

// A `noexcept` operator, a requires-expression and two traits over
// non-template classes with no miss, in a namespace-scope declaration: under
// WP-5099, `oO1`, `oO2`, `oO3` (complete since WP-5058) and `oO4` stay
// complete through their closed proofs, while the value-flipping `kR` rows
// below still charge.
struct PlainB {};
struct PlainD : PlainB { int x; };
constexpr bool n1 = noexcept(PlainD());
template <class T> using XO1 = IC<bool, n1 && sizeof(T)>;
using oO1 = XO1<int>;
constexpr bool n2 = requires { sizeof(PlainD); };
template <class T> using XO2 = IC<bool, n2 && sizeof(T)>;
using oO2 = XO2<int>;
constexpr bool n3 = __is_pointer_interconvertible_base_of(PlainB, PlainD);
template <class T> using XO3 = IC<bool, n3 && sizeof(T)>;
using oO3 = XO3<int>;
using T9 = IC<bool, __is_layout_compatible(PlainD, PlainD)>;
struct UO4 { T9 f() const; };
using oO4 = Ret<UO4>;
// A class whose constructor, member or field missed still charges.
struct PQ1 { PQ1() noexcept(vb); };
constexpr bool q1 = noexcept(PQ1());
template <class T> using XQ1 = IC<bool, q1 && sizeof(T)>;
using kQ1 = XQ1<int>;
struct PQ2 { PQ1 m; };
constexpr bool q2 = noexcept(PQ2());
template <class T> using XQ2 = IC<bool, q2 && sizeof(T)>;
using kQ2 = XQ2<int>;
struct PQ3 { Pick<noexcept(W<long>()), int, char>::type x; };
constexpr bool q3 = requires { sizeof(PQ3); } && sizeof(PQ3) == sizeof(int);
template <class T> using XQ3 = IC<bool, q3 && sizeof(T)>;
using kQ3 = XQ3<int>;
// A class with no miss whose fact was formed through a `constexpr` function
// body, a generic lambda's body or a class template's static member (held by
// its member extent, WP-5068): `noexcept`, a requires-expression or a trait
// the walk does not count as proved over it charges by default-deny. A
// proved trait and `sizeof` over it charge too (the `gS` rows at the end).
constexpr bool fb() { return noexcept(W<long>()); }
struct PF { PF() noexcept(fb()); };
constexpr bool r1 = noexcept(PF());
template <class T> using XR1 = IC<bool, r1 && sizeof(T)>;
using kR1 = XR1<int>;
struct PF2 { PF m; };
constexpr bool r2 = noexcept(PF2());
template <class T> using XR2 = IC<bool, r2 && sizeof(T)>;
using kR2 = XR2<int>;
struct PL { char a[fb() ? 1 : 2]; };
struct PL1 { char a[1]; };
constexpr bool r3 = __is_layout_compatible(PL, PL1);
template <class T> using XR3 = IC<bool, r3 && sizeof(T)>;
using kR3 = XR3<int>;
inline auto gl = [](auto) -> bool { return noexcept(W<long>()); };
struct PG { PG() noexcept(gl(0)); };
constexpr bool r4 = noexcept(PG());
template <class T> using XR4 = IC<bool, r4 && sizeof(T)>;
using kR4 = XR4<int>;
template <class T> struct KR5 { static constexpr bool k = noexcept(W<long>()); };
struct PK { PK() noexcept(KR5<int>::k); };
constexpr bool r5 = noexcept(PK());
template <class T> using XR5 = IC<bool, r5 && sizeof(T)>;
using kR5 = XR5<int>;
using TR6 = IC<bool, noexcept(PF())>;
struct UR6 { TR6 f() const; };
using kR6 = Ret<UR6>;
// A type trait the walk counts as proved (a nothrow trait evaluated under
// the declaration's extent) and `sizeof` over a fixed-layout class whose fact
// came from a `constexpr` function's body or a generic lambda's body charge
// through the body closure (WP-4641), conservatively: at namespace scope
// (`gS1`..`gS7`, `kS9`, `kS10`) and in a class's static member (`kS8`,
// `kS11`, `kS12`).
constexpr bool s1 = sizeof(PL) == 1;
template <class T> using XS1 = IC<bool, s1 && sizeof(T)>;
using gS1 = XS1<int>;
constexpr bool s2 = __is_nothrow_constructible(PF);
template <class T> using XS2 = IC<bool, s2 && sizeof(T)>;
using gS2 = XS2<int>;
struct PA { PA &operator=(const PA &) noexcept(fb()); };
constexpr bool s3 = __is_nothrow_assignable(PA &, const PA &);
template <class T> using XS3 = IC<bool, s3 && sizeof(T)>;
using gS3 = XS3<int>;
struct PD { ~PD() noexcept(fb()); };
constexpr bool s4 = __is_nothrow_destructible(PD);
template <class T> using XS4 = IC<bool, s4 && sizeof(T)>;
using gS4 = XS4<int>;
struct PB : PF {};
using TA7 = IC<bool, __is_nothrow_constructible(PB)>;
struct UA7 { TA7 f() const; };
using gS7 = Ret<UA7>;
struct HC8 { static constexpr bool b = __is_nothrow_constructible(PF); };
template <class T> using XS8 = IC<bool, HC8::b && sizeof(T)>;
using kS8 = XS8<int>;
constexpr bool s9 = __is_nothrow_constructible(PG);
template <class T> using XS9 = IC<bool, s9 && sizeof(T)>;
using kS9 = XS9<int>;
struct PGL { char a[gl(0) ? 1 : 2]; };
constexpr bool s10 = sizeof(PGL) == 1;
template <class T> using XS10 = IC<bool, s10 && sizeof(T)>;
using kS10 = XS10<int>;
struct HG11 { static constexpr bool b = __is_nothrow_constructible(PG); };
template <class T> using XS11 = IC<bool, HG11::b && sizeof(T)>;
using kS11 = XS11<int>;
struct HL12 { static constexpr bool b = sizeof(PL) == 1; };
template <class T> using XS12 = IC<bool, HL12::b && sizeof(T)>;
using kS12 = XS12<int>;

// A lambda's body that missed where it is written puts its call operator
// (a generic lambda's: the call operator template's pattern) in
// `body_miss`, a pattern bit read by every specialization a constant
// evaluation calls (WP-5089). It carries a read no walk re-checks: a
// default template argument's body naming a missed alias, after the
// alias's earlier read (`GT` above): generic under a written (`kB16i`) and
// a deduced (`kB16j`) return type, and non-generic (`kB16k`).
template <class L = decltype([](auto...) -> bool { return __is_same(GT::type, Meta); })> struct D16I { using type = L; };
static_assert(D16I<>::type{}() || !D16I<>::type{}());
template <class T> using XB16I = IC<bool, D16I<>::type{}() && sizeof(T)>;
using kB16i = XB16I<int>;
template <class L = decltype([](auto...) { return __is_same(GT::type, Meta); })> struct D16J { using type = L; };
template <class T> using XB16J = IC<bool, D16J<>::type{}() && sizeof(T)>;
using kB16j = XB16J<int>;
template <class L = decltype([]() -> bool { return __is_same(GT::type, Meta); })> struct D16K { using type = L; };
template <class T> using XB16K = IC<bool, D16K<>::type{}() && sizeof(T)>;
using kB16k = XB16K<int>;

// Clean type facts and redeclared values stay complete. Merely substituting a
// missed enum or class as an identity does not read its layout.
enum CE9 : Pick<__is_same(long, int), char, int>::type {};
using cA10 = XA10<CE9>;
template <class U> using XA10Identity = IC<bool, __is_same(U, U)>;
using cA10Identity = XA10Identity<E9>;
using cA10ClassIdentity = XA10Identity<D6>;
extern const bool ceb;
template <class T> using XA11Clean = IC<bool, ceb && sizeof(T)>;
constexpr bool ceb = __is_same(long, int);
using cA11 = XA11Clean<int>;
struct CSE { static const bool eb; };
template <class T> using XA11SClean = IC<bool, CSE::eb && sizeof(T)>;
const bool CSE::eb = __is_same(long, int);
using cA11s = XA11SClean<int>;
template <class T> struct CX30 { using type = Other; };
template <> struct CX30<TrBC<long>::type> { using type = Meta; };
template <class U> using XA12Clean = typename CX30<U>::type;
using cA12 = XA12Clean<Meta>;
template <class T> constexpr int cv12 = 2;
template <> constexpr int cv12<TrBC<long>::type> = 1;
template <class U> using XA12VClean = IC<int, cv12<U>>;
using cA12v = XA12VClean<Meta>;
template <class T, class = Meta> struct CP13 { using type = Other; };
template <class T> struct CP13<T, TrBC<long>::type> { using type = Meta; };
template <class U> using XA13Clean = typename CP13<U>::type;
using cA13 = XA13Clean<int>;

// These instantiations precede missed specialization declarations. Their
// distinct argument keeps both orderings well-formed.
struct Unrelated {};
template <class T> struct EarlyClass { using type = Other; };
template <class U> using XA12Early = typename EarlyClass<U>::type;
using cA12Early = XA12Early<Unrelated>;
template <> struct EarlyClass<TrB<long>::type> { using type = Meta; };
template <class T> constexpr int early_value = 2;
template <class U> using XA12VEarly = IC<int, early_value<U>>;
using cA12vEarly = XA12VEarly<Unrelated>;
template <> constexpr int early_value<TrB<long>::type> = 1;
template <class T, class U> struct EarlyPartial { using type = Other; };
template <class U> using XA13Early = typename EarlyPartial<U, Unrelated>::type;
using cA13Early = XA13Early<int>;
template <class T> struct EarlyPartial<T, TrB<long>::type> { using type = Meta; };

// A transform or numeric conversion reads the enum's representation
// (WP-5111). The alias chain follows the same trait member and alias
// template path as std::underlying_type_t without including a system header.
enum class E10 : Pick<noexcept(W<long>()), short, long long>::type {};
enum class CE10 : long long {};
template <class U, bool = __is_enum(U)> struct Underlying {};
template <class U> struct Underlying<U, true> { using type = __underlying_type(U); };
template <class U> using UnderlyingT = typename Underlying<U>::type;
template <class U> using A2 = IC<bool, __is_same(__underlying_type(U), char)>;
template <class U> using A12 = UnderlyingT<U>;
template <class U> using A16 = IC<bool, __is_same(__underlying_type(U), short)>;
template <class U> using A17 = IC<unsigned long, sizeof(__underlying_type(U))>;
template <class U> using A8 = IC<int, (int)(U)300>;
template <class U> using A8To = IC<U, static_cast<U>(300)>;
template <class U> using A8From = IC<int, static_cast<int>(U{})>;
using a2 = A2<E9>;
using a12 = A12<E9>;
using a16 = A16<E10>;
using a17 = A17<E9>;
using a8 = A8<E9>;
using a8To = A8To<E9>;
using a8From = A8From<E10>;
using c2 = A2<CE9>;
using c12 = A12<CE9>;
using c16 = A16<CE10>;
using c17 = A17<CE9>;
using c8 = A8<CE9>;
using c8To = A8To<CE9>;
using c8From = A8From<CE10>;

// Signedness transforms read the enum representation. A convertibility
// probe to a fixed arithmetic destination asks only whether the operation
// exists. The concept follows the two checks in std::convertible_to.
template <class U> U &&qDeclval() noexcept;
template <class U> using P1 = IC<bool, __is_same(__make_signed(U), signed char)>;
template <class U> using P1u = IC<unsigned long, sizeof(__make_unsigned(U))>;
template <class U> using Q4 = IC<bool, __is_convertible(U, char)>;
template <class U> concept QConvertible = __is_convertible(U, int) &&
    requires { static_cast<int>(qDeclval<U>()); };
template <class U> using Q2 = IC<bool, QConvertible<U>>;
void qFixed(int);
template <class U> using QFixed = IC<bool, __is_same(decltype(qFixed(qDeclval<U>())), void)>;
using p1 = P1<E9>;
using p1u = P1u<E9>;
using cp1 = P1<CE9>;
using cp1u = P1u<CE9>;
using q4 = Q4<E9>;
using qconvertible = Q2<E9>;
using qfixed = QFixed<E9>;

// An unevaluated use can still need the representation to choose an
// overload or to check whether a list element narrows.
int qRanked(char);
long qRanked(int);
template <class U> using QRanked = IC<bool, __is_same(decltype(qRanked(qDeclval<U>())), int)>;
template <class U> using QPromoted = IC<bool, __is_same(decltype(+qDeclval<U>()), int)>;
struct CharBox { CharBox(char); };
template <class U, class = void> struct FitsChar { static constexpr bool value = false; };
template <class U> struct FitsChar<U, decltype(void(CharBox{qDeclval<U>()}))> {
    static constexpr bool value = true;
};
template <class U> using QNarrow = IC<bool, FitsChar<U>::value>;
enum CleanChar : char {};
using qranked = QRanked<E9>;
using qpromoted = QPromoted<E9>;
using qnarrow = QNarrow<E9>;
using cqranked = QRanked<CE9>;
using cqpromoted = QPromoted<CE9>;
using cqnarrow = QNarrow<CleanChar>;

// A size read can be nested in a representation trait or a rejected
// substitution. A char member leaves padding before the int member.
template <class U> struct EnumStorage { U a; int b; };
template <class U> using R5 = IC<bool, __has_unique_object_representations(EnumStorage<U>)>;
template <class U, class = void> struct EnumBitCastable { static constexpr bool value = false; };
template <class U> struct EnumBitCastable<U, decltype(void(__builtin_bit_cast(U, 0)))> {
    static constexpr bool value = true;
};
template <class U> using R9 = IC<bool, EnumBitCastable<U>::value>;
using enum_r5 = R5<E9>;
using enum_r9 = R9<E9>;
using enum_c5 = R5<CE9>;
using enum_c9 = R9<CE9>;
