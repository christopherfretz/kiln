// [over.match.class.deduct]/1, [over.match.copy]/1.1,
// [over.match.funcs.general]/8, [dcl.fct.spec]/3 (WP-3861): the notional
// constructor a constructor template forms has its value-dependent
// explicit-specifier; in copy-initialization a guide specialization whose
// specifier evaluates to true is removed from the candidate set (as for a
// user-declared guide template, which clang does remove), so another guide
// is selected (`H(...) -> H<char>`); direct-initialization keeps it.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang 19 and 22 (and GCC 16.1) keep the implicit guide of the constructor template in copy-initialization and deduce H<int>
template <class T> struct is_void { static constexpr bool value = false; };
template <> struct is_void<void> { static constexpr bool value = true; };
template <class T> struct H {
  template <class U> explicit(is_void<U>::value) H(U (*)(T)) {}
  H(...) {}
};
H(...) -> H<char>;
void fn(int);
int gn(int);
H h = &fn;
static_assert(__is_same(decltype(h), H<char>));
H hd(&fn);
static_assert(__is_same(decltype(hd), H<int>));
H hc = &gn;
static_assert(__is_same(decltype(hc), H<int>));
