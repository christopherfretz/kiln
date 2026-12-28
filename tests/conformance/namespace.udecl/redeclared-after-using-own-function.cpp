// [over.match.viable]/2.3, [over.match.best]: a scope has a using-declaration
// of m(int, int) and a function m(int) of its own. With a default argument
// for m(int, int) both are viable for `m(0)`, neither hides the other
// ([namespace.udecl]/14: the parameter lists differ) and neither is better:
// ambiguous, whether the default argument is there before the
// using-declaration (Before) or a redeclaration adds it (After). clang 22 and
// 19 reject the first class and accept the second and the namespace; GCC 16.1
// rejects all three, GCC 13 and 14 the namespace only. A call of the
// namespace's function in a template is bound at the definition and ambiguous
// as well; a class member's there is not (redeclared-after-using-second-run.cpp;
// WP-5941).
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang does not see the default argument a redeclaration adds
//@ diag: 44:10 error "call to member function 'm' is ambiguous"
//@ diag: 32:17 note "candidate function"
//@ diag: 33:39 note "candidate function"
//@ diag: 45:9 error "call to member function 'm' is ambiguous"
//@ diag: 35:38 note "candidate function"
//@ diag: 36:9 note "candidate function"
//@ diag: 46:14 error "call to 'm' is ambiguous"
//@ diag: 38:31 note "candidate function"
//@ diag: 40:19 note "candidate function"
//@ diag: 49:48 error "call to 'm' is ambiguous"
//@ diag: 38:31 note "candidate function"
//@ diag: 40:19 note "candidate function"
//@ diag: 50:60 error "call to 'm' is ambiguous"
//@ diag: 51:36 note "in instantiation of function template specialization 'in_template_dependent<int>' requested here"
//@ diag: 38:31 note "candidate function"
//@ diag: 40:19 note "candidate function"
// clang-format off
struct B0 { int m(int, int = 5); };
struct Before : B0 { using B0::m; int m(int); };
struct B1 { int m(int, int); };
struct After : B1 { using B1::m; int m(int); };
int B1::m(int, int b = 5) { return b; }
namespace p { int m(int, int); }
namespace x { using p::m; int m(int); }
int before = x::m(0); // The default argument is not there yet.
namespace p { int m(int, int b = 5) { return b; } }

int call(Before b, After a) {
  int r = 0;
  r += b.m(0);
  r = a.m(0);
  return r + x::m(0);
}

template <class T> int in_template(T) { return x::m(0); }
template <class T> int in_template_dependent(T t) { return x::m(t); }
int instantiate = in_template(0) + in_template_dependent(0);
