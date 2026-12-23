// [expr.const]/2, /3: whether a const integral local is usable in constant
// expressions is decided at its declaration. `flag` is declared there but
// defined only by the instantiation of `Inj<T>` on the next line, so `v`
// stays not constant in every later use of the same function, as in clang
// 19 and 22.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 31:17 error "static assertion expression is not an integral constant expression"
//@ diag: 31:17 note "initializer of 'v' is not a constant expression"
//@ diag: 29:13 note "declared here"
//@ diag: 37:14 error "non-type template argument is not a constant expression"
//@ diag: 37:14 note "initializer of 'v' is not a constant expression"
//@ diag: 35:13 note "declared here"
//@ diag: 43:8 error "case value is not a constant expression"
//@ diag: 43:8 note "initializer of 'v' is not a constant expression"
//@ diag: 40:13 note "declared here"
//@ diag: 51:17 error "constexpr variable 'w' must be initialized by a constant expression"
//@ diag: 51:21 note "initializer of 'v' is not a constant expression"
//@ diag: 49:13 note "declared here"
//@ diag: 57:24 error "variable 'v' cannot be implicitly captured in a lambda with no capture-default specified"
//@ diag: 55:13 note "'v' declared here"
//@ diag: 64:22 error "reference to local variable 'v' declared in enclosing function 'in_local_class'"
//@ diag: 61:13 note "'v' declared here"
//@ diag: 71:10 error "non-constant-expression cannot be narrowed from type 'int' to 'char' in initializer list"
template <int N> struct Tag { friend constexpr int flag(Tag); };
template <int N> struct Inj { friend constexpr int flag(Tag<N>) { return 30; } };
template <int N> struct Use { static constexpr int n = N; };
int in_static_assert() {
  const int v = flag(Tag<1>{});
  Inj<1> inj;
  static_assert(v == 30);
  return v;
}
int in_template_argument() {
  const int v = flag(Tag<2>{});
  Inj<2> inj;
  return Use<v>::n;
}
int in_case(int n) {
  const int v = flag(Tag<3>{});
  Inj<3> inj;
  switch (n) {
  case v:
    return 1;
  }
  return 0;
}
int in_constexpr() {
  const int v = flag(Tag<4>{});
  Inj<4> inj;
  constexpr int w = v;
  return w;
}
int not_captured() {
  const int v = flag(Tag<5>{});
  Inj<5> inj;
  auto l = [] { return v; };
  return l();
}
int in_local_class() {
  const int v = flag(Tag<6>{});
  Inj<6> inj;
  struct L {
    int m() { return v; }
  };
  return L().m();
}
char in_narrowing() {
  const int v = flag(Tag<7>{});
  Inj<7> inj;
  char c{v};
  return c;
}
int ok() {
  Inj<8> inj;
  const int v = flag(Tag<8>{});
  static_assert(v == 30);
  char c{v};
  return Use<v>::n + [] { return v; }() + c;
}
