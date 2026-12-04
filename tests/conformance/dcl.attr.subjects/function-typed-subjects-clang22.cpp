// [dcl.attr.grammar]/5 (WP-4307): at clang 22, `format_matches` is
// accepted on function-typed declarations (its "non-K&R-style functions"
// subject looks through the type), and `[[clang::no_specializations]]` on
// a member function template, which is a function template. clang 22
// also looks through a pointer to member function (clang 19 does not:
// function-typed-subjects-clang19.cpp); its argument indices do not count
// the object parameter. Also in a system header.
//@ verify
//@ requires: clang>=22
//@ args: -Wall -Wextra -Wsystem-headers -isystem %{test_dir}/Inputs
#include <member_function_pointer_attrs.h>

// expected-no-diagnostics
void (*fm)(const char *, ...) __attribute__((format_matches(printf, 1, "%d")));
[[gnu::format_matches(printf, 1, "%d")]] void (*fm2)(const char *, ...);
typedef void fm_t(const char *, ...) __attribute__((format_matches(printf, 1, "%d")));
struct FM { void (*m)(const char *, ...) __attribute__((format_matches(printf, 1, "%d"))); };
void fm_user(void (*p)(const char *, ...) __attribute__((format_matches(printf, 1, "%d"))));

struct M {
  template <class T> [[clang::no_specializations]] void f(T);
  template <class T> [[clang::no_specializations]] static void g(T);
  template <class T> [[clang::no_specializations]] M(T);
};
template <class T> struct C {
  template <class U> [[clang::no_specializations]] void f(U);
};

struct S {};
void (S::*m1)(const char *, int, int) __attribute__((argument_with_type_tag(mpi, 1, 2)));
[[clang::pointer_with_type_tag(mpi, 1, 2)]] void (S::*m2)(void *, int);
typedef void (S::*T1)(void *, int) __attribute__((pointer_with_type_tag(mpi, 1, 2)));
using A1 __attribute__((argument_with_type_tag(mpi, 1, 2))) = void (S::*)(const char *, int);
struct F {
  void (S::*fm)(void *, int) __attribute__((pointer_with_type_tag(mpi, 1, 2)));
  [[clang::argument_with_type_tag(mpi, 1, 2)]] static void (S::*sm)(const char *, int);
};
void g(void (S::*pm)(void *, int) __attribute__((pointer_with_type_tag(mpi, 1, 2))));
void h() {
  void (S::*lm)(void *, int) __attribute__((pointer_with_type_tag(mpi, 1, 2))) = nullptr;
  (void)lm;
}
void (S::*o1)(void *) __attribute__((ownership_holds(m, 1)));
void (S::*o2)(void *) __attribute__((ownership_takes(m, 1)));
void *(S::*o3)(int) __attribute__((ownership_returns(m)));
using O4 [[clang::ownership_takes(m, 1)]] = void (S::*)(void *);
void (S::*f1)(const char *, ...) __attribute__((format_matches(printf, 1, "%d")));
[[gnu::format_matches(printf, 1, "%d")]] void (S::*f2)(const char *, ...);
