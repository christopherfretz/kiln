// [dcl.ambig.res]/1, [temp.expl.spec]/1: after a failed pre-annotated scope
// during parameter-vs-initializer or `new (...)` disambiguation, recovery must
// keep scanning the remaining tokens instead of committing immediately to a
// function declarator, emitting a single diagnostic per ill-formed scope
// without spurious follow-on "expected parameter declarator" / "expected ')'"
// or "excess elements in scalar initializer" errors.
// WP-4198.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 43:7 error "implicit instantiation of undefined template 'Inc<1>'"
//@ diag: 35:22 note "template is declared here"
//@ diag: 44:7 error "implicit instantiation of undefined template 'Inc<1>'"
//@ diag: 35:22 note "template is declared here"
//@ diag: 45:7 error "implicit instantiation of undefined template 'Inc<1>'"
//@ diag: 35:22 note "template is declared here"
//@ diag: 46:7 error "implicit instantiation of undefined template 'Inc<1>'"
//@ diag: 35:22 note "template is declared here"
//@ diag: 47:7 error "implicit instantiation of undefined template 'Inc<1>'"
//@ diag: 35:22 note "template is declared here"
//@ diag: 48:7 error "implicit instantiation of undefined template 'Inc<1>'"
//@ diag: 35:22 note "template is declared here"
//@ diag: 48:6 warning "parentheses were disambiguated as a function declaration"
//@ diag: 48:7 note "add a pair of parentheses to declare a variable"
//@ diag: 49:16 error "implicit instantiation of undefined template 'Inc<1>'"
//@ diag: 35:22 note "template is declared here"
//@ diag: 50:9 error "implicit instantiation of undefined template 'Inc<1>'"
//@ diag: 35:22 note "template is declared here"
//@ diag: 51:14 error "implicit instantiation of undefined template 'Inc<1>'"
//@ diag: 35:22 note "template is declared here"
//@ diag: 52:14 error "implicit instantiation of undefined template 'Inc<1>'"
//@ diag: 35:22 note "template is declared here"
//@ diag: 53:9 error "use of undeclared identifier 'undeclared_arg'"

template<int> struct Inc;
struct S { S(int); S(int, int); };
void* operator new(decltype(sizeof(0)), int);

template<int N> struct O { struct Regular; };
template<> struct O<1>::Regular { static const int name = 1; };

void g() {
  S a(Inc<0 + 1>::x, 1);
  S b(Inc<1>::x, 1);
  S c(Inc<0 + 1>::x + 1);
  S d(Inc<0 + 1>::x * 2);
  S e(Inc<0 + 1>::x, int);
  S f(Inc<0 + 1>::x);
  S h(decltype(Inc<0 + 1>{})::x, 1);
  int k(Inc<0 + 1>::x, 1);
  (void)new (Inc<0 + 1>::x)(1);
  (void)new (Inc<0 + 1>::x) int(1);
  S m(O<undeclared_arg>::Regular::name, 1);
}
