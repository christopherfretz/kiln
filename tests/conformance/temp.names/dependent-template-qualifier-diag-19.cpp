// [temp.names], [temp.res.general]: printing a substituted nested-name-specifier
// whose outer prefix became concrete suppresses the redundant inner Elaborated
// qualifier; at clang 19 (`-fclang-compat=19`), `NestedNameSpecifier::print`
// repeats `template` (`template template`) on `QualifiedTemplateName` components
// in type diagnostics (WP-4875).
//@ expect: compile-fail
//@ std: c++26
//@ requires: clang<22
//@ strict-diags
//@ diag: 59:3 error "no matching function for call to 'g'"
//@ diag: 40:34 note "candidate function template not viable: no known conversion from 'std::nullptr_t' to 'typename Outer<long>::template template In<short>::type' (aka 'short') for 1st argument"
//@ diag: 60:3 error "no matching function for call to 'gd'"
//@ diag: 41:34 note "candidate template ignored: could not match 'Pair<U, Box<Outer<long>::template template In<U>::v>>' against 'double'"
//@ diag: 44:49 warning "implicit conversion from 'double' to 'typename Outer<char>::template template In<int>::type' (aka 'int') changes value from 1.5 to 1"
//@ diag: 57:11 note "in instantiation of function template specialization 'f_warn<char>' requested here"
//@ diag: 45:56 warning "implicit conversion from 'double' to 'typename Outer<char>::Mid::template template Deep<int>::type' (aka 'int') changes value from 2.5 to 2"
//@ diag: 46:72 warning "implicit conversion from 'double' to 'typename Top<char>::template template Level<short>::template template Leaf<int>::type' (aka 'int') changes value from 3.5 to 3"
//@ diag: 50:46 error "cannot initialize a variable of type 'typename Outer<char>::template template In<int>::type *' (aka 'int *') with an rvalue of type 'double'"
//@ diag: 58:3 note "in instantiation of function template specialization 'f_err<char>' requested here"
//@ diag: 52:39 error "cannot initialize a variable of type 'Box<Outer<char>::template template In<int>::v> *' with an rvalue of type 'double'"
//@ diag: 54:17 error "static assertion failed due to requirement 'Outer<char>::template In<int>::v == 1'"
//@ diag: 54:47 note "expression evaluates to '0 == 1'"
template <int N> struct Box {};
template <class A, class C> struct Pair {};
template <class X> struct Outer {
  template <class Q> struct In {
    using type = Q;
    static constexpr int v = 0;
  };
  struct Mid {
    template <class Q> struct Deep { using type = Q; };
  };
};
template <class X> struct Top {
  template <class Y> struct Level {
    template <class Z> struct Leaf { using type = Z; };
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
