// nothrow-trait-held-error.cpp: what a held error was met in is put back,
// so an entity over a type that is completed later has its right value
// ([temp.inst]/16, [class.mem.general]/11), whichever comes first: the
// template that holds the trait, the first use of the class, or the
// template's instantiation. clang rejects the trait at the template's
// definition (WP-5832).
//@ std: c++20
//@ expect: run
//@ strict-diags
//@ skip(clang): clang diagnoses the error at the template's definition
extern "C" int printf(const char *, ...);
int failures;
void check(const char *name, const char *order, int line, int got, int want) {
  if (got != want) {
    printf("%s, %s, line %d: %d, not %d\n", name, order, line, got, want);
    ++failures;
  }
}
template <bool B> struct bool_ { static constexpr bool value = B; };
template <class U> struct Q { Q() noexcept(sizeof(U) == 4) {} };

#define CHECK(ORDER, VALUE, WANT) check(__func__, ORDER, __LINE__, VALUE, WANT)
#define TRAIT template <class T> int f() { return __is_nothrow_constructible(Z); }
// `Z` has a `P<Later>`; VALUE reads what the trait's failed computation met.
#define PROGRAM(NAME, WANT, VALUE, ...)                                        \
  namespace NAME##_trait_use_instance {                                        \
  struct Later;                                                                \
  __VA_ARGS__                                                                  \
  struct Z { P<Later> p; };                                                    \
  TRAIT                                                                        \
  struct Later { int i; };                                                     \
  int first() { return VALUE; }                                                \
  int trait() { return f<int>(); }                                             \
  int second() { return VALUE; }                                               \
  }                                                                            \
  namespace NAME##_trait_instance_use {                                        \
  struct Later;                                                                \
  __VA_ARGS__                                                                  \
  struct Z { P<Later> p; };                                                    \
  TRAIT                                                                        \
  struct Later { int i; };                                                     \
  template int f<int>();                                                       \
  int first() { return VALUE; }                                                \
  int trait() { return f<int>(); }                                             \
  int second() { return VALUE; }                                               \
  }                                                                            \
  namespace NAME##_use_trait_instance {                                        \
  struct Later;                                                                \
  __VA_ARGS__                                                                  \
  struct Z { P<Later> p; };                                                    \
  struct Later { int i; };                                                     \
  int first() { return VALUE; }                                                \
  TRAIT                                                                        \
  int trait() { return f<int>(); }                                             \
  int second() { return VALUE; }                                               \
  }                                                                            \
  void NAME() {                                                                \
    CHECK("trait, use, instance", NAME##_trait_use_instance::first(), WANT);   \
    CHECK("trait, use, instance", NAME##_trait_use_instance::trait(), 1);      \
    CHECK("trait, use, instance", NAME##_trait_use_instance::second(), WANT);  \
    CHECK("trait, instance, use", NAME##_trait_instance_use::first(), WANT);   \
    CHECK("trait, instance, use", NAME##_trait_instance_use::trait(), 1);      \
    CHECK("trait, instance, use", NAME##_trait_instance_use::second(), WANT);  \
    CHECK("use, trait, instance", NAME##_use_trait_instance::first(), WANT);   \
    CHECK("use, trait, instance", NAME##_use_trait_instance::trait(), 1);      \
    CHECK("use, trait, instance", NAME##_use_trait_instance::second(), WANT);  \
  }

// A valid initializer that rests on the ill-formed specification.
PROGRAM(initializer, 7, Z().p.k,
  template <class U> struct P { int k = noexcept(Q<U>()) ? 7 : 8; };)
// Two levels: a trait and a specification that rests on another.
PROGRAM(two_levels, 3, Z().p.k,
  template <class U> struct S { S() noexcept(noexcept(Q<U>())) {} };
  template <class U> struct P { int k = noexcept(S<U>()) + 2 * __is_nothrow_constructible(Q<U>); };)
// First reached after the error: a class template,
PROGRAM(class_after, 15, W<Later>::v + Z().p.k,
  template <class U> struct W { static constexpr int v = noexcept(Q<U>()) ? 7 : 8; };
  template <class U> struct P { int k = int(noexcept(Q<U>())) + W<U>::v; };)
PROGRAM(class_after_in_noexcept, 8, W<Later>::v + noexcept(P<Later>()),
  template <class U> struct W { static constexpr int v = noexcept(Q<U>()) ? 7 : 8; };
  template <class U> struct P { P() noexcept(noexcept(Q<U>()) && W<U>::v) {} };)
// a variable template, a concept, a function template's signature,
PROGRAM(variable_after, 15, v<Later> + Z().p.k,
  template <class U> constexpr int v = noexcept(Q<U>()) ? 7 : 8;
  template <class U> struct P { int k = noexcept(Q<U>()) + v<U>; };)
PROGRAM(concept_after, 3, C<Later> + Z().p.k,
  template <class U> concept C = noexcept(Q<U>());
  template <class U> struct P { int k = noexcept(Q<U>()) + C<U>; };)
PROGRAM(signature_after, 3, decltype(g<Later>(0))::value + Z().p.k,
  template <class U, class T> bool_<noexcept(Q<U>())> g(T);
  template <class U> struct P { int k = noexcept(Q<U>()) + decltype(g<U>(0))::value; };)
// another initializer and another member's specification.
PROGRAM(other_initializers, 1756, Z().p.j * 1000 + Z().p.k * 100 + Z().p.m * 10 + Z().p.n,
  template <class U> struct P {
    int j = noexcept(Q<U>());
    int k = noexcept(Q<U>()) ? 7 : 8;
    int m = 5;
    int n = j + m;
  };)
PROGRAM(aggregate, 495, R<Later>{}.i * 100 + R<Later>{}.j * 18 + 5,
  template <class U> struct R { int i = sizeof(U); int j = 5; };
  template <class U> struct P { P() noexcept(noexcept(R<U>{})) {} };)
PROGRAM(function_specification, 1, noexcept(h<Later>()),
  template <class U> int h() noexcept(noexcept(Q<U>()));
  template <class U> struct P { P() noexcept(noexcept(h<U>())) {} };)
// The class itself: its other members, a base, an array, a comparison.
PROGRAM(members, 111, noexcept(P<Later>()) * 100 + noexcept(P<Later>(P<Later>())) * 10 + noexcept(p == p),
  template <class U> struct M { int k = noexcept(Q<U>()); friend bool operator==(const M &, const M &) noexcept(sizeof(U) == 4) { return true; } };
  template <class U> struct P : M<U> { M<U> a[2]; bool operator==(const P &) const = default; };
  extern P<Later> p;)

int main() {
  initializer();
  two_levels();
  class_after();
  class_after_in_noexcept();
  variable_after();
  concept_after();
  signature_after();
  other_initializers();
  aggregate();
  function_specification();
  members();
  return failures;
}
