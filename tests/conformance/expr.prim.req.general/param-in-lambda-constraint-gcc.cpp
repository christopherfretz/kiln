// [expr.prim.req.general]/4-5: more forms of param-in-lambda-constraint.cpp,
// first the plain one, then a partial specialization's constraint, a parameter
// of an outer requires-expression and a member of a local class, where clang
// 22 does not check the clause.
//@ std: c++20
//@ oracle: gcc
//@ skip(clang): clang 22 does not check the clause; clang 19 rejects it as not constant
struct S { static constexpr bool v = true; };
struct N { static constexpr bool v = false; };

template <class T> concept Plain = requires(T t) {
  [](T *) requires (decltype(t)::v) { return 1; }((T *)nullptr);
};
static_assert(Plain<S>);
static_assert(!Plain<N>);

template <class T> struct A { static constexpr int n = 1; };
template <class T>
  requires requires(T t) { [](int) requires (decltype(t)::v) {}(0); }
struct A<T> { static constexpr int n = 2; };
static_assert(A<S>::n == 2);
static_assert(A<N>::n == 1);

template <class T> concept Outer = requires(T t) {
  requires requires(int i) { [](int) requires (decltype(t)::v) {}(i); };
};
static_assert(Outer<S>);
static_assert(!Outer<N>);
template <class T> concept Local = requires(T t) {
  requires [] {
    struct L {
      static constexpr bool f(int) requires (decltype(t)::v) { return true; }
      static constexpr bool f(...) { return false; }
    };
    return L::f(0);
  }();
};
static_assert(Local<S>);
static_assert(!Local<N>);

int main() {}
