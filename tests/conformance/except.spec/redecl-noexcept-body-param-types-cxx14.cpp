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

template <class T> void d1(T, void (*p)()) {
  static_assert(sizeof(T) && noexcept(p()), "");
}
template <class T> void d1(T, void (*p)() noexcept(T::v));

template <class T> void d2(T, void (*p)() noexcept(T::v)) {
  static_assert(sizeof(T) && !noexcept(p()), "");
}
template <class T> void d2(T, void (*p)());

template <class T> T ret_dep(void (*p)()) {
  static_assert(sizeof(T) && noexcept(p()), "");
  return T{};
}
template <class T> T ret_dep(void (*p)() noexcept(T::v));

template <class U> struct M {
  void m(U, void (*p)() noexcept(U::v));
  void n(U, void (*p)());
};
template <class U> void M<U>::m(U, void (*p)()) {
  static_assert(sizeof(U) && noexcept(p()), "");
}
template <class U> void M<U>::n(U, void (*p)() noexcept(U::v)) {
  static_assert(sizeof(U) && !noexcept(p()), "");
}

template <class U> struct N {
  template <class T> void m(U, void (*p)());
  template <class T> void m2(U, void (*p)() noexcept(T::v));
};
template <class U>
template <class T>
void N<U>::m(U, void (*p)() noexcept(T::v)) {
  static_assert(sizeof(T) && !noexcept(p()), "");
}
template <class U>
template <class T>
void N<U>::m2(U, void (*p)()) {
  static_assert(sizeof(T) && noexcept(p()), "");
}

template <class T> void cst_a(void (*const p)() noexcept(T::v)) {
  static_assert(noexcept(p()), "");
}
template <class T> void cst_a(void (*p)());

template <class T> void cst_b(void (*const p)()) {
  static_assert(!noexcept(p()), "");
}
template <class T> void cst_b(void (*p)() noexcept(T::v));

template <class T> void cst_c(void (*p)() noexcept(T::v)) {
  static_assert(noexcept(p()), "");
}
template <class T> void cst_c(void (*const p)());

template <class T> void cst_d(void (*p)());
template <class T> void cst_d(void (*const p)() noexcept(T::v)) {
  static_assert(noexcept(p()), "");
}

void use_all() {
  b1<A>(&f_ne);
  b2<A>(&f_th);
  b3<A>(&f_ne);
  b4<A>(&f_th);
  b5<A>(&f_ne);
  b5b<A>(&f_th);
  cst_a<A>(&f_th);
  cst_b<A>(&f_ne);
  cst_c<A>(&f_th);
  cst_d<A>(&f_ne);
  S<A> s;
  s.m1(&f_th);
  s.m2(&f_ne);
  s.mt<int>(&f_ne);
  b3<A>(&f_ne);
  b4<A>(&f_th);
  s.m1(&f_th);
  s.m2(&f_ne);
  d1<A>(A{}, &f_ne);
  d2<A>(A{}, &f_th);
  (void)ret_dep<A>(&f_ne);
  M<A> m;
  m.m(A{}, &f_ne);
  m.n(A{}, &f_th);
  N<A> n;
  n.m<A>(A{}, &f_th);
  n.m2<A>(A{}, &f_ne);
}
