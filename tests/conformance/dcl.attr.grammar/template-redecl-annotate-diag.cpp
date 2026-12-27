// GNU / clang `annotate` on an earlier declaration of a class template: its
// dependent argument is substituted for each specialization, unless the
// definition has an `annotate` with the same string.
// spec/sema-templates.md "Attributes of a specialization" (WP-5800).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 19:41 error "'annotate' attribute requires parameter 1 to be a constant expression"
//@ diag: 22:12 note "in instantiation of template class 'Plain<Bad>' requested here"
//@ diag: 19:41 note "read of non-const variable 'value' is not allowed in a constant expression"
//@ diag: 16:25 note "declared here"
//@ diag: 23:41 error "'annotate' attribute requires parameter 1 to be a constant expression"
//@ diag: 26:12 note "in instantiation of template class 'Other<Bad>' requested here"
//@ diag: 23:41 note "read of non-const variable 'value' is not allowed in a constant expression"
//@ diag: 16:25 note "declared here"
struct Bad { static int value; };
struct Good { static constexpr int value = 1; };
#define ANNOTATE(...) __attribute__((annotate(__VA_ARGS__)))
template <class T> struct ANNOTATE("a", T::value) Plain;
template <class T> struct Plain { int i; };
Plain<Good> plain_good;
Plain<Bad> plain_bad;
template <class T> struct ANNOTATE("a", T::value) Other;
template <class T> struct ANNOTATE("b") Other { int i; };
Other<Good> other_good;
Other<Bad> other_bad;
template <class T> struct ANNOTATE("a", T::value) Same;
template <class T> struct ANNOTATE("a", 1) Same { int i; };
Same<Bad> same_bad;
