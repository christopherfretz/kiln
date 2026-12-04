// [dcl.attr.grammar]/5 (WP-4307): clang 19 does not look through a pointer
// to member function for the "non-K&R-style functions" subject, so the
// type-tag attributes are an error and the ownership attributes are
// ignored with a warning on such declarations (clang 22 accepts them:
// function-typed-subjects-clang22.cpp).
//@ verify
//@ requires: clang<22
//@ args: -Wall -Wextra
struct S {};
void (S::*m1)(const char *, int, int) __attribute__((argument_with_type_tag(mpi, 1, 2))); // expected-error {{'argument_with_type_tag' attribute only applies to non-K&R-style functions}}
[[clang::pointer_with_type_tag(mpi, 1, 2)]] void (S::*m2)(void *, int); // expected-error {{'pointer_with_type_tag' attribute only applies to non-K&R-style functions}}
typedef void (S::*T1)(void *, int) __attribute__((pointer_with_type_tag(mpi, 1, 2))); // expected-error {{'pointer_with_type_tag' attribute only applies to non-K&R-style functions}}
using A1 __attribute__((argument_with_type_tag(mpi, 1, 2))) = void (S::*)(const char *, int); // expected-error {{'argument_with_type_tag' attribute only applies to non-K&R-style functions}}
struct F {
  void (S::*fm)(void *, int) __attribute__((pointer_with_type_tag(mpi, 1, 2))); // expected-error {{'pointer_with_type_tag' attribute only applies to non-K&R-style functions}}
};
void g(void (S::*pm)(void *, int) __attribute__((pointer_with_type_tag(mpi, 1, 2)))); // expected-error {{'pointer_with_type_tag' attribute only applies to non-K&R-style functions}}
void (S::*o1)(void *) __attribute__((ownership_holds(m, 1))); // expected-warning {{'ownership_holds' attribute only applies to non-K&R-style functions}}
void (S::*o2)(void *) __attribute__((ownership_takes(m, 1))); // expected-warning {{'ownership_takes' attribute only applies to non-K&R-style functions}}

// A function pointer is looked through at clang 19 as well.
void (*fp)(void *, int) __attribute__((pointer_with_type_tag(mpi, 1, 2)));
