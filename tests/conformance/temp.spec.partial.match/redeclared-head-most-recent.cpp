// [temp.spec.partial.match], [temp.over.link]/5: a redeclared class template
// partial specialization is matched against its most recent declaration's
// template head and associated constraints (following clang; strictly the two
// requires-clauses are not equivalent when lookup finds a different overload
// set at each point).
//@ std: c++20
//@ args: -DB
//@ expect: compile-ok
//@ skip(gcc): GCC matches against the first declaration's constraints rather than the most recent declaration's
char f(int);
template <class T> struct P { static constexpr int v = 0; };
template <class T> requires (sizeof(f(T())) == 1) struct P<T*>;
#ifdef B
long f(long);
#endif
template <class T> requires (sizeof(f(T())) == 1) struct P<T*> { static constexpr int v = 1; };
#ifdef B
static_assert(P<long*>::v == 0);
static_assert(P<int*>::v == 1);
#else
static_assert(P<long*>::v == 1);
#endif

// Reverse direction: first declaration unsatisfied, later definition satisfied.
long g(long);
template <class T> struct Q { static constexpr int v = 0; };
template <class T> requires (sizeof(g(T())) == 1) struct Q<T*>;
char g(int);
template <class T> requires (sizeof(g(T())) == 1) struct Q<T*> { static constexpr int v = 1; };
static_assert(Q<int*>::v == 1);
static_assert(Q<long*>::v == 0);

// Redeclaration after definition updates the active head while keeping the body.
char h(int);
template <class T> struct R { static constexpr int v = 0; };
template <class T> requires (sizeof(h(T())) == 1) struct R<T*> { static constexpr int v = 1; };
long h(long);
template <class T> requires (sizeof(h(T())) == 1) struct R<T*>;
static_assert(R<long*>::v == 0);
static_assert(R<int*>::v == 1);
