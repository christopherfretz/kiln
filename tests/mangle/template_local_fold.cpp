// Mangling differential: references to non-dependent function parameters in
// `sizeof`, `noexcept`, and `decltype` inside function template signatures
// fold as in clang 19/22 (`ExprDeps::LOCAL`, not `ExprDeps::INSTANTIATION`;
// spec/abi.md §8.15, WP-4734):
// - `A<sizeof(n)>` -> `ILm4E` (not `IXszfp_E`)
// - `decltype(t + sizeof(n))` -> `plfp0_Lm4E` (not `plfp0_szfp_`)
// - `A<noexcept(h(n))>` -> `ILm0E` (not `IXnxclL_Z1hiEfp_EE`)
// - `decltype(n + 1)` -> `i` (not `DTplfp_Li1EE`)
// demangles: A<4ul> f_sizeof<int>(int, int)
// demangles: decltype(fp0 + 4ul) f_decltype_sizeof<int>(int, int)
// demangles: A<0ul> f_noexcept<int>(int, int)
// demangles: A<1ul> f_noexcept_true<int>(int, int)
// demangles: decltype(fp0 + noexcept (h(int)(fp))) f_decltype_noexcept<int>(int, int)
// demangles: int f_decltype_local<int>(int, int)
// demangles: decltype(fp0 + 4ul) S::m_decltype_sizeof<int>(int, int)
template <unsigned long N> struct A {};
int h(int);
int hn(int) noexcept;

template <class T> auto f_sizeof(int n, T) -> A<sizeof(n)> { return {}; }
template <class T> auto f_decltype_sizeof(int n, T t) -> decltype(t + sizeof(n)) { return t; }
template <class T> auto f_noexcept(int n, T) -> A<noexcept(h(n))> { return {}; }
template <class T> auto f_noexcept_true(int n, T) -> A<noexcept(hn(n))> { return {}; }
template <class T> auto f_decltype_noexcept(int n, T t) -> decltype(t + noexcept(h(n))) {
  return t;
}
template <class T> auto f_decltype_local(int n, T) -> decltype(n + 1) { return n; }

struct S {
  template <class T> auto m_decltype_sizeof(int n, T t) -> decltype(t + sizeof(n)) { return t; }
};

void use() {
  f_sizeof(1, 2);
  f_decltype_sizeof(1, 2);
  f_noexcept(1, 2);
  f_noexcept_true(1, 2);
  f_decltype_noexcept(1, 2);
  f_decltype_local(1, 2);
  S s;
  s.m_decltype_sizeof(1, 2);
}
