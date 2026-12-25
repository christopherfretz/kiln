// [dcl.enum]/6: after its closing brace an instantiated enumeration without a
// fixed underlying type is complete, also in what the class template or
// function template instantiates later: a member function's body, a default
// member initializer, a default argument, a lambda's body and a generic
// lambda. In operator notation an operand of the still incomplete type is
// accepted, as in clang. WP-5944.
//@ std: c++20
//@ expect: run
//@ skip(gcc): refuses the operand of an operator too
extern "C" int printf(const char *, ...);
enum O { OA, OB };
template <class M> struct Box { M m; constexpr Box(M x) : m(x) {} };
template <class M> constexpr M twice(M x) { M y = x; y = x; return y; }

template <class T> struct A {
  enum M { X = 1, Y = requires(M &r) { r = r; } ? 7 : 2, Z = sizeof(M *) };
  M field = X;
  M copy = twice(field);
  static constexpr M set(M a = X, M b = Y) { a = b; return a; }
  constexpr int use(M m) {
    field = m;
    M n = m;
    int a[9] = {};
    a[m] = 5;
    int *p = a + m;
    auto l = [n](M k) -> M { M j = k; j = n; return j; };
    auto g = [](auto k) { decltype(k) j = k; j = static_cast<M>(j); return j; };
    M e = g(l(m));
    return *p + (Box<M>(e).m == m) * 10 + !m * 100 + static_cast<O>(m) * 1000;
  }
};
static_assert(A<int>::Y == 2 && A<int>::set() == A<int>::Y);
static_assert(A<int>{}.use(A<int>::X) == 1015 && A<int>{}.copy == 1);

template <class T> constexpr int block() {
  enum M { X = 1, Y = requires(M &r) { r = r; } ? 7 : 2 };
  M m = X;
  auto l = [](M k) -> M { M j = k; j = Y; return j; };
  struct Late { M v = Y; constexpr M get() const { M w = v; w = v; return w; } };
  m = l(m);
  return m * 10 + Late{}.get() + !m * 100;
}
static_assert(block<int>() == 22);

template <class M> struct Op {
  friend constexpr int operator<<(const Op &, M) { return 1; }
  constexpr int operator()(M) const { return 1; }
};
template <class T> struct Notation {
  enum M {
    Shift = requires(M &r, Op<M> &o) { o << r; } ? 7 : 2,
    Call = requires(M &r, Op<M> &o) { o(r); } ? 7 : 2,
    Named = requires(M &r, Op<M> &o) { o.operator()(r); } ? 7 : 2
  };
};
static_assert(Notation<int>::Shift == 7 && Notation<int>::Call == 7);
static_assert(Notation<int>::Named == 2);

int main() {
  A<long> a;
  using M = A<long>::M;
  M gone = M::X;
  gone.~M();
  a.field = reinterpret_cast<M>(gone);
  volatile int one = 1;
  int r = a.use(A<long>::M(one)) + block<long>();
  printf("%d\n", r);
  return r != 1037;
}
