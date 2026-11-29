// [dcl.type.class.deduct], [temp.over.link]: dependent CTAD placeholders of
// different class or alias templates have distinct canonical types, so
// `decltype(A(t))` vs `decltype(K(t))`, `decltype(A{t})` vs `decltype(K{t})`,
// `decltype(new A(t))` vs `decltype(new K(t))`, and `decltype(A(t))` vs
// `decltype(Al(t))` declare distinct function template overloads, while
// redeclarations naming the same template match (including across a class
// template redeclaration). Verified against clang++-19, clang++-22, g++, g++-16.
//@ expect: run
//@ std: c++20
//@ stdout: 10 20 11 21 12 22 13 23 14 24

#include <cstdio>

template <class T> struct A;
template <class T> auto fwd(T t) -> decltype(A(t));
template <class T> auto fwd_new(T t) -> decltype(new A(t));

template <class T> struct A {
  T v;
  A(T x) : v(x) {}
};
template <class T> struct K {
  T v;
  K(T x) : v(x + 10) {}
};
template <class T> using Al = A<T>;

// Distinct overloads: functional cast.
template <class T> auto f_cast(T t) -> decltype(A(t)) { return A(t); }
template <class T> auto f_cast(T t) -> decltype(K(t)) { return K(t); }

// Distinct overloads: list cast.
template <class T> auto f_list(T t) -> decltype(A{t}) { return A{t}; }
template <class T> auto f_list(T t) -> decltype(K{t}) { return K{t}; }

// Distinct overloads: new-expression with CTAD.
template <class T> auto f_new(T t) -> decltype(new A(t)) { return new A(t); }
template <class T> auto f_new(T t) -> decltype(new K(t)) { return new K(t); }

// Distinct overloads: class template vs alias template.
template <class T> auto f_alias(T t) -> decltype(A(t)) { return A(t); }
template <class T> auto f_alias(T t) -> decltype(Al(t)) { return Al(t); }

// Matching redeclarations across class template redeclaration.
template <class T> auto fwd(T t) -> decltype(A(t)) { return A(t); }
template <class T> auto fwd_new(T t) -> decltype(new A(t)) { return new A(t); }

// Redeclared function template with `auto` return and dependent CTAD locals.
template <class T> auto f_auto(T t);
template <class T> auto f_auto(T t) {
  A x(t);
  K y(t);
  return x.v + y.v;
}

int main() {
  A<int> (*p1)(int) = &f_cast<int>;
  K<int> (*p2)(int) = &f_cast<int>;
  A<int> (*p3)(int) = &f_list<int>;
  K<int> (*p4)(int) = &f_list<int>;
  A<int> *(*p5)(int) = &f_new<int>;
  K<int> *(*p6)(int) = &f_new<int>;
  // Both overloads of f_alias return A<int>; disambiguate via a helper check
  // that both declarations coexisted without redefinition error.
  A<int> *n1 = p5(12);
  K<int> *n2 = p6(12);
  A<int> *n3 = fwd_new(14);
  int sum = f_auto(7); // 7 + (7 + 10) = 24
  std::printf("%d %d %d %d %d %d %d %d %d %d\n",
              p1(10).v, p2(10).v,
              p3(11).v, p4(11).v,
              n1->v, n2->v,
              fwd(13).v, f_auto(6) + 1,
              n3->v, sum);
  delete n1;
  delete n2;
  delete n3;
}
