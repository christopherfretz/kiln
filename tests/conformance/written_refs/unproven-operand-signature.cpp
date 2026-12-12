// A call in a key's region deduces a function template whose return or
// parameter type evaluates a noexcept operand, a sizeof of a class
// template specialization or a trait outside the pure list. A
// succeeding deduction commits no key of its own, so the caller's key
// charges (WP-5018 F2), in every key kind, and through a nested
// deduction in the callee's signature. sizeof of a fixed-layout type and
// a pure trait stay complete. [temp.deduct.general]/5,
// [expr.unary.noexcept], [expr.sizeof], [meta.rel].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: unproven-operand-signature.refs

template <class T, T v> struct IC { static constexpr T value = v; };
template <class T> T &&declval() noexcept;
void probe(int) noexcept;
void probe(long);
template <class T> struct Inner {
  template <class U = T> Inner() noexcept(noexcept(probe(declval<U>())));
};
template <class T> struct W { Inner<T> m; };
struct Base {};
template <class T> struct Box : T {};
struct Yes : Base {};
struct No {};

// Return types.
template <class T> IC<bool, noexcept(W<T>())> rn(T);
template <class T> auto rs(T) -> IC<unsigned, sizeof(W<T>)>;
template <class T> IC<bool, __is_base_of(Base, Box<T>)> rt(T);
template <class T, bool V = decltype(rn(T{}))::value> struct RN : IC<bool, V> {};
template <class T, unsigned V = decltype(rs(T{}))::value> struct RS : IC<unsigned, V> {};
template <class T, bool V = decltype(rt(T{}))::value> struct RT : IC<bool, V> {};
static_assert(RN<int>::value && !RN<long>::value);
static_assert(RS<int>::value == 1 && RS<long>::value == 1);
static_assert(RT<Yes>::value && !RT<No>::value);

// Parameter types.
template <class T> IC<bool, true> pn(T, IC<bool, noexcept(W<T>())> * = nullptr);
template <class T> IC<bool, true> ps(T, IC<unsigned, sizeof(W<T>)> * = nullptr);
template <class T> IC<bool, true> pt(T, IC<bool, __is_base_of(Base, Box<T>)> * = nullptr);
template <class T, bool V = decltype(pn(T{}))::value> struct PN : IC<bool, V> {};
template <class T, bool V = decltype(ps(T{}))::value> struct PS : IC<bool, V> {};
template <class T, bool V = decltype(pt(T{}))::value> struct PT : IC<bool, V> {};
static_assert(PN<int>::value && PN<long>::value);
static_assert(PS<int>::value && PS<long>::value);
static_assert(PT<Yes>::value && PT<No>::value);

// A nested deduction in the callee's signature.
template <class T> auto nest(T t) -> decltype(rn(t));
template <class T, bool V = decltype(nest(T{}))::value> struct NE : IC<bool, V> {};
static_assert(NE<int>::value && !NE<long>::value);

// Other key kinds (a base clause reaches the DefaultArg key of RN).
template <class T> using A = IC<bool, decltype(rn(T{}))::value>;
template <class T, IC<bool, decltype(rn(T{}))::value> V = {}> struct N {
  static constexpr bool value = V.value;
};
template <bool> struct En {};
template <> struct En<true> { using type = void; };
template <class T, class = void> struct P : IC<bool, false> {};
template <class T> struct P<T, typename En<decltype(rn(T{}))::value>::type> : IC<bool, true> {};
template <class T> concept C = decltype(rn(T{}))::value;
template <class T> struct Derived : RN<T> {};
static_assert(A<int>::value && !A<long>::value);
static_assert(N<int>::value && !N<long>::value);
static_assert(P<int>::value && !P<long>::value);
static_assert(C<int> && !C<long>);
static_assert(Derived<int>::value && !Derived<long>::value);

// Controls: a fixed-layout sizeof and a pure trait in the signature.
template <class T> IC<unsigned, sizeof(T)> cs(T);
template <class T> IC<bool, __is_same(T, int)> ct(T);
template <class T, unsigned V = decltype(cs(T{}))::value> struct CS : IC<unsigned, V> {};
template <class T, bool V = decltype(ct(T{}))::value> struct CT : IC<bool, V> {};
static_assert(CS<int>::value == 4 && CS<char>::value == 1);
static_assert(CT<int>::value && !CT<char>::value);
