// sizeof / alignof of a reference read the referenced type
// ([expr.sizeof]/2, [expr.alignof]/3): `sizeof(S<T> &)` is the layout of
// the class template specialization `S<T>`, which no written proof
// covers, so each key kind charges (WP-5018 F1). A variable template
// `size_v<T> = sizeof(T)` read with `T = S<int> &` charges the same way
// (F3). `sizeof(int &)` and `sizeof(T &)` with `T = int` stay complete.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: unproven-operand-reference.refs

template <class T, T v> struct IC { static constexpr T value = v; };
template <class T> struct S { T a[4]; };
template <class T> struct Id { using type = T; };
template <bool> struct En {};
template <> struct En<true> { using type = void; };
template <class T, unsigned Z = sizeof(S<T> &)> struct D : IC<unsigned, Z> {};
template <class T> using A = IC<unsigned, alignof(S<T> &&)>;
template <class T, IC<unsigned, sizeof(S<T> &)> V = {}> struct N {
  static constexpr unsigned value = V.value;
};
template <class T, class = void> struct P : IC<bool, false> {};
template <class T> struct P<T, typename En<sizeof(S<T> &) == 16>::type> : IC<bool, true> {};
template <class T> concept C = sizeof(S<T> &) == 16;
template <class T> struct Derived : D<T> {};
static_assert(D<int>::value == 16 && D<char>::value == 4);
static_assert(A<int>::value == 4 && A<char>::value == 1);
static_assert(N<int>::value == 16 && N<char>::value == 4);
static_assert(P<int>::value && !P<char>::value);
static_assert(C<int> && !C<char>);
static_assert(Derived<int>::value == 16);

template <class T> constexpr unsigned size_v = sizeof(T);
template <class T, unsigned Z = size_v<T>> struct V : IC<unsigned, Z> {};
static_assert(V<S<int> &>::value == 16 && V<S<char> &>::value == 4);

// Controls: the referenced type has a fixed layout.
template <class T, unsigned Z = sizeof(typename Id<T>::type &)> struct K : IC<unsigned, Z> {};
template <class T> using KA = IC<unsigned, alignof(typename Id<T>::type &&)>;
static_assert(K<int>::value == 4 && KA<int>::value == 4);
static_assert(V<int &>::value == 4);
