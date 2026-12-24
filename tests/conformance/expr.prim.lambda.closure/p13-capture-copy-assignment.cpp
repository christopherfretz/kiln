// [expr.prim.lambda.closure]/13: a closure type with a lambda-capture has
// a deleted copy assignment operator, also when a capture's class has a
// non-trivial copy assignment operator, so that the closure's is declared
// as soon as the closure type is complete (WP-5832); no move assignment
// operator is declared, so moving into one is ill-formed too. The copy and
// move constructors stay.
//@ std: c++14..
//@ expect: compile-ok
//@ strict-diags
struct N { // non-trivial, not deleted
  N() noexcept;
  N(const N &) noexcept;
  N(N &&) noexcept;
  N &operator=(const N &) noexcept;
  N &operator=(N &&) noexcept;
};
struct C { // no move members
  C();
  C(const C &);
  C &operator=(const C &);
};
struct R { // two copy assignment operators
  R &operator=(const R &);
  R &operator=(R &);
};
extern N n;
extern C c;
extern R r;

template <class L> struct Closure {
  struct Member { L l; };
  struct Base : L { Base(const L &l) : L(l) {} };
  struct To { operator L() const; };
  struct ToConst { operator const L &() const; };
  static constexpr bool copy = __is_assignable(L &, const L &) || __is_assignable(L &, L &);
  static constexpr bool move = __is_assignable(L &, L) || __is_assignable(L &, L &&);
  static constexpr bool conversion = __is_assignable(L &, To) || __is_assignable(L &, ToConst);
  static constexpr bool member = __is_assignable(Member &, const Member &) || __is_assignable(Member &, Member);
  static constexpr bool base = __is_assignable(Base &, const Base &) || __is_assignable(Base &, Base);
  static constexpr bool nothrow = __is_nothrow_assignable(L &, const L &) || __is_trivially_assignable(L &, const L &);
  static constexpr bool any = copy || move || conversion || member || base || nothrow;
  static constexpr bool constructible = __is_constructible(L, const L &) && __is_constructible(L, L) &&
                                        __is_constructible(Member, const Member &) && __is_constructible(Base, Base);
};

auto init = [n = n] {};
auto init_mutable = [n = n]() mutable {};
auto init_no_move = [c = c] {};
auto init_two = [i = 0, r = r] {};
auto generic = [n = n](auto) {};
static_assert(!Closure<decltype(init)>::any && Closure<decltype(init)>::constructible, "");
static_assert(!Closure<decltype(init_mutable)>::any && Closure<decltype(init_mutable)>::constructible, "");
static_assert(!Closure<decltype(init_no_move)>::any && Closure<decltype(init_no_move)>::constructible, "");
static_assert(!Closure<decltype(init_two)>::any, "");
static_assert(!Closure<decltype(generic)>::any && Closure<decltype(generic)>::constructible, "");
static_assert(__is_nothrow_constructible(decltype(init), const decltype(init) &), "");
static_assert(!__is_nothrow_constructible(decltype(init_no_move), const decltype(init_no_move) &), "");

template <class T> struct InTemplate {
  using L = decltype(init);
  static constexpr bool copy = __is_assignable(L &, const L &);
  static constexpr bool nothrow = __is_nothrow_assignable(L &, const L &);
};
static_assert(!InTemplate<int>::copy && !InTemplate<int>::nothrow, "");

void function(N a, C b, int i) {
  auto by_copy = [a] {};
  auto by_default = [=] { (void)&a; };
  auto by_reference = [&a] {};
  auto by_default_reference = [&] { (void)&a; };
  auto two = [i, b] {};
  auto simple = [i] {};
  auto simple_reference = [&i] {};
  static_assert(!Closure<decltype(by_copy)>::any && Closure<decltype(by_copy)>::constructible, "");
  static_assert(!Closure<decltype(by_default)>::any && Closure<decltype(by_default)>::constructible, "");
  static_assert(!Closure<decltype(by_reference)>::any && Closure<decltype(by_reference)>::constructible, "");
  static_assert(!Closure<decltype(by_default_reference)>::any, "");
  static_assert(!Closure<decltype(two)>::any && Closure<decltype(two)>::constructible, "");
  static_assert(!Closure<decltype(simple)>::any && Closure<decltype(simple)>::constructible, "");
  static_assert(!Closure<decltype(simple_reference)>::any && Closure<decltype(simple_reference)>::constructible, "");
}
template <class T> void function_template(T a) {
  auto l = [a] {};
  auto m = [b = a, a] {};
  static_assert(!Closure<decltype(l)>::any && Closure<decltype(l)>::constructible, "");
  static_assert(!Closure<decltype(m)>::any && Closure<decltype(m)>::constructible, "");
}
template void function_template(N);
template void function_template(int);
template <class... T> void pack(T... a) {
  auto l = [a...] {};
  // An empty expansion leaves no capture.
  static_assert(Closure<decltype(l)>::copy == (sizeof...(T) == 0 && __cplusplus >= 202002L), "");
}
template void pack(N, C);
template void pack();

// Without a lambda-capture: assignable from C++20 on only.
auto none = [] {};
constexpr bool cxx20 = __cplusplus >= 202002L;
static_assert(Closure<decltype(none)>::copy == cxx20 && Closure<decltype(none)>::move == cxx20, "");
static_assert(Closure<decltype(none)>::member == cxx20 && Closure<decltype(none)>::base == cxx20, "");
