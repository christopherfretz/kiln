// [except.spec] (WP-4238): in C++11, when a function template or class-template
// member function has redeclarations whose parameter exception specifications
// differ, the instantiated body sees the definition's substituted parameter
// types (`noexcept(p())` and `void(*q)() noexcept = p;`), while signature,
// mangling, and call checks use the latest visible declaration (b1-b5, s2).
//@ expect: compile-ok
//@ std: c++11

struct A {
  static constexpr bool v = true;
};

void f_ne() noexcept;
void f_th();

// b1: decl without noexcept, then def with noexcept
template <class T> void b1(void (*p)());
template <class T> void b1(void (*p)() noexcept(T::v)) {
  static_assert(noexcept(p()), "");
  void (*q)() noexcept = p;
  (void)q;
}

// b2: decl with noexcept, then def without noexcept
template <class T> void b2(void (*p)() noexcept(T::v));
template <class T> void b2(void (*p)()) {
  static_assert(!noexcept(p()), "");
}

// b3: def without noexcept, then redecl with noexcept
template <class T> void b3(void (*p)()) {
  static_assert(!noexcept(p()), "");
}
template <class T> void b3(void (*p)() noexcept(T::v));

// b4: def with noexcept, then redecl without noexcept
template <class T> void b4(void (*p)() noexcept(T::v)) {
  static_assert(noexcept(p()), "");
  void (*q)() noexcept = p;
  (void)q;
}
template <class T> void b4(void (*p)());

// b5: 3 declarations (noexcept, def without, noexcept)
template <class T> void b5(void (*p)() noexcept(T::v));
template <class T> void b5(void (*p)()) {
  static_assert(!noexcept(p()), "");
}
template <class T> void b5(void (*p)() noexcept(T::v));

// b5b: 3 declarations (without, def with noexcept, without)
template <class T> void b5b(void (*p)());
template <class T> void b5b(void (*p)() noexcept(T::v)) {
  static_assert(noexcept(p()), "");
  void (*q)() noexcept = p;
  (void)q;
}
template <class T> void b5b(void (*p)());

// s2: class template member functions with differing out-of-line definitions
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
  // Second calls after body instantiation still follow the signature decl.
  b3<A>(&f_ne);
  b4<A>(&f_th);
  s.m1(&f_th);
  s.m2(&f_ne);
}
