// [over.match.best.general]/2.5, /2.6 before /2.11: the implicit guide of a
// constructor template is chosen over a written guide that is less
// constrained, for a class template at namespace scope and for a member
// class template (clang 22; clang 19 and GCC choose the written guide).
//@ std: c++20
//@ expect: compile-ok
//@ skip(clang): clang 19 chooses the written guide
struct R { R(int); int r[7]; };
template <class T> concept A = sizeof(T) > 0;
template <class T> concept B = A<T> && sizeof(T) > 1;
template <class T> requires B<T> struct C { T t; template <class U> C(T, U); };
template <class T, class U> requires A<T> C(T, U) -> C<R>;
template <class O> struct M {
  template <class T> requires B<T> struct C { T t; template <class U> C(T, U); };
  template <class T, class U> requires A<T> C(T, U) -> C<R>;
};
static_assert(sizeof(C(1, 2)) == sizeof(int));
static_assert(sizeof(M<int>::C(1, 2)) == sizeof(int));
