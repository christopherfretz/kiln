// [temp.friend]/9, [dcl.decl.general]/4: a friend declaration that names a
// function template specialization, by a template-id or by deduction, has no
// trailing requires-clause, whether it repeats, leaves out or adds the
// template's `constexpr` (clang 19/22 and GCC 13/14/16 reject each). WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 37:35 error "friend specialization cannot have a trailing requires clause unless it declares a function template"
//@ diag: 38:47 error "friend specialization cannot have a trailing requires clause unless it declares a function template"
//@ diag: 39:35 error "friend specialization cannot have a trailing requires clause unless it declares a function template"
//@ diag: 40:47 error "friend specialization cannot have a trailing requires clause unless it declares a function template"
//@ diag: 41:33 error "non-templated function cannot have a requires clause"
//@ diag: 42:44 error "non-templated function cannot have a requires clause"
//@ diag: 43:29 error "non-templated function cannot have a requires clause"
//@ diag: 44:39 error "non-templated function cannot have a requires clause"
//@ diag: 45:41 error "friend specialization cannot have a trailing requires clause unless it declares a function template"
//@ diag: 48:31 error "friend specialization cannot have a trailing requires clause unless it declares a function template"
//@ diag: 49:45 error "friend specialization cannot have a trailing requires clause unless it declares a function template"
//@ diag: 50:3 error "non-template friend declaration with a requires clause must be a definition"
//@ diag: 51:3 error "non-template friend declaration with a requires clause must be a definition"
//@ diag: 52:3 error "non-template friend declaration with a requires clause must be a definition"
//@ diag: 53:3 error "non-template friend declaration with a requires clause must be a definition"
//@ diag: 54:3 error "non-template friend declaration with a requires clause must be a definition"
template <class T> constexpr int f(T);
template <class T> int g(T);
struct B {
  template <class T> constexpr int m(T);
  template <class T> constexpr B(T);
  template <class T> constexpr operator T *();
};
template <class U> struct O {
  struct I {
    template <class T> int m(T);
  };
};
struct A {
  friend int f<int>(int) requires true;
  friend constexpr int f<long>(long) requires true;
  friend int g<int>(int) requires true;
  friend constexpr int g<long>(long) requires true;
  friend int B::m(int) requires true;
  friend constexpr int B::m(long) requires true;
  friend B::B(int) requires true;
  friend B::operator int *() requires true;
  friend int O<int>::I::m(int) requires true;
};
template <class T> struct D { // each at its definition, never instantiated
  friend int f<T>(T) requires true;
  friend constexpr int f<T *>(T *) requires true;
  friend int B::m(T) requires true;
  friend B::B(T) requires true;
  friend B::operator T *() requires true;
  friend int B::m(int) requires true;
  friend B::B(int) requires true;
};
// A friend that declares a function template has one.
template <class T> int k(T) requires true;
struct E {
  template <class T> friend int k(T) requires true;
};
