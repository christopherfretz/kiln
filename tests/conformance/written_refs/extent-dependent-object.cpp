// Extent accounting (WP-5026 r2, amended H4/X2): an initializer that is not
// value-dependent proves the value only when the initialized object's type is
// not dependent either. A variable template specialization or static data
// member of a dependent class type gets its value from the class's default
// member initializers, the selected constructor or (polymorphic) overriders,
// and a conversion to a dependent type can select a conversion function
// template. Each charges every key kind that reads it (`unaccounted=1`):
// Alias, DefaultArg, BaseClause, Satisfaction, PartialMatch and NttpType.
// Controls of a dependent type whose parts are proved stay complete.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-dependent-object.refs

template <class T, T v> struct IC { static constexpr T value = v; };
template <class T> T &&declval() noexcept;
void probe(int) noexcept;
void probe(long);
template <class T> struct Inner {
  template <class U = T> Inner() noexcept(noexcept(probe(declval<U>())));
};
template <class T> struct W { Inner<T> m; };
template <bool B, class T = void> struct EI {};
template <class T> struct EI<true, T> { using type = T; };

// 1. Default member initializer of an aggregate.
template <class T> struct Dm { bool b = noexcept(W<T>()); };
template <class T> constexpr Dm<T> dm{};
template <class T> using A = IC<bool, dm<T>.b>;
template <class T, bool V = dm<T>.b> struct D : IC<bool, V> {};
template <class T> struct Bc : IC<bool, dm<T>.b> {};
template <class T> concept C = dm<T>.b;
template <class T, class = void> struct P : IC<int, 0> {};
template <class T> struct P<T, typename EI<dm<T>.b>::type> : IC<int, 1> {};
template <class T, decltype(IC<bool, dm<T>.b>{}) X = {}> struct N {
  static constexpr bool value = decltype(X)::value;
};

// 2. Constructor initializer.
template <class T> struct Ct {
  bool b;
  constexpr Ct() : b(noexcept(W<T>())) {}
};
template <class T> constexpr Ct<T> ct{};
template <class T> using ACt = IC<bool, ct<T>.b>;
template <class T> concept CCt = ct<T>.b;

// 3. Static data member of a dependent class type.
template <class T> struct H { static constexpr Ct<T> m{}; };
template <class T> using AH = IC<bool, H<T>::m.b>;
template <class T, bool V = H<T>::m.b> struct DH : IC<bool, V> {};

// 4. Virtual call on a templated polymorphic object.
struct B {
  constexpr virtual bool f() const { return false; }
};
template <class T> struct Dv : B {
  constexpr bool f() const override { return noexcept(W<T>()); }
};
template <class T> constexpr Dv<T> o{};
template <class T> using AV = IC<bool, static_cast<const B &>(o<T>).f()>;
template <class T, bool V = static_cast<const B &>(o<T>).f()> struct DV : IC<bool, V> {};

// 5. Siblings: a nested aggregate member, a non-aggregate with a private
// default member initializer, a conversion function template.
template <class T> struct Agg { Dm<T> d; int k = 0; };
template <class T> constexpr Agg<T> ag{};
template <class T> using AG = IC<bool, ag<T>.d.b>;
template <class T> struct Priv {
  constexpr bool get() const { return b; }

private:
  bool b = noexcept(W<T>());
};
template <class T> constexpr Priv<T> pv{};
template <class T> using AP = IC<bool, pv<T>.get()>;
struct Any {
  template <class U> constexpr operator U() const { return U(noexcept(W<U>())); }
};
template <class T> constexpr T cv = Any{};
template <class T> using AC = IC<bool, cv<T> == T(1)>;

// 6. Controls: dependent object types whose parts are proved. `AHP` and
// `DHP` charge (conservative, WP-5058 r6): `HP<T>::m` is of dependent type
// and its initializer calls `PC<T>`'s constexpr constructor, a member of a
// class template specialization whose body no complete key accounts for.
template <class T> struct Pure { bool b = true; T t{}; };
template <class T> constexpr Pure<T> pu{};
template <class T> using APure = IC<bool, pu<T>.b>;
template <class T> struct PC {
  bool b;
  constexpr PC() : b(sizeof(int) == 4) {}
};
template <class T> struct HP { static constexpr PC<T> m{}; };
template <class T> using AHP = IC<bool, HP<T>::m.b>;
template <class T, bool V = HP<T>::m.b> struct DHP : IC<bool, V> {};
template <class T> concept CPure = pu<T>.b;
template <class T> constexpr T tv{};
template <class T> using ATv = IC<T, tv<T>>;

static_assert(A<int>::value && !A<long>::value);
static_assert(D<int>::value && !D<long>::value);
static_assert(Bc<int>::value && !Bc<long>::value);
static_assert(C<int> && !C<long>);
static_assert(P<int>::value == 1 && P<long>::value == 0);
static_assert(N<int>::value && !N<long>::value);
static_assert(ACt<int>::value && !ACt<long>::value && CCt<int> && !CCt<long>);
static_assert(AH<int>::value && !AH<long>::value && DH<int>::value && !DH<long>::value);
static_assert(AV<int>::value && !AV<long>::value && DV<int>::value && !DV<long>::value);
static_assert(AG<int>::value && !AG<long>::value);
static_assert(AP<int>::value && !AP<long>::value);
static_assert(AC<int>::value && !AC<long>::value);
static_assert(APure<int>::value && APure<long>::value);
static_assert(AHP<int>::value && DHP<int>::value && CPure<int> && CPure<long>);
static_assert(ATv<int>::value == 0);
