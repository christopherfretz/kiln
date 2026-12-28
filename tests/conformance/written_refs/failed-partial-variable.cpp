// The arguments of a partial specialization in front of the one that fails
// were substituted ([temp.deduct]/7, spec/ast.md §18.14.15, "What was
// reached"), for a variable template as for a class template: the key has
// a certificate. In a declarator written inside out the class `Arr<...>` is
// written in front of the parameter that fails and is not substituted before
// it: that key has none.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-variable.refs

template <class...> using Void = void;
template <class T, int N> struct Arr {};
template <class T> using Missing = typename T::missing;

struct X {
  int i;
#ifdef PROOF
  using missing = int;
#endif
};

template <class T, class = void> struct C { static constexpr bool v = false; };
template <class T> struct C<T, Void<typename T::missing>> { static constexpr bool v = true; };

template <class T, class = void> constexpr bool V = false;
template <class T> constexpr bool V<T, Void<typename T::missing>> = true;

template <class T, class = void> constexpr bool Call = false;
template <class T> constexpr bool Call<T, Void<decltype(pick(T{}))>> = true;
#ifdef PROOF
int pick(X);
#endif

template <class T, class = void> constexpr bool Alias = false;
template <class T> constexpr bool Alias<T, Void<Missing<T>>> = true;

template <class T, class> constexpr bool Inside = false;
template <class T>
constexpr bool Inside<T, int (Arr<T, sizeof(T)>::*)(typename T::missing)> = true;

#ifdef PROOF
constexpr bool given = true;
#else
constexpr bool given = false;
#endif
static_assert(C<X>::v == given);
static_assert(V<X> == given);
static_assert(Call<X> == given);
static_assert(Alias<X> == given);
static_assert(Inside<X, int (Arr<X, sizeof(X)>::*)(int)> == given);
