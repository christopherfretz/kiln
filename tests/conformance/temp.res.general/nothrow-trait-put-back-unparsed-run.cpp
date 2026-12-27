// nothrow-trait-put-back-run.cpp where the held error is a default member
// initializer that is needed before the end of its enclosing class
// ([class.mem.general]/8), where it is parsed: it is there for every later
// use. clang and g++ diagnose the error at the template's definition
// (WP-5832).
//@ std: c++20
//@ expect: run
//@ strict-diags
//@ stdout: 1 7
//@ stdout: 1 1
//@ stdout: 1 1
//@ skip(clang): clang diagnoses the error at the template's definition
//@ skip(gcc): so does g++
extern "C" int printf(const char *, ...);
template <class U> struct Init { int j = noexcept(U()) ? 7 : 8; };
template <class U> struct Spec { Spec() noexcept(noexcept(U())) {} };
struct InInitializer {
  struct I { int k = 1; };
  struct Z { Init<I> p; };
  template <class T> static constexpr bool v = __is_nothrow_constructible(Z);
};
struct InSpecification {
  struct I { int k = 1; };
  struct Z { Spec<I> p; };
  template <class T> static constexpr bool v = __is_nothrow_constructible(Z);
};
int main() {
  printf("%d %d\n", InInitializer::I().k, InInitializer::Z().p.j);
  printf("%d %d\n", InSpecification::I().k, noexcept(InSpecification::Z()));
  printf("%d %d\n", InInitializer::v<int>, InSpecification::v<int>);
  return InInitializer::I().k + InSpecification::I().k - 2;
}
