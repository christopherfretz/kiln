// [over.match.viable]/2, /4, [dcl.spec.auto.general]/11, [dcl.fct.def.delete]/2:
// an unqualified (ADL-eligible) call with a sole candidate runs overload
// resolution when the candidate is arity-non-viable, has an undeduced return
// type, or is deleted: non-viable calls report 'no matching function' before
// use checks (deduced return type, deletion, deprecation, body instantiation).
// Viable calls proceed to the use check; qualified calls take the direct path.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 39:11 error "no matching function for call to 'f'"
//@ diag: 34:6 note "candidate function not viable: requires 2 arguments, but 1 was provided"
//@ diag: 40:11 error "no matching function for call to 'f1'"
//@ diag: 35:6 note "candidate function not viable: requires 1 argument, but 2 were provided"
//@ diag: 41:11 error "no matching function for call to 'fp'"
//@ diag: 36:6 note "candidate function not viable: no known conversion from 'int' to 'int *' for 2nd argument"
//@ diag: 42:11 error "function 'f' with deduced return type cannot be used before it is defined"
//@ diag: 34:6 note "'f' declared here"
//@ diag: 45:11 error "no matching function for call to 'g'"
//@ diag: 44:6 note "candidate function not viable: requires 2 arguments, but 1 was provided"
//@ diag: 46:11 error "function 'g' with deduced return type cannot be used before it is defined"
//@ diag: 44:6 note "'g' declared here"
//@ diag: 49:16 error "function 'q' with deduced return type cannot be used before it is defined"
//@ diag: 48:22 note "'q' declared here"
//@ diag: 52:10 error "no matching function for call to 'del'"
//@ diag: 51:5 note "candidate function not viable: requires 2 arguments, but 1 was provided"
//@ diag: 53:10 error "call to deleted function 'del'"
//@ diag: 51:5 note "candidate function has been explicitly deleted"
//@ diag: 56:11 error "no matching function for call to 'dep'"
//@ diag: 55:20 note "candidate function not viable: requires 2 arguments, but 1 was provided"
//@ diag: 59:12 error "no matching function for call to 'probe'"
//@ diag: 58:25 note "candidate template ignored: substitution failure [with T = n::K]: no matching function for call to 'f'"
namespace n {
struct K {};
auto f(const K &, int);
auto f1(const K &);
auto fp(const K &, int *);
} // namespace n

auto x1 = f(n::K{});
auto x2 = f1(n::K{}, 1);
auto x3 = fp(n::K{}, 1);
auto x4 = f(n::K{}, 1);

auto g(int, int);
auto x5 = g(1);
auto x6 = g(1, 2);

namespace qns { auto q(int, int); }
auto x7 = qns::q(1);

int del(int, int) = delete;
int x8 = del(1);
int x9 = del(1, 2);

[[deprecated]] int dep(int, int);
int x10 = dep(1);

template <class T> auto probe(T t) -> decltype(f(t));
auto x11 = probe(n::K{});
