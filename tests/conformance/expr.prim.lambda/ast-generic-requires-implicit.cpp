//@ expect: ast
//@ ast-implicit
//@ ast-filter: gfun
// [expr.prim.lambda.closure]/9: a captureless generic lambda's trailing
// requires-clause is attached to the conversion function template's
// CXXConversionDecl, not to the static invoker __invoke (WP-3718).
template <class U> concept Big = sizeof(U) > 100;
void gfun() {
  auto l = []<class U>(U u) requires Big<U> { return u; };
}
