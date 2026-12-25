// A compound assignment with a braced list on the right: the list is no
// operand of argument-dependent lookup, and the row still holds what its
// resolution found, for member and non-member operators, plain and
// instantiated (WP-5763, spec/ast.md §18.13.11). No row is incomplete.
//@ std: c++23
//@ args: -fkiln-written-ref-keys
//@ written-refs: call-candidates-braced.refs
namespace n {
struct I {
  I(int, int);
  I(int (*)(int));
};
struct A {
  int v;
  // Member and non-member candidates for `+=`, the member selected.
  A &operator+=(I);
  A &operator=(I);
  int operator[](I);
  int operator[](I, A);
  int operator[](A, I);
  int operator()(I, I);
  int operator()(I, A);
};
A &operator+=(A &, long);
A &operator+=(A &, A *);
// Non-member candidates only.
A &operator-=(A &, I);
A &operator-=(A &, long);
A operator-(A, I);
A operator-(A);
struct D : A {};
} // namespace n
namespace m {
struct J {
  J();
  J(int, int);
};
struct B {};
B &operator+=(B &, J);
B &operator-=(B &, J);
B &operator-=(B &, B *);
} // namespace m
int f(int);
int f(long);

void plain(n::A a, n::D d) {
  a += {1, 2};
  d += {1, 2};
  a -= {1, 2};
  d -= {1, 2};
  (a -= {1, 2}) -= {3, 4};
  // Not braced, and lists where no non-member is looked up.
  a -= f;
  a - f;
  -a;
  a = {1, 2};
  a[{1, 2}];
  a[{1, 2}, a];
  a[a, {1, 2}];
  a({1, 2}, {3, 4});
  a({1, 2}, a);
}

// Uses at one place: each row has the lookup of its own left operand, the
// list left out: n's functions, then m's.
#define TWO(op, x, y, ...) (x op __VA_ARGS__, y op __VA_ARGS__)
void one_place(n::A a, m::B b) {
  TWO(-=, a, b, {1, 2});
  TWO(-=, b, b, {});
  b += {};
}
template <class T, class U> void inst_one_place(T a, U b) {
  TWO(-=, a, b, {1, 2});
}
template void inst_one_place(n::A, m::B);
template void inst_one_place(m::B, n::A);

template <class T, class U> void inst(T a, U d) {
  a += {1, 2};
  d += {1, 2};
  a -= {1, 2};
  d -= {1, 2};
  (a -= {1, 2}) -= {3, 4};
  a -= f;
}
template void inst(n::A, n::D);

// Operands that depend on nothing, a pack in the list, a constraint.
template <class T> void fixed(T) {
  n::A a{};
  a += {1, 2};
  a -= {1, 2};
}
template void fixed(int);
template <class... T> void packs(n::A a, T... t) {
  a -= {t...};
  ((a += {t, t}), ...);
}
template void packs(n::A, int, int);
template <class T>
concept Assigns = requires(T t) {
  t += {1, 2};
  t -= {1, 2};
};
static_assert(Assigns<n::A>);
