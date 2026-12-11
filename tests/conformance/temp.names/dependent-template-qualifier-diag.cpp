// [temp.names], [temp.res.general], [temp.constr.atomic]: printing a substituted
// nested-name-specifier whose outer prefix became concrete
// (`Outer<T>::template In<int>::`, `Outer<T>::Mid::template Deep<int>::`,
// `Top<T>::template Level<short>::template Leaf<int>::`, `N::template X<T>::`)
// suppresses the redundant inner Elaborated qualifier in diagnostics (warnings
// on valid code, errors, candidate notes, constraint-satisfaction notes, and
// value-member static_assert) and emits a single `template` keyword at
// clang 22+ (WP-4875).
//@ expect: compile-fail
//@ std: c++26
//@ requires: clang>=22
//@ strict-diags
//@ diag: 74:3 error "no matching function for call to 'g'"
//@ diag: 55:34 note "candidate function template not viable: no known conversion from 'std::nullptr_t' to 'typename Outer<long>::template In<short>::type' (aka 'short') for 1st argument"
//@ diag: 75:3 error "no matching function for call to 'gd'"
//@ diag: 56:34 note "candidate template ignored: could not match 'Pair<U, Box<Outer<long>::template In<U>::v>>' against 'double'"
//@ diag: 59:49 warning "implicit conversion from 'double' to 'typename Outer<char>::template In<int>::type' (aka 'int') changes value from 1.5 to 1"
//@ diag: 72:11 note "in instantiation of function template specialization 'f_warn<char>' requested here"
//@ diag: 60:56 warning "implicit conversion from 'double' to 'typename Outer<char>::Mid::template Deep<int>::type' (aka 'int') changes value from 2.5 to 2"
//@ diag: 61:72 warning "implicit conversion from 'double' to 'typename Top<char>::template Level<short>::template Leaf<int>::type' (aka 'int') changes value from 3.5 to 3"
//@ diag: 65:46 error "cannot initialize a variable of type 'typename Outer<char>::template In<int>::type *' (aka 'int *') with an rvalue of type 'double'"
//@ diag: 73:3 note "in instantiation of function template specialization 'f_err<char>' requested here"
//@ diag: 67:39 error "cannot initialize a variable of type 'Box<Outer<char>::template In<int>::v> *' with an rvalue of type 'double'"
//@ diag: 69:17 error "static assertion failed due to requirement 'Outer<char>::In<int>::v == 1'"
//@ diag: 69:47 note "expression evaluates to '0 == 1'"
//@ diag: 85:15 error "static assertion failed"
//@ diag: 85:15 note "because 'char' does not satisfy 'C1'"
//@ diag: 81:33 note "because 'N::template X<char>::v == 1' (0 == 1) evaluated to false"
//@ diag: 86:15 error "static assertion failed"
//@ diag: 86:15 note "because 'char' does not satisfy 'C2'"
//@ diag: 82:33 note "because 'Outer<char>::Mid::template Deep<int>::v == 1' (0 == 1) evaluated to false"
//@ diag: 87:15 error "static assertion failed"
//@ diag: 87:15 note "because 'char' does not satisfy 'C3'"
//@ diag: 83:33 note "because 'Top<char>::template Level<short>::template Leaf<int>::v == 1' (0 == 1) evaluated to false"
//@ diag: 88:15 error "static assertion failed"
//@ diag: 88:15 note "because 'char' does not satisfy 'C4'"
//@ diag: 84:33 note "because 'Outer<char>::template In<char>::v == 1' (0 == 1) evaluated to false"
template <int N> struct Box {};
template <class A, class C> struct Pair {};
template <class X> struct Outer {
  template <class Q> struct In {
    using type = Q;
    static constexpr int v = 0;
  };
  struct Mid {
    template <class Q> struct Deep { using type = Q; static constexpr int v = 0; };
  };
};
template <class X> struct Top {
  template <class Y> struct Level {
    template <class Z> struct Leaf { using type = Z; static constexpr int v = 0; };
  };
};
template <class B> struct User {
  template <class U> static void g(typename Outer<B>::template In<U>::type, int);
  template <class U> static void gd(Pair<U, Box<Outer<B>::template In<U>::v>>);
};
template <class T> int f_warn() {
  typename Outer<T>::template In<int>::type x = 1.5;
  typename Outer<T>::Mid::template Deep<int>::type y = 2.5;
  typename Top<T>::template Level<short>::template Leaf<int>::type z = 3.5;
  return x + y + z;
}
template <class T> void f_err() {
  typename Outer<T>::template In<int>::type *p = 1.0;
  (void)p;
  Box<Outer<T>::template In<int>::v> *q = 1.0;
  (void)q;
  static_assert(Outer<T>::template In<int>::v == 1);
}
int use() {
  int a = f_warn<char>();
  f_err<char>();
  User<long>::g<short>(nullptr, 0);
  User<long>::gd(1.5);
  return a;
}
namespace N {
template <class Q> struct X { static constexpr int v = 0; };
}
template <class T> concept C1 = N::template X<T>::v == 1;
template <class T> concept C2 = Outer<T>::Mid::template Deep<int>::v == 1;
template <class T> concept C3 = Top<T>::template Level<short>::template Leaf<int>::v == 1;
template <class T> concept C4 = Outer<char>::template In<T>::v == 1;
static_assert(C1<char>);
static_assert(C2<char>);
static_assert(C3<char>);
static_assert(C4<char>);
