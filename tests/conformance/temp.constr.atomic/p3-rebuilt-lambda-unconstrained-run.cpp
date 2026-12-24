// [temp.dep.type]/9: a lambda in the declarator of a generic lambda in a
// template names that lambda's parameter `X`, in its body or its own template
// parameters only. It is still a pattern after `T` is substituted. kiln took
// its body as final and rejected `return X();` (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
template <int N> struct S {
  char c[N];
  using next = S<N + 1>;
};
template <class T> constexpr bool generic = noexcept([]<class X>(X *) noexcept(sizeof([]<class Q>(Q *) { return X(); }((typename X::next *)nullptr)) == 2) { return 0; }((typename T::next *)nullptr));
static_assert(generic<S<1>>);
template <class T> constexpr bool plain = noexcept([]<class X>(X *) noexcept(sizeof([]() { return X(); }()) == 2) { return 0; }((typename T::next *)nullptr));
static_assert(plain<S<1>>);
template <class T> constexpr bool param = noexcept([]<class X>(X *) noexcept(sizeof([]<class Q, int N = sizeof(X)>(Q *) { return S<N>(); }((typename X::next *)nullptr)) == 2) { return 0; }((typename T::next *)nullptr));
static_assert(param<S<1>>);

int main() {
  return generic<S<1>> && plain<S<1>> && param<S<1>> ? 0 : 1;
}
