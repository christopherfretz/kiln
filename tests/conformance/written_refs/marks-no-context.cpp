// Entries without a lookup-time mark (spec/ast.md §18.16.1, WP-3918): a
// label is not looked up ([stmt.label]), and a dependent member name or a
// name qualified by a dependent type is looked up only at the
// instantiation ([temp.dep.type]/6): `mark=none`. A designator's member
// search and an overloaded operator's lookup note their own marks.
//@ written-refs: marks-no-context.refs
//@ args: -fkiln-written-ref-marks
struct P { int x; P operator+(P) const; };
template <class T> int dep(T t) { return t.m + T::n; }
int lab() {
  goto done;
done:
  return 0;
}
P p = {.x = 1};
P q = p + p;
