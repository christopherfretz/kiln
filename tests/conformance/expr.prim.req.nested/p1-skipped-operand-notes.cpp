// [expr.prim.req.nested]/1, [temp.constr.op]/2, /3: the notes of a nested
// requirement that is not satisfied name the operands that were checked, in
// order: not the right operand of a `&&` whose left operand is not satisfied,
// also when it could not be substituted (WP-5771).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 44:3 error "no matching function for call to 'f1'"
//@ diag: 39:24 note "candidate template ignored: constraints not satisfied [with T = X]"
//@ diag: 39:11 note "because 'X' does not satisfy 'left'"
//@ diag: 35:55 note "because 'X' does not satisfy 'No'"
//@ diag: 33:33 note "because 'sizeof(X) == 99' (1 == 99) evaluated to false"
//@ diag: 45:3 error "no matching function for call to 'f2'"
//@ diag: 40:27 note "candidate template ignored: constraints not satisfied [with T = X]"
//@ diag: 40:11 note "because 'X' does not satisfy 'invalid'"
//@ diag: 36:58 note "because 'X' does not satisfy 'No'"
//@ diag: 33:33 note "because 'sizeof(X) == 99' (1 == 99) evaluated to false"
//@ diag: 46:3 error "no matching function for call to 'f3'"
//@ diag: 41:24 note "candidate template ignored: constraints not satisfied [with T = X]"
//@ diag: 41:11 note "because 'X' does not satisfy 'both'"
//@ diag: 37:55 note "because 'X' does not satisfy 'No'"
//@ diag: 33:33 note "because 'sizeof(X) == 99' (1 == 99) evaluated to false"
//@ diag: 37:64 note "and 'X' does not satisfy 'No2'"
//@ diag: 34:34 note "because 'sizeof(X) == 98' (1 == 98) evaluated to false"
//@ diag: 47:3 error "no matching function for call to 'f4'"
//@ diag: 42:25 note "candidate template ignored: constraints not satisfied [with T = X]"
//@ diag: 42:11 note "because 'X' does not satisfy 'mixed'"
//@ diag: 38:57 note "because 'X' does not satisfy 'No'"
//@ diag: 33:33 note "because 'sizeof(X) == 99' (1 == 99) evaluated to false"
//@ diag: 38:77 note "and 'X *' does not satisfy 'No'"
//@ diag: 33:33 note "because 'sizeof(X *) == 99' (8 == 99) evaluated to false"
struct X {};
template <class T> concept No = sizeof(T) == 99;
template <class T> concept No2 = sizeof(T) == 98;
template <class T> concept left = requires { requires No<T> && No2<T>; };
template <class T> concept invalid = requires { requires No<T> && sizeof(typename T::q) > 0; };
template <class T> concept both = requires { requires No<T> || No2<T>; };
template <class T> concept mixed = requires { requires (No<T> && No2<T>) || No<T *>; };
template <left T> void f1();
template <invalid T> void f2();
template <both T> void f3();
template <mixed T> void f4();
void g() {
  f1<X>();
  f2<X>();
  f3<X>();
  f4<X>();
}
