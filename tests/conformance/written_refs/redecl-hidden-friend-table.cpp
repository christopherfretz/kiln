// WP-6391 (spec/ast.md §18.16.4, [class.friend]/11, [temp.friend]/1): which of several friend
// declarations a qualified friend declaration has its route to. It is the one the namespace's
// lookup table holds. A friend in a class template takes that entry when the class is
// instantiated, so the row in H has the route to the friend in X and the row in I the one to the
// friend in B. The call has a route to both friends from the start: argument-dependent lookup
// does not read that entry.
//@ written-refs: redecl-hidden-friend-table.refs
//@ std: c++20
namespace q {
class X { int v; friend void f(X &); };
template <class U> class B { friend void f(X &); };
}  // namespace q
class H { friend void q::f(q::X &); };
void u(q::X &x) { f(x); }
template class q::B<int>;
class I { friend void q::f(q::X &); };
