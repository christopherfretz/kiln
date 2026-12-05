// WP-4562. A substituted non-integral type cannot take a deduced array bound.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 24:3 error "no matching function for call to 'only'"
//@ diag: 21:29 note "not implicitly convertible to 'E'"
//@ diag: 25:3 error "no matching function for call to 'only'"
//@ diag: 21:29 note "not implicitly convertible to 'Fixed'"
//@ diag: 26:3 error "no matching function for call to 'only'"
//@ diag: 21:29 note "to 'float' is not allowed in a converted constant expression"
//@ diag: 27:3 error "no matching function for call to 'only'"
//@ diag: 21:29 note "not implicitly convertible to 'int *'"
//@ diag: 28:3 error "no matching function for call to 'only'"
//@ diag: 21:29 note "not implicitly convertible to 'std::nullptr_t'"
//@ diag: 29:3 error "no matching function for call to 'explicit_type'"
//@ diag: 22:29 note "not implicitly convertible to 'E'"

enum class E { z };
enum Fixed : unsigned { q };
int object, a1[1];
template<class T, T N> char only(int(&)[N], T);
template<class T, T N> char explicit_type(int(&)[N]);
void check() {
  only(a1, E::z);
  only(a1, q);
  only(a1, 1.0f);
  only(a1, &object);
  only(a1, nullptr);
  explicit_type<E>(a1);
}
