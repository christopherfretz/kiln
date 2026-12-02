// A dependent template name written in member templates (spec/ast.md
// §18.9.4, WP-3919): each declaration finds its own occurrence from its
// decl-specifiers, though another declaration's lies nearer to its
// declarator-id; a row keyed by the class for each, none chosen by
// distance.
//@ written-refs: spec-redecl-template-names.refs
//@ args: -fkiln-written-refs
//@ std: c++20
struct A { template <class> struct Z {}; };
template <template <class> class TT> struct H {};
template <class T> struct C {
  template <class U> static H<T::template Z>                                                                                                                        v1; template <class U> static H<T::template Z> v2;
  template <class U> void f(U, H<T::template Z>);
};
int u() { C<A> c; c.f(1, H<A::Z>{}); return 0; }
