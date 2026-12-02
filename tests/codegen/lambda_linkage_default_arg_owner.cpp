// [basic.link]/15, [expr.prim.lambda.closure]/2 (clang
// `getLVForClosureType` with a `ParmVarDecl` context; WP-3942): a lambda
// in a default argument of a member function declared in its class is
// numbered per parameter and takes the function's linkage, also when the
// function is defined out of line and so is not inline:
// `_ZZN2DA1fEiEd_NKUlvE_clEv` is `linkonce_odr`, as clang emits it, not
// `internal`. A member function template's specialization formed after
// the template's out-of-line definition is formed from that declaration
// (clang `TemplateDeclInstantiator::VisitCXXMethodDecl` keeps its lexical
// context), so its default argument is not one in a class definition and
// the closure is the unnumbered, internal `$_0`
// (`_ZZN2DM1fIiEEiiENK3$_0clEv`); with a TU-local argument too.
template <class T> int g(T t) { return t(); }
namespace { struct X {}; }
struct DA { static int f(int x = g([] { return 7; })); };
int DA::f(int x) { return x; }
struct DM { template <class T> static int f(int x = g([] { return 8; })); };
template <class T> int DM::f(int x) { return x; }
int use() { return DA::f() + DM::f<int>() + DM::f<X>(); }
