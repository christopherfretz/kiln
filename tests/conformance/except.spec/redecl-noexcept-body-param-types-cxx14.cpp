// [except.spec] (WP-4238): C++14 companion to
// `redecl-noexcept-body-param-types-cxx11.cpp` (b1-b5, s2).
//@ expect: compile-ok
//@ std: c++14

struct A {
  static constexpr bool v = true;
};

void f_ne() noexcept;
void f_th();

template <class T> void b1(void (*p)());
template <class T> void b1(void (*p)() noexcept(T::v)) {
  static_assert(noexcept(p()), "");
  void (*q)() noexcept = p;
  (void)q;
}

template <class T> void b2(void (*p)() noexcept(T::v));
template <class T> void b2(void (*p)()) {
  static_assert(!noexcept(p()), "");
}

template <class T> void b3(void (*p)()) {
  static_assert(!noexcept(p()), "");
}
template <class T> void b3(void (*p)() noexcept(T::v));

template <class T> void b4(void (*p)() noexcept(T::v)) {
  static_assert(noexcept(p()), "");
  void (*q)() noexcept = p;
  (void)q;
}
template <class T> void b4(void (*p)());

template <class T> void b5(void (*p)() noexcept(T::v));
template <class T> void b5(void (*p)()) {
  static_assert(!noexcept(p()), "");
}
template <class T> void b5(void (*p)() noexcept(T::v));

template <class T> void b5b(void (*p)());
template <class T> void b5b(void (*p)() noexcept(T::v)) {
  static_assert(noexcept(p()), "");
  void (*q)() noexcept = p;
  (void)q;
}
template <class T> void b5b(void (*p)());

template <class T> struct S {
  void m1(void (*p)());
  void m2(void (*p)() noexcept(T::v));
  template <class U> void mt(void (*p)());
};
template <class T> void S<T>::m1(void (*p)() noexcept(T::v)) {
  static_assert(noexcept(p()), "");
  void (*q)() noexcept = p;
  (void)q;
}
template <class T> void S<T>::m2(void (*p)()) {
  static_assert(!noexcept(p()), "");
}
template <class T>
template <class U>
void S<T>::mt(void (*p)() noexcept(T::v)) {
  static_assert(noexcept(p()), "");
  void (*q)() noexcept = p;
  (void)q;
}

void use_all() {
  b1<A>(&f_ne);
  b2<A>(&f_th);
  b3<A>(&f_ne);
  b4<A>(&f_th);
  b5<A>(&f_ne);
  b5b<A>(&f_th);
  S<A> s;
  s.m1(&f_th);
  s.m2(&f_ne);
  s.mt<int>(&f_ne);
  b3<A>(&f_ne);
  b4<A>(&f_th);
  s.m1(&f_th);
  s.m2(&f_ne);
}
