// [temp.spec.partial.match], [temp.spec.partial.member]: redeclared variable
// template and member template partial specializations follow clang's
// most-recent-head rule.
//@ std: c++20
//@ expect: compile-ok
//@ skip(gcc): GCC matches against the first declaration's constraints rather than the most recent declaration's

// Variable template partial specialization: forward decl then definition.
namespace var_fwd_def {
char f(int);
template <class T> constexpr int V = 0;
template <class T> requires (sizeof(f(T())) == 1) extern const int V<T*>;
long f(long);
template <class T> requires (sizeof(f(T())) == 1) constexpr int V<T*> = 1;
static_assert(V<long*> == 0);
static_assert(V<int*> == 1);
} // namespace var_fwd_def

// Variable template partial specialization: definition then forward redecl.
namespace var_def_redecl {
char f(int);
template <class T> constexpr int V = 0;
template <class T> requires (sizeof(f(T())) == 1) constexpr int V<T*> = 1;
long f(long);
template <class T> requires (sizeof(f(T())) == 1) extern const int V<T*>;
static_assert(V<long*> == 0);
static_assert(V<int*> == 1);
} // namespace var_def_redecl

// Member class template partial specialization of a non-template class.
namespace member_nontempl_class {
char f(int);
struct O {
  template <class U> struct I { static constexpr int v = 0; };
  template <class U> requires (sizeof(f(U())) == 1) struct I<U*>;
};
long f(long);
template <class U> requires (sizeof(f(U())) == 1)
struct O::I<U*> { static constexpr int v = 1; };
static_assert(O::I<long*>::v == 0);
static_assert(O::I<int*>::v == 1);
} // namespace member_nontempl_class

// Member variable template partial specialization of a non-template class.
namespace member_nontempl_var {
char f(int);
struct O {
  template <class U> static constexpr int V = 0;
  template <class U> requires (sizeof(f(U())) == 1) static const int V<U*>;
};
long f(long);
template <class U> requires (sizeof(f(U())) == 1)
constexpr int O::V<U*> = 1;
static_assert(O::V<long*> == 0);
static_assert(O::V<int*> == 1);
} // namespace member_nontempl_var

// Member class template partial specialization of a class template, both
// declarations out-of-line: uses the most recent declaration's head.
namespace member_templ_both_ool {
char f(int);
template <class T> struct O {
  template <class U> struct I { static constexpr int v = 0; };
};
template <class T>
template <class U> requires (sizeof(f(U())) == 1)
struct O<T>::I<U*>;
long f(long);
template <class T>
template <class U> requires (sizeof(f(U())) == 1)
struct O<T>::I<U*> { static constexpr int v = 1; };
static_assert(O<int>::I<long*>::v == 0);
static_assert(O<int>::I<int*>::v == 1);
} // namespace member_templ_both_ool

// Member class template partial specialization of a class template, declared
// in-class and defined out-of-line: clang instantiates the in-class member
// declaration when instantiating O<int>, so its head governs matching.
namespace member_templ_inclass_ool {
char f(int);
template <class T> struct O {
  template <class U> struct I { static constexpr int v = 0; };
  template <class U> requires (sizeof(f(U())) == 1) struct I<U*>;
};
long f(long);
template <class T>
template <class U> requires (sizeof(f(U())) == 1)
struct O<T>::I<U*> { static constexpr int v = 1; };
static_assert(O<int>::I<long*>::v == 1);
static_assert(O<int>::I<int*>::v == 1);
} // namespace member_templ_inclass_ool

// Member variable template partial specialization of a class template,
// declared in-class and defined out-of-line (same clang rule).
namespace member_var_templ_inclass_ool {
char f(int);
template <class T> struct O {
  template <class U> static constexpr int V = 0;
  template <class U> requires (sizeof(f(U())) == 1) static const int V<U*>;
};
long f(long);
template <class T>
template <class U> requires (sizeof(f(U())) == 1)
constexpr int O<T>::V<U*> = 1;
static_assert(O<int>::V<long*> == 1);
static_assert(O<int>::V<int*> == 1);
} // namespace member_var_templ_inclass_ool
