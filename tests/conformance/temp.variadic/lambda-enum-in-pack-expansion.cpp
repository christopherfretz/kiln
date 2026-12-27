// [temp.variadic]/8, [basic.scope.block]: each element of the expansion of a
// pack that a lambda's body names has an enumeration of its own. Before
// WP-5944 the elements shared one, and for a while a value that names the
// pack made "no member named 'X'". The sizes are 1 + 4 and 1 + 8 + 4.
//@ std: c++23
//@ expect: compile-ok
template <int... Is> constexpr int value() {
  return ([] { enum { X = Is }; return (int)X; }() + ... + 0);
}
static_assert(value<3>() == 3 && value<3, 4, 9>() == 16);
template <int... Is> constexpr int named() {
  return ([] { enum M { X = Is, P = sizeof(M *) }; M m = X; return (int)m; }() + ... + 0);
}
static_assert(named<3>() == 3 && named<3, 4, 9>() == 16);
template <class... Ts> constexpr int size_of() {
  return ([] { enum { X = sizeof(Ts) }; return (int)X; }() + ... + 0);
}
static_assert(size_of<int, int>() == 8 && size_of<char, int>() == 5);
template <class... Ts> constexpr int fixed() {
  return ([] { enum M : Ts { X = 1 }; return (int)sizeof(M); }() + ... + 0);
}
static_assert(fixed<char, int>() == 5);
template <class... Ts> constexpr int fixed_named() {
  return ([] { enum M : Ts { X = 1, Y = sizeof(M) }; return (int)Y; }() + ... + 0);
}
static_assert(fixed_named<char, long long, int>() == 13);
template <int... Is> constexpr int scoped() {
  return ([] { enum class M { X = Is }; { enum class M { X = 50 }; } return (int)M::X; }() + ... + 0);
}
static_assert(scoped<3, 4>() == 7);
template <int... Is> constexpr int array() {
  int a[] = {[] { enum { X = Is }; return (int)X; }()...};
  int n = 0;
  for (int i : a) n = n * 10 + i;
  return n;
}
static_assert(array<3, 4, 9>() == 349);
template <int... Is> constexpr int redeclared() {
  return ([] { enum M : int { X = Is }; enum M : int; return (int)sizeof(M) + 1; }() + ... + 0);
}
static_assert(redeclared<3, 4>() == 10);
