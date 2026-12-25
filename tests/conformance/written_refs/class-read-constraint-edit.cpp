// Two partial specializations with the same arguments, of which only the
// constraint chooses (spec/ast.md §18.14.11, WP-5834): the field `constraint=`
// of the line `reads-class=` tells which one a key read, after the edit
// `-DEDIT`. class-read-constraint.cpp and class-read-constraint-edit.cpp are
// the same program.
//@ std: c++20
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys -DEDIT
//@ written-refs: class-read-constraint-edit.refs
template <int> struct I {};
// The class grows.
namespace grows {
#ifndef EDIT
  struct P { int i; };
#else
  struct P { int i, j; };
#endif
  template <class T> struct Q;
  template <class T> requires (sizeof(T) == 4) struct Q<T> {};
  template <class T> requires (sizeof(T) == 8) struct Q<T> { int i; };
  template <class T> using A = I<__is_empty(Q<T>) ? 1 : 2>;
  A<P> *a;
}
// The class is empty before the edit.
namespace empty {
#ifndef EDIT
  struct P {};
#else
  struct P { int i; };
#endif
  template <class T> struct Q;
  template <class T> requires (__is_empty(T)) struct Q<T> {};
  template <class T> requires (!__is_empty(T)) struct Q<T> { int i; };
  template <class T> using A = I<__is_empty(Q<T>) ? 1 : 2>;
  A<P> *a;
}
// The constraint of the only partial specialization is edited.
namespace edited {
  template <class T> struct Q;
#ifndef EDIT
  template <class T> requires (sizeof(T) == 4) struct Q<T> {};
#else
  template <class T> requires (sizeof(T) < 5) struct Q<T> { int i; };
#endif
  template <class T> using A = I<__is_empty(Q<T>) ? 1 : 2>;
  A<int> *a;
}
// Type-constraints. The class has another member type after the edit.
namespace concepts {
#ifndef EDIT
  struct P { using c = int; };
#else
  struct P { using d = int; };
#endif
  template <class T> concept C = requires { typename T::c; };
  template <class T> concept D = requires { typename T::d; };
  template <class T> struct Q;
  template <C T> struct Q<T> {};
  template <D T> struct Q<T> { int i; };
  template <class T> using A = I<__is_empty(Q<T>) ? 1 : 2>;
  A<P> *a;
}
// Type-constraints come before the requires-clause, and a disjunction is in
// parentheses.
namespace several {
  template <class T> concept C = sizeof(T) == 4;
  template <class T, class U> struct Q;
  template <class T, C U> requires C<T> || (sizeof(T) == 1) struct Q<T, U *> {};
#ifdef EDIT
  template <class T, C U>
    requires C<T>  // Only this one is satisfied by both arguments.
  struct Q<T, U *> { int i; };
#endif
  template <class T> using A = I<__is_empty(Q<T, T *>) ? 1 : 2>;
  A<int> *a;
}
