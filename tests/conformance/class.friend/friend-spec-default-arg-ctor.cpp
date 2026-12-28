// [temp.friend]/8, [dcl.fct.default]/4: a friend declaration that names a
// constructor template's specialization, or a constructor, has no default
// argument, in an ordinary class and in a class template (clang 19/22 and
// GCC 13/14/16 reject A's first; GCC then stops). WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ skip(clang): clang first reports that the default argument makes the constructor a default constructor
//@ diag: 23:13 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 23:13 note "previous declaration is here"
//@ diag: 24:23 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 24:23 note "previous declaration is here"
//@ diag: 25:13 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 20:3 note "previous declaration is here"
//@ diag: 29:13 error "friend declaration specifying a default argument must be a definition"
//@ diag: 30:13 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 30:13 note "previous declaration is here"
struct B {
  template <class T> constexpr B(T);
  B(int *);
};
struct A {
  friend B::B(int = 1);
  friend constexpr B::B(long = 1);
  friend B::B(int * = nullptr);
  friend B::B(char); // no default argument
};
template <class T> struct D {
  friend B::B(T = 1);
  friend B::B(short = 1);
  friend B::B(T *);
};
D<int> d;
