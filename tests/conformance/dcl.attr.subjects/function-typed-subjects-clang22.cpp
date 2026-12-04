// [dcl.attr.grammar]/5 (WP-4307): at clang 22, `format_matches` is
// accepted on function-typed declarations (its "non-K&R-style functions"
// subject looks through the type), and `[[clang::no_specializations]]` on
// a member function template, which is a function template.
//@ verify
//@ requires: clang>=22
//@ args: -Wall -Wextra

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
