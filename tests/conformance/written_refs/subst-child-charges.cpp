// A charged child key placed at `subst:` under a parent key passes its charge
// to the parent through a delegation edge (spec/ast.md §18.14.11, §18.14.12),
// on the parent's success and on its failure: a consumer following the
// parent's delegations reaches the charged child. The dump prints a
// delegation to a key whose account is not zero. Section 1: a concept-id
// child (`sat:`) under an alias, a default, a partial match, a concept and a
// nested concept, each with a clean twin that reads only the form
// of a type. Section 2: a partial match's alias child and an alias's default
// child, on the match's failure and success. Section 3: an accepted partial
// specialization selected while an alias template is substituted (no row of
// the alias reads the selection's account): the alias delegates to the
// accepted `PartialMatch` key, also inside another alias and a function
// template's return type; clean twins select a fully keyed partial.
// Section 4: reads that cannot reach the selection (`__is_same`, a pointer)
// stay complete; a discarded read over-reports. Section 5: a child charged
// one level down (its own account is zero, a concept-id it delegates to is
// charged) still passes the charge up: a partial match selected by an alias
// cold, already selected (warm) and read inside an expression. Section 6:
// the attempts of a successful deduction, placed at the call's row in an
// alias; a memoized deduction. Section 7: charges one level down (rule K,
// spec/ast.md §18.14.11): a deduction nested in another, a class template
// specialization's member, a second alias making a memoized call.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-child-charges.refs

template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC { static constexpr T value = V; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> struct TrC { using type = typename Pick<__is_same(T, long), Meta, Other>::type; };
template <bool B, class T> struct EI {};
template <class T> struct EI<true, T> { using type = T; };

// 1. A concept-id child. `D6`'s base reads a missed class; `D6C`'s does not.
struct D6 : Pick<noexcept(W<long>()), Meta, Other>::type {};
struct D6C : Pick<__is_same(long, long), Meta, Other>::type {};
template <class U> struct Wrap { using type = D6; };
template <class U> struct WrapC { using type = D6C; };
template <class U> concept Cw = __is_base_of(Meta, typename U::type); template <class U> concept CwC = __is_class(typename U::type);
template <class T> using K2 = IC<int, Cw<Wrap<T>> ? 1 : 2>;
template <class T> using K2C = IC<int, CwC<WrapC<T>> ? 1 : 2>;
using k2 = K2<int>;
using k2c = K2C<int>;
template <class T, int V = Cw<Wrap<T>> ? 1 : 2> struct DS { static constexpr int value = V; };
template <class T, int V = CwC<WrapC<T>> ? 1 : 2> struct DSC { static constexpr int value = V; };
static_assert(DS<int>::value + DSC<int>::value > 0);
template <class T, class = void> struct PS { static constexpr int value = 2; };
template <class T> struct PS<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T, class = void> struct PSC { static constexpr int value = 2; };
template <class T> struct PSC<T, typename EI<CwC<WrapC<T>>, void>::type> {
  static constexpr int value = 1;
};
static_assert(PS<int>::value + PSC<int>::value > 0);
template <class T> concept SS = Cw<Wrap<T>> || __is_same(T, void);
template <class T> concept SSC = CwC<WrapC<T>> || __is_same(T, void);
template <class T> concept NS = SS<T> && true;
template <class T> concept NSC = SSC<T> && true;
static_assert((NS<int> ? 1 : 2) + (NSC<int> ? 1 : 2) > 0);

// 2. A partial match's alias child (`FV` reads a static member's value) and
// an alias's default child (`FL` reads `SN`'s default), the match failing.
template <class T> struct SV { static constexpr int value = __is_same(typename TrB<T>::type, Meta) ? 1 : 2; };
template <class T> using FV = typename EI<SV<T>::value == 1, void>::type;
template <class T, class = void> struct HV { static constexpr int value = 0; };
template <class T> struct HV<T, FV<T>> { static constexpr int value = 1; };
static_assert(HV<long>::value >= 0);
template <class T, int V = (__is_same(typename TrB<T>::type, Meta) ? 1 : 2)> struct SN {
  static constexpr int value = V;
};
template <class T> using FL = typename EI<SN<T>::value == 1, void>::type;
template <class T, class = void> struct HF { static constexpr int value = 0; };
template <class T> struct HF<T, FL<T>> { static constexpr int value = 1; };
static_assert(HF<long>::value >= 0);
// The same, the match succeeding (`SV<long>::value` is 2 here).
template <class T> using FV2 = typename EI<SV<T>::value == 2, void>::type;
template <class T, class = void> struct HV2 { static constexpr int value = 0; };
template <class T> struct HV2<T, FV2<T>> { static constexpr int value = 1; };
static_assert(HV2<long>::value >= 0);

// 3. An accepted partial specialization under an alias. `HA`'s partial
// reads `SV`'s value (a miss); `HAC`'s reads a fully keyed class.
template <class T, class = void> struct HA { static constexpr int value = 2; };
template <class T> struct HA<T, typename EI<SV<T>::value == 2, void>::type> {
  static constexpr int value = 1;
};
template <class T, class = void> struct HAC { static constexpr int value = 2; };
template <class T> struct HAC<T, typename EI<__is_same(typename TrC<T>::type, Meta), void>::type> {
  static constexpr int value = 1;
};
template <class T> using AA = IC<int, HA<T>::value>;
template <class T> using AAC = IC<int, HAC<T>::value>;
template <class T> using AA2 = AA<T>;
template <class T> using AAC2 = AAC<T>;
template <class T> using AE = typename EI<HA<T>::value == 1, IC<int, 1>>::type;
template <class T> using AEC = typename EI<HAC<T>::value == 1, IC<int, 1>>::type;
template <class T> AE<T> fe(T);
IC<int, 2> fe(...);
template <class T> AEC<T> fec(T);
IC<int, 2> fec(...);
static_assert(AA<long>::value + AAC<long>::value + AA2<long>::value + AAC2<long>::value > 0);
static_assert(decltype(fe(0L))::value + decltype(fec(0L))::value > 0);

// 4. Reads that cannot reach the selection stay complete; a discarded read
// keeps its edge (over-reporting is allowed).
template <class T, class = void> struct HB { static constexpr int value = 2; };
template <class T> struct HB<T, typename EI<SV<T>::value == 2, void>::type> {
  static constexpr int value = 1;
};
template <class T> using AS = IC<int, __is_same(HB<T>, int) ? 2 : 1>;
template <class T> using AP = IC<int, sizeof(HB<T> *) == sizeof(void *) ? 1 : 2>;
template <class T> using AD = IC<int, ((void)HB<T>::value, 1)>;
static_assert(AS<long>::value == 1 && AP<long>::value == 1 && AD<long>::value == 1);

// 5. A partial match whose miss is in the concept-id it delegates to.
// `PS<int>` and `PSC<int>` were selected in section 1.
template <class T, class = void> struct PX { static constexpr int value = 2; };
template <class T> struct PX<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T, class = void> struct PXC { static constexpr int value = 2; };
template <class T> struct PXC<T, typename EI<CwC<WrapC<T>>, void>::type> {
  static constexpr int value = 1;
};
template <class T, class = void> struct PY { static constexpr int value = 2; };
template <class T> struct PY<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T, class = void> struct PYC { static constexpr int value = 2; };
template <class T> struct PYC<T, typename EI<CwC<WrapC<T>>, void>::type> {
  static constexpr int value = 1;
};
template <class T> using AP2 = IC<int, PX<T>::value>;
template <class T> using AP2C = IC<int, PXC<T>::value>;
template <class T> using AW2 = IC<int, PS<T>::value>;
template <class T> using AW2C = IC<int, PSC<T>::value>;
template <class T> using AZ2 = IC<int, PY<T>::value + 0>;
template <class T> using AZ2C = IC<int, PYC<T>::value + 0>;
static_assert(AP2<int>::value + AP2C<int>::value + AW2<int>::value + AW2C<int>::value > 0);
static_assert(AZ2<int>::value + AZ2C<int>::value > 0);

// 6. A successful deduction commits no key: the attempts its signature
// substitution makes are placed at the call's row in the enclosing alias,
// which delegates to the charged ones. `fs` is the SFINAE form (with the
// `int` value its deduction fails). `AH` calls `fh` after it was deduced for
// the same arguments: the memoized deduction does not place its attempts
// again; rule K charges the alias through the deduction's own reads.
template <class T, class = void> struct PF { static constexpr int value = 2; };
template <class T> struct PF<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T, class = void> struct PFC { static constexpr int value = 2; };
template <class T> struct PFC<T, typename EI<CwC<WrapC<T>>, void>::type> {
  static constexpr int value = 1;
};
template <class T> IC<int, PF<T>::value> fd(T);
template <class T> IC<int, PFC<T>::value> fdc(T);
template <class T> using AF = IC<int, decltype(fd(T()))::value + 0>;
template <class T> using AFC = IC<int, decltype(fdc(T()))::value + 0>;
template <class T, class = void> struct PG { static constexpr int value = 2; };
template <class T> struct PG<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T, class = void> struct PGC { static constexpr int value = 2; };
template <class T> struct PGC<T, typename EI<CwC<WrapC<T>>, void>::type> {
  static constexpr int value = 1;
};
template <class T> typename EI<PG<T>::value == 1, IC<int, 1>>::type fs(T);
IC<int, 2> fs(...);
template <class T> typename EI<PGC<T>::value == 1, IC<int, 1>>::type fsc(T);
IC<int, 2> fsc(...);
template <class T> using AG = IC<int, decltype(fs(T()))::value + 0>;
template <class T> using AGC = IC<int, decltype(fsc(T()))::value + 0>;
template <class T, class = void> struct PH { static constexpr int value = 2; };
template <class T> struct PH<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T> IC<int, PH<T>::value> fh(T);
static_assert(decltype(fh(0))::value > 0);
template <class T> using AH = IC<int, decltype(fh(T()))::value + 0>;
static_assert(AF<int>::value + AFC<int>::value + AG<int>::value + AGC<int>::value > 0);
static_assert(AH<int>::value > 0);

// 7. A charge one level down that no delegation reaches, held by rule K.
// `AJ` and `AK` call a function whose successful deduction calls `fj` (in
// its return type) or `fk` (in a default template argument): the nested
// deduction commits no key and places its attempts at a row of the outer
// one, which commits no key either. `CN`, `DO` and `HP` make that call in
// a concept, a default argument and a partial specialization's pattern.
// `AL` and `AL2` read a class template specialization's member, whose
// declaration's attempts are placed in the specialization (an entity
// home). `AM2` makes the call `AM` made, whose deduction is memoized.
template <class T, class = void> struct PJ { static constexpr int value = 2; };
template <class T> struct PJ<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T> IC<int, PJ<T>::value> fj(T);
template <class T> auto gj(T t) -> decltype(fj(t));
template <class T> using AJ = IC<int, decltype(gj(T()))::value + 0>;
template <class T, class = void> struct PK { static constexpr int value = 2; };
template <class T> struct PK<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T> IC<int, PK<T>::value> fk(T);
template <class T, class R = decltype(fk(T()))> R gk(T);
template <class T> using AK = IC<int, decltype(gk(T()))::value + 0>;
template <class T, class = void> struct PN { static constexpr int value = 2; };
template <class T> struct PN<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T> IC<int, PN<T>::value> fn(T);
template <class T> auto gn(T t) -> decltype(fn(t));
template <class T> concept CN = decltype(gn(T()))::value == 1;
template <class T, class = void> struct PO { static constexpr int value = 2; };
template <class T> struct PO<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T> IC<int, PO<T>::value> fo(T);
template <class T> auto go(T t) -> decltype(fo(t));
template <class T, int V = decltype(go(T()))::value> struct DO { static constexpr int value = V; };
template <class T, class = void> struct PQ { static constexpr int value = 2; };
template <class T> struct PQ<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T> IC<int, PQ<T>::value> fq(T);
template <class T> auto gq(T t) -> decltype(fq(t));
template <class T, class = void> struct HP { static constexpr int value = 2; };
template <class T> struct HP<T, typename EI<decltype(gq(T()))::value == 1, void>::type> {
  static constexpr int value = 1;
};
template <class T, class = void> struct PL { static constexpr int value = 2; };
template <class T> struct PL<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T> struct Box { static auto get() -> IC<int, PL<T>::value>; };
template <class T> using AL = IC<int, decltype(Box<T>::get())::value + 0>;
template <class T, class = void> struct PB { static constexpr int value = 2; };
template <class T> struct PB<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T> IC<int, PB<T>::value> fb(T);
template <class T> struct Box2 { static auto get() -> decltype(fb(T())); };
template <class T> using AL2 = IC<int, decltype(Box2<T>::get())::value + 0>;
template <class T, class = void> struct PM { static constexpr int value = 2; };
template <class T> struct PM<T, typename EI<Cw<Wrap<T>>, void>::type> { static constexpr int value = 1; };
template <class T> IC<int, PM<T>::value> fm(T);
template <class T> using AM = IC<int, decltype(fm(T()))::value + 0>;
template <class T> using AM2 = IC<int, decltype(fm(T()))::value + 0>;
static_assert(AJ<int>::value + AK<int>::value + (CN<int> ? 1 : 2) + DO<int>::value > 0);
static_assert(HP<int>::value + AL<int>::value + AL2<int>::value > 0);
static_assert(AM<int>::value + AM2<int>::value > 0);
