// An error of the trait itself is no error of an exception specification
// and is never held, wherever the template that names it stands: an operand
// that must be complete ([meta.unary.prop]), or the ill-formed `noexcept`
// of the very constructor the operation names (WP-5832).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 35:44 error "incomplete type 'Inc' used in type trait expression"
//@ diag: 34:8 note "forward declaration of 'Inc'"
//@ diag: 36:46 error "incomplete type 'Inc' used in type trait expression"
//@ diag: 34:8 note "forward declaration of 'Inc'"
//@ diag: 37:38 error "incomplete type 'Inc' used in type trait expression"
//@ diag: 34:8 note "forward declaration of 'Inc'"
//@ diag: 38:29 error "incomplete type 'Inc' used in type trait expression"
//@ diag: 34:8 note "forward declaration of 'Inc'"
//@ diag: 39:29 error "incomplete type 'Inc' used in type trait expression"
//@ diag: 34:8 note "forward declaration of 'Inc'"
//@ diag: 40:46 error "incomplete type 'Inc' used in type trait expression"
//@ diag: 34:8 note "forward declaration of 'Inc'"
//@ diag: 41:40 error "incomplete type 'Inc' used in type trait expression"
//@ diag: 34:8 note "forward declaration of 'Inc'"
//@ diag: 44:34 error "incomplete type 'Inc' used in type trait expression"
//@ diag: 34:8 note "forward declaration of 'Inc'"
//@ diag: 43:22 error "incomplete type 'Inc' used in type trait expression"
//@ diag: 34:8 note "forward declaration of 'Inc'"
//@ diag: 45:39 error "incomplete type 'Inc' used in type trait expression"
//@ diag: 34:8 note "forward declaration of 'Inc'"
//@ diag: 48:42 error "incomplete type 'Inc' used in type trait expression"
//@ diag: 34:8 note "forward declaration of 'Inc'"
//@ diag: 51:33 error "incomplete type 'Inc' used in type trait expression"
//@ diag: 34:8 note "forward declaration of 'Inc'"
//@ diag: 53:54 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 54:42 note "in instantiation of exception specification for 'Direct' requested here"
struct Inc;
template <class T> int function() { return __is_nothrow_constructible(Inc); }
template <class T> constexpr bool variable = __is_nothrow_constructible(Inc);
template <class T> concept Concept = __is_nothrow_constructible(Inc);
template <class T> requires(__is_nothrow_constructible(Inc)) void clause(T);
template <class T, bool B = __is_nothrow_constructible(Inc)> void argument();
template <class T> void specifier() noexcept(__is_nothrow_constructible(Inc));
template <class T> void call(T, bool = __is_nothrow_constructible(Inc));
template <class T> struct Class {
  bool initializer = __is_nothrow_constructible(Inc);
  static constexpr bool member = __is_nothrow_constructible(Inc);
  template <class U> int f() { return __is_nothrow_constructible(Inc); }
};
template <class T> int discarded() {
  if constexpr (sizeof(int) == 1) return __is_nothrow_constructible(Inc);
  return 0;
}
auto lambda = [](auto) { return __is_nothrow_constructible(Inc); };

template <class U> struct Direct { Direct() noexcept(U::nope); };
template <class T> int direct() { return __is_nothrow_constructible(Direct<int>); }
int main() {}
