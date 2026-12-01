// The [over.match.oper]/4 (P2468) searches for `operator!=` on operator
// rows (spec/ast.md §18.13.10): an `operator==` candidate of a reversed
// (`y == x`) or rewritten (`x == y` for `x != y`) form is a rewrite target
// only if a search for `operator!=` in its scope finds no corresponding
// function. `p`'s reversed `R::operator==` makes `R` a searched scope
// (declaring `bool operator!=(A, B)` in `R` would make `b == a`
// ill-formed); `t`'s `!=` is rewritten to the reversed member
// `N::B::operator==`, so the search runs in `N::B` (declaring
// `B::operator!=(const A&)` would make `a != b` ill-formed); in `q` the
// search in `S` finds `S::operator!=`, which keeps the reversed
// `S::operator==(C, D)` out.
//@ written-refs: operators-search-rewrite-target.refs
namespace R {
struct A {};
struct B {};
bool operator==(A, B);
} // namespace R
bool p(R::A a, R::B b) { return b == a; }
namespace N {
struct A {};
struct B {
  bool operator==(const A &) const;
};
} // namespace N
bool t(N::A a, N::B b) { return a != b; }
namespace S {
struct C {};
struct D {};
bool operator==(C, D);
bool operator!=(C, D);
bool operator==(D, C);
} // namespace S
bool q(S::C c, S::D d) { return d == c; }
