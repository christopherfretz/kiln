// [dcl.array]/1, [except.handle]/2: substituting a dependent array
// exception-declaration checks the undecayed array type before decaying to a
// pointer, diagnosing an incomplete element type (`T = void`), a negative
// array bound (`N < 0`), and an array of functions (`T = void()`).
//@ std: c++23
//@ expect: compile-fail
//@ strict-diags
//@ diag: 24:20 error "array has incomplete element type 'void'"
//@ diag: 40:3 note "in instantiation of function template specialization 'f_void<void>' requested here"
//@ diag: 27:23 error "array size is negative"
//@ diag: 41:3 note "in instantiation of function template specialization 'f_neg<Neg>' requested here"
//@ diag: 30:20 error "'type name' declared as array of functions of type 'void ()'"
//@ diag: 42:3 note "in instantiation of function template specialization 'f_fn_arr<void ()>' requested here"
//@ diag: 33:18 error "array has incomplete element type 'void'"
//@ diag: 43:3 note "in instantiation of function template specialization 'f_void_unnamed<void>' requested here"
//@ diag: 36:21 error "array size is negative"
//@ diag: 44:3 note "in instantiation of function template specialization 'f_neg_unnamed<Neg>' requested here"

struct Neg {
  static constexpr int N = -1;
};

template <class T> void f_void() {
  try {} catch (T a[3]) { (void)a; }
}
template <class T> void f_neg() {
  try {} catch (int a[T::N]) { (void)a; }
}
template <class T> void f_fn_arr() {
  try {} catch (T a[2]) { (void)a; }
}
template <class T> void f_void_unnamed() {
  try {} catch (T[3]) {}
}
template <class T> void f_neg_unnamed() {
  try {} catch (int[T::N]) {}
}

void u() {
  f_void<void>();
  f_neg<Neg>();
  f_fn_arr<void()>();
  f_void_unnamed<void>();
  f_neg_unnamed<Neg>();
}
