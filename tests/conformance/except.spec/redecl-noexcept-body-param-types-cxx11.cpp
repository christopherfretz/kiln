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

// d1/d2/ret_dep: dependent function types (before C++17, a non-exc-sugar
// dependent parameter or return type makes the function type dependent); clang
// keeps the latest visible declaration's parameter types inside the body.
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

// M<U>::m, M<U>::n: class-template members taking a U parameter (dependent
// function type) keep the in-class declaration's parameter types in the body.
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

// N<U>::m<T>: member function template taking a U parameter (dependent
// function type) keeps the in-class declaration's parameter types in the body.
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

// cst_a..cst_d: top-level `const` on a parameter whose `noexcept` differs
// between definition and redeclaration still gets the definition's type inside
// the instantiated body (WP-4238 r5).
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
  // Second calls after body instantiation still follow the signature decl.
  b3<A>(&f_ne);
  b4<A>(&f_th);
  s.m1(&f_th);
  s.m2(&f_ne);
  // Dependent function types keep the latest / in-class decl in the body.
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
