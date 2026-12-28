// The dump of `sizeof`, `alignof` and a type trait over an
// instantiation-dependent type as an alias argument at clang compat 19
// (spec/ast.md §18.14, WP-5845). `sizeof` and `alignof` are the first use of
// their `Et<true, ..>`, which must have an `alias:` key that is placed where
// the pattern names the alias; `Et<true, int>` after it reads the same entry.
// The trait comes after an ordinary `Et<true, long>`: the keys are the same.
// Reduced from
// temp.dep.constexpr/sizeof-type-operand-instantiation-dependent.cpp.
//@ std: c++20
//@ requires: clang<22
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-inst-dependent-value-sizeof-compat19.refs
template <class U, class...> using first_t = U;
template <bool, class T> struct E {};
template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
struct A { int x; };
struct Bn {};

template <class T, Et<sizeof(first_t<int, decltype(T::x)>) == sizeof(int), int> = 0> constexpr int g(T) { return 1; }
template <class T> constexpr int g(...) { return 2; }
static_assert(g<Bn>(Bn{}) == 2);
static_assert(g<A>(A{}) == 1);
Et<true, int> after;

template <class T, Et<alignof(first_t<int, decltype(T::x)>) != 0, char> = 0> constexpr int h(T) { return 1; }
template <class T> constexpr int h(...) { return 2; }
static_assert(h<Bn>(Bn{}) == 2);
static_assert(h<A>(A{}) == 1);

Et<true, long> before;
template <class T, Et<__is_same(first_t<int, decltype(T::x)>, int), long> = 0> constexpr int t(T) { return 1; }
template <class T> constexpr int t(...) { return 2; }
static_assert(t<Bn>(Bn{}) == 2);
static_assert(t<A>(A{}) == 1);
