// [temp.friend]/8, [dcl.fct.default]/4: a friend declaration that names a
// function template specialization, by a template-id or by deduction, has no
// default argument, whether it repeats, leaves out or adds the template's
// `constexpr` (clang 19/22 and GCC 13/14/16 reject each). WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 54:14 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 54:14 note "previous declaration is here"
//@ diag: 55:24 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 55:24 note "previous declaration is here"
//@ diag: 56:14 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 56:14 note "previous declaration is here"
//@ diag: 57:24 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 57:24 note "previous declaration is here"
//@ diag: 58:17 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 58:17 note "previous declaration is here"
//@ diag: 59:17 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 59:17 note "previous declaration is here"
//@ diag: 60:17 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 60:17 note "previous declaration is here"
//@ diag: 61:27 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 61:27 note "previous declaration is here"
//@ diag: 62:17 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 62:17 note "previous declaration is here"
//@ diag: 63:25 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 63:25 note "previous declaration is here"
//@ diag: 64:25 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 64:25 note "previous declaration is here"
//@ diag: 68:14 error "friend declaration specifying a default argument must be a definition"
//@ diag: 69:24 error "friend declaration specifying a default argument must be a definition"
//@ diag: 70:17 error "friend declaration specifying a default argument must be a definition"
//@ diag: 71:17 error "friend declaration specifying a default argument must be a definition"
//@ diag: 72:23 error "friend declaration specifying a default argument must be a definition"
//@ diag: 73:14 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 73:14 note "previous declaration is here"
//@ diag: 74:17 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 74:17 note "previous declaration is here"
template <class T> constexpr int f(T);
template <class T> int g(T);
namespace N {
template <class T> int h(T);
}
struct B {
  template <class T> constexpr int m(T);
  template <class T> int operator()(T);
};
template <class U> struct O {
  struct I {
    template <class T> int m(T);
  };
};
struct A {
  friend int f<int>(int = 1);
  friend constexpr int f<long>(long = 1);
  friend int g<int>(int = 1);
  friend constexpr int g<long>(long = 1);
  friend int N::h<int>(int = 1);
  friend int B::m<int>(int = 1);
  friend int B::m(char = 1);
  friend constexpr int B::m(long = 1);
  friend int B::operator()(int = 1);
  friend int O<int>::I::m<int>(int = 1);
  friend int O<int>::I::m(long = 1);
  friend int f<char>(char); // no default argument
};
template <class T> struct D { // each at its definition, never instantiated
  friend int f<T>(T = 1);
  friend constexpr int f<T *>(T * = nullptr);
  friend int B::m<T>(T = 1);
  friend int B::m(T = 1);
  friend int O<T>::I::m(T = 1);
  friend int g<short>(short = 1);
  friend int B::m(short = 1);
  friend int f<T &>(T &); // no default argument
};
