// WP-4794 ([temp.deduct]): a `SpecMiss` recorded during keyed function-template
// deduction is classed `frame=keyless-frame` when substitution keys are off
// (`-fkiln-written-refs`) and promoted to `frame=instantiation` when keys are
// on (`-fkiln-written-ref-keys`, spec/ast.md §18.9.4, §18.14.8).
//@ written-refs: spec-miss-keyed-deduction.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
struct S { struct X { int m; }; };
template<class T> int k(decltype([] { return requires(typename T::X p) { p.m; }; }()) = {}) {
  typename T::X o{};
  return o.m;
}
int r = k<S>();
