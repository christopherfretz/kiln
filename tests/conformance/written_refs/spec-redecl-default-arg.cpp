// A default template argument inherited by a later declaration
// (spec/sema-templates.md §5.8, spec/ast.md §18.9.4, WP-3919): the
// definition has no default, so its use substitutes the one written on
// the forward declaration, whose occurrence after the `=` gets the row,
// keyed by the template, though another occurrence lies nearer.
//@ written-refs: spec-redecl-default-arg.refs
//@ args: -fkiln-written-refs
//@ std: c++20
struct Clk { using duration = int; };
template <class C, class D = typename C::duration> class TP;
template <class C> struct U { typename C::duration x; };
template <class C, class D> class TP { D d; };
TP<Clk> t;
U<Clk> u;
