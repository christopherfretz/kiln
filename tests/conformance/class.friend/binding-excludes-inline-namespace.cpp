// An inline namespace member is outside the unqualified friend redeclaration scope.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 9:63 error "'q' is a private member"
//@ diag: 8:44 note "declared private here"
namespace N { struct C; inline namespace I { int f(C &); }
struct C { friend int f(C &); private: int q = 1; };
inline namespace I { inline int f(C &c) { return requires { c.q; } ? 1 : 3; } } }
int main() { N::C c; return N::I::f(c); }
