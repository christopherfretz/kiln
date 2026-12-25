// A lookup finds the using-declaration and, by argument-dependent lookup
// or a using-directive, a friend redeclaration in the same namespace: both
// are the declarations of one scope, and the notes name the one that is no
// friend, as in clang 22 and 19 (WP-5941).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 25:9 error "no matching function for call to 'f'"
//@ diag: 14:5 note "candidate function not viable: requires 2 arguments, but 1 was provided"
//@ diag: 28:9 error "no matching function for call to 'g'"
//@ diag: 15:5 note "candidate function not viable: requires 2 arguments, but 1 was provided"
// clang-format off
namespace p {
struct T {};
int f(T, int);
int g(int, int);
}
using p::f;
using p::g;
namespace p {
struct X {
  friend int f(T, int);
  friend int g(int, int);
};
}
int a = f(p::T{});
namespace u {
using namespace p;
int b = g(0);
}
