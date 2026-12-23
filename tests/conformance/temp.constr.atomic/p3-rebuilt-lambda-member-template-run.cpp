// [temp.constr.atomic]/3: a lambda in the declarator of a member template is
// rebuilt with the class's arguments first; its constraint names the member
// template's own parameter `U`, and is checked when `U` is known. kiln
// checked it, and that of the closure's conversion function, too early
// (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 22 ignores the false constraint of `plain`, clang 19 calls it a non-constant expression, both reject both uses of `generic`
template <class T> struct S {
  template <class U> static auto plain(U u, int) -> decltype([]() requires(sizeof(U) == 1) { return U(); }()) { return u; }
  template <class U> static int plain(U, long) { return 5; }
  template <class U> static auto generic(U u, int) -> decltype([](auto) requires(sizeof(U) == sizeof(T)) { return U(); }(0)) { return u; }
  template <class U> static int generic(U, long) { return 5; }
};
int main() {
  if (S<int>::plain('a', 0) != 97)
    return 1;
  if (S<int>::plain(3, 0) != 5)
    return 2;
  if (S<int>::generic('a', 0) != 5)
    return 3;
  if (S<int>::generic(3, 0) != 3)
    return 4;
  return 0;
}
