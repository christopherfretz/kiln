// [temp.over.link]/5, [temp.alias]/2: conversion-function-ids with dependent
// or alias-template target types keep canonical `DeclNameView::Conversion`
// keys so function template redeclarations and out-of-line member template
// definitions with different template parameter names match (WP-4704).
//@ expect: run
//@ std: c++20
template<class...> using void_t = void;
template<class T> using ptr = T*;

struct S {
  operator void*() const { return nullptr; }
  template<class U> operator U*() const { return nullptr; }
};
struct H { using conv = int; };

template<class T> auto f(S s, T) -> decltype(s.operator typename T::conv*());
template<class X> auto f(S s, X) -> decltype(s.operator typename X::conv*()) { return nullptr; }

template<class T> auto fa(S s, T) -> decltype(s.operator ptr<T>());
template<class X> auto fa(S s, X) -> decltype(s.operator ptr<X>()) { return nullptr; }

template<class T> auto fv(S s, T) -> decltype(s.operator void_t<typename T::conv>*());
template<class X> auto fv(S s, X) -> decltype(s.operator void_t<typename X::conv>*()) {
  return s.operator void_t<typename X::conv>*();
}

template<class T> auto fp() -> decltype(&S::operator ptr<T>);
template<class X> auto fp() -> decltype(&S::operator ptr<X>) { return &S::operator ptr<X>; }

template<class T> struct W {
  template<class U> auto m(S s, U) -> decltype(s.operator typename U::conv*());
  template<class U> auto ma(S s, U) -> decltype(s.operator ptr<U>());
};
template<class T> template<class U>
auto W<T>::m(S s, U) -> decltype(s.operator typename U::conv*()) { return nullptr; }
template<class T> template<class U>
auto W<T>::ma(S s, U) -> decltype(s.operator ptr<U>()) { return nullptr; }

int main() {
  int* r = f(S{}, H{});
  int* ra = fa(S{}, 0);
  void* rv = fv(S{}, H{});
  auto pmf = fp<int>();
  W<int> w;
  int* p = w.m(S{}, H{});
  int* pa = w.ma(S{}, 0);
  return r == nullptr && ra == nullptr && rv == nullptr && (S{}.*pmf)() == nullptr &&
                 p == nullptr && pa == nullptr
             ? 0
             : 1;
}
