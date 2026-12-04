// [except.spec] (WP-4238): in C++11, call checks still use the latest visible
// declaration (and for class-template members, the in-class declaration) even
// when the definition omits `noexcept` and its body sees `!noexcept(p())`.
//@ expect: compile-fail
//@ std: c++11
//@ diag: 42:9 error "target exception specification is not superset of source"
//@ diag: 43:9 error "target exception specification is not superset of source"
//@ diag: 44:9 error "target exception specification is not superset of source"
//@ diag: 46:8 error "target exception specification is not superset of source"

struct A {
  static constexpr bool v = true;
};

void f_ne() noexcept;
void f_th();

template <class T> void b1(void (*p)());
template <class T> void b1(void (*p)() noexcept(T::v)) {
  static_assert(noexcept(p()), "");
}

template <class T> void b3(void (*p)()) {
  static_assert(!noexcept(p()), "");
}
template <class T> void b3(void (*p)() noexcept(T::v));

template <class T> void b5(void (*p)() noexcept(T::v));
template <class T> void b5(void (*p)()) {
  static_assert(!noexcept(p()), "");
}
template <class T> void b5(void (*p)() noexcept(T::v));

template <class T> struct S {
  void m2(void (*p)() noexcept(T::v));
};
template <class T> void S<T>::m2(void (*p)()) {
  static_assert(!noexcept(p()), "");
}

void bad_calls() {
  b1<A>(&f_th);
  b3<A>(&f_th);
  b5<A>(&f_th);
  S<A> s;
  s.m2(&f_th);
}
