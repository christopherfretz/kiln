// [except.spec]/6: the implicit call of the destructor of an array temporary's
// elements at the end of the full-expression is potentially-throwing as that
// of a class temporary is. kiln looked at class temporaries only (WP-6319).
//@ expect: compile-ok
//@ std: c++17
// clang-format off
struct Th { int v; Th(int = 0) noexcept : v(0) {} ~Th() noexcept(false) {} };
struct Ok { int v; Ok(int = 0) noexcept : v(0) {} ~Ok() {} };
struct W { Th t[1]; };
typedef Th A1[1];
typedef Ok O1[1];
int g(const Th *) noexcept;
int g(const Ok *) noexcept;
int r(const Th (&)[1]) noexcept;
static_assert(!noexcept(A1{1}) && noexcept(O1{1}));
void f(int k) {
  static_assert(!noexcept((Th[1]){1}));
  static_assert(!noexcept((const Th[1]){1}));
  static_assert(!noexcept((Th[]){1, 2}));
  static_assert(!noexcept((Th[1][1]){{1}}));
  static_assert(!noexcept((W[1]){{1}}));
  static_assert(!noexcept(A1{1}));
  static_assert(!noexcept((void)A1{1}));
  static_assert(!noexcept(g((Th[1]){1})));
  static_assert(!noexcept(g(A1{1})));
  static_assert(!noexcept(r({1})));
  static_assert(!noexcept(((Th[1]){1})[0].v));
  static_assert(!noexcept(k ? A1{1} : A1{2}));
  static_assert(noexcept((Ok[1]){1}));
  static_assert(noexcept(O1{1}));
  static_assert(noexcept(g((Ok[1]){1})));
  static_assert(noexcept(((Ok[1]){1})[0].v));
  static_assert(noexcept((int[1]){1}));
  auto literal = []() noexcept(noexcept((Th[1]){1})) {};
  auto list = []() noexcept(noexcept(A1{1})) {};
  auto fine = []() noexcept(noexcept((Ok[1]){1})) {};
  static_assert(!noexcept(literal()) && !noexcept(list()) && noexcept(fine()));
}
template <class T, bool B> void t() {
  typedef T U[1];
  static_assert(noexcept((T[1]){1}) == B);
  static_assert(noexcept(U{1}) == B);
  static_assert(noexcept(g((T[1]){1})) == B);
  static_assert(noexcept(((T[1]){1})[0].v) == B);
  static_assert(!noexcept((Th[1]){1}));
  auto l = []() noexcept(noexcept((T[1]){1})) {};
  static_assert(noexcept(l()) == B);
}
template void t<Th, false>();
template void t<Ok, true>();
// The first walk over an operand resolves the elements' destructor: here an
// implicit one of a specialization, whose exception specification nothing
// else has asked for.
template <class T> struct Implicit { T t; Implicit() noexcept; };
typedef Implicit<Ok> Implicits[1];
template <class> void unresolved() {
  static_assert(noexcept(Implicits{}));
  static_assert(noexcept((Implicit<Ok>[1]){}));
}
template void unresolved<int>();
