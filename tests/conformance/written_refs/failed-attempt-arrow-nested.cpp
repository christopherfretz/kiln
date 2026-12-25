// The class a `->` leads to is instantiated while the member access is rebuilt,
// after the `->` was applied to its object: the expressions in that class are
// substituted in between and must not take the note of the outer `->` with them.
// The failed match still has its `(builtin)` row and is certified (g: a static
// member, h: a member of a prvalue). The accesses inside the class have rows of
// their own (WP-6033, WP-5603, spec/ast.md §18.14.12).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-attempt-arrow-nested.refs

struct P { int n; P *self; };
struct Q { int n; Q *self; };
template <class T> struct A { int m[sizeof(T().self->n)]; };
struct F { static A<P> *p; A<Q> *q; };

template <class T, class = void> struct g { static constexpr int v = 1; };
template <class T> struct g<T, decltype(void(T::p->nope))> { static constexpr int v = 2; };
static_assert(g<F>::v == 1);

template <class T, class = void> struct h { static constexpr int v = 1; };
template <class T> struct h<T, decltype(void(T().q->nope))> { static constexpr int v = 2; };
static_assert(h<F>::v == 1);
