// _Atomic(X) has X's layout: `alignof(_Atomic(S<T>))` reads the layout
// of the class template specialization `S<T>`, which no written proof
// covers, so each key kind charges (WP-5018 F1). The values themselves
// are not asserted.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: unproven-operand-atomic.refs

template <class T, T v> struct IC { static constexpr T value = v; };
template <class T> struct S { T a[4]; };
template <class T> struct Id { using type = T; };
template <bool> struct En {};
template <> struct En<true> { using type = void; };
template <class T, unsigned Z = alignof(_Atomic(S<T>))> struct D : IC<unsigned, Z> {};
template <class T> using A = IC<unsigned, sizeof(_Atomic(S<T>) &)>;
template <class T, IC<unsigned, alignof(_Atomic(S<T>))> V = {}> struct N {
  static constexpr unsigned value = V.value;
};
template <class T, class = void> struct P : IC<bool, false> {};
template <class T> struct P<T, typename En<(alignof(_Atomic(S<T>)) > 0)>::type> : IC<bool, true> {};
template <class T> concept C = alignof(_Atomic(S<T>)) > 0;
template <class T> struct Derived : D<T> {};
static_assert(D<int>::value > 0 && D<char>::value > 0);
static_assert(A<int>::value > 0 && A<char>::value > 0);
static_assert(N<int>::value > 0 && N<char>::value > 0);
static_assert(P<int>::value && P<char>::value);
static_assert(C<int> && C<char>);
static_assert(Derived<int>::value > 0);

// Control: an atomic builtin has a fixed layout.
template <class T, unsigned Z = sizeof(_Atomic(typename Id<T>::type))> struct K : IC<unsigned, Z> {};
static_assert(K<int>::value == 4);
