// The closure types of an initializer or a noexcept-specifier that is put
// back (nothrow-trait-put-back-run.cpp) are numbered again when it is
// instantiated again: their mangled names do not depend on the trait,
// which another translation unit need not have. The names are clang's for
// the same program without the trait (WP-5832).
//@ std: c++20
//@ expect: run
//@ args: %{test_dir}/Inputs/nothrow-trait-put-back-names-other.cpp
//@ stdout: 1 2 3 4 5
//@ skip(clang): clang diagnoses the error at the template's definition
//@ skip(gcc): g++ names the data member in the closure's mangled name
template <class L> int use(L, int i) { static int id; return id = i; }
template <class L> constexpr bool yes(L) noexcept { return true; }

struct Later;
template <class U> struct Init {
  int j = use([](char) {}, 1);
  int k = use([] {}, 2) + sizeof(U);
  int m = use([] {}, 3);
};
template <class U> struct Spec {
  Spec() noexcept(yes([] {}) && sizeof(U) == 4) { use([] {}, 4); }
  Spec(int) noexcept(sizeof(U) == 4 && yes([](long) {})) { use([](long) {}, 5); }
};
struct Base : Spec<Later> { using Spec<Later>::Spec; };
struct Z { Init<Later> i; };
#ifndef NO_TRAIT
template <class T> int f() {
  return __is_nothrow_constructible(Z) + __is_nothrow_constructible(Base) + __is_nothrow_constructible(Base, int);
}
#endif
struct Later { int i; };
void print();
int main() {
  Z z;
  Spec<Later> a, b(1);
  print();
}
