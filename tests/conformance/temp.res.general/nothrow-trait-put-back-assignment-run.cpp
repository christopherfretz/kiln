// The defaulted assignment operator an initializer needs, with an exception
// specification of its own, is defined while the trait is evaluated, and the
// error is met inside that definition. The definition is put back whole: the
// next use defines the operator again, with the operators of its members and
// bases (WP-5832).
//@ std: c++20
//@ expect: run
//@ skip(clang): clang gives the error at the template's definition, where no diagnostic is required
//@ stdout: 1100001 1100001 2200002 1100002
//@ stdout: 101001 101001 202002 101002
extern "C" int printf(const char *, ...);
int n;
struct X {
  X() {}
  X &operator=(const X &) { n += 1000000; return *this; }
  X &operator=(X &&) { n += 1000; return *this; }
};
// Implicit, not trivial, and used by one class each: only the definition put
// back names their assignment operators.
template <class U, int I> struct W { X x; };
template <class U> struct V {
  V &operator=(const V &) noexcept(sizeof(U) == 4) { n += 100000; return *this; }
  V &operator=(V &&) noexcept(sizeof(U) == 4) { n += 100000; return *this; }
};
struct Count {
  Count &operator=(const Count &) noexcept { n += 1; return *this; }
};

template <class U> struct Member {
  V<U> v;
  W<U, 0> w;
  Count c;
  Member &operator=(const Member &) noexcept = default;
  Member &operator=(Member &&) noexcept = default;
};
template <class U> struct Base : V<U>, W<U, 1>, Count {
  Base &operator=(const Base &) noexcept = default;
  Base &operator=(Base &&) noexcept = default;
};
template <class U> struct Array {
  V<U> v[2];
  W<U, 2> w[2];
  Count c[2];
  Array &operator=(const Array &) noexcept = default;
  Array &operator=(Array &&) noexcept = default;
};
template <class U> struct Inner {
  V<U> v;
  W<U, 3> w;
  Count c;
  Inner &operator=(const Inner &) noexcept = default;
  Inner &operator=(Inner &&) noexcept = default;
};
template <class U> struct Nested {
  Inner<U> i;
  Count c;
  Nested &operator=(const Nested &) noexcept = default;
  Nested &operator=(Nested &&) noexcept = default;
};

template <class T> T &object() { static T t; return t; }
template <class T> struct Copy { int k = (object<T>() = object<T>(), 1); };
template <class T> struct Move { int k = (object<T>() = static_cast<T &&>(object<T>()), 1); };

struct Later;
template <template <class> class A, class T> struct Holder { A<T> a; };
template <class T> int f() {
  return __is_nothrow_constructible(Holder<Copy, Member<Later>>) +
         __is_nothrow_constructible(Holder<Copy, Base<Later>>) +
         __is_nothrow_constructible(Holder<Copy, Array<Later>>) +
         __is_nothrow_constructible(Holder<Copy, Nested<Later>>) +
         __is_nothrow_constructible(Holder<Move, Member<Later>>) +
         __is_nothrow_constructible(Holder<Move, Base<Later>>) +
         __is_nothrow_constructible(Holder<Move, Array<Later>>) +
         __is_nothrow_constructible(Holder<Move, Nested<Later>>);
}
struct Later { int i; };

template <class T> int copy() {
  T a, b;
  n = 0;
  a = b;
  return n;
}
template <class T> int move() {
  T a, b;
  n = 0;
  a = static_cast<T &&>(b);
  return n;
}

int main() {
  printf("%d %d %d %d\n", copy<Member<Later>>(), copy<Base<Later>>(), copy<Array<Later>>(),
         copy<Nested<Later>>());
  printf("%d %d %d %d\n", move<Member<Later>>(), move<Base<Later>>(), move<Array<Later>>(),
         move<Nested<Later>>());
}
