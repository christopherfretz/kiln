// [dcl.type.class.deduct], [temp.over.link]: `decltype(A(t))` and
// `decltype(K(t))` (and `decltype(new A(t))` vs `decltype(new K(t))`)
// declare distinct function template overloads, not redeclarations of the
// same template; an unqualified call is therefore ambiguous.
// Verified against clang++-19, clang++-22, g++, g++-16.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 26:9 error "call to 'g_cast' is ambiguous"
//@ diag: 19:25 note "candidate function [with T = int]"
//@ diag: 20:25 note "candidate function [with T = int]"
//@ diag: 27:9 error "call to 'g_new' is ambiguous"
//@ diag: 22:25 note "candidate function [with T = int]"
//@ diag: 23:25 note "candidate function [with T = int]"

template <class T> struct A { A(T); };
template <class T> struct K { K(T); };

template <class T> auto g_cast(T t) -> decltype(A(t));
template <class T> auto g_cast(T t) -> decltype(K(t));

template <class T> auto g_new(T t) -> decltype(new A(t));
template <class T> auto g_new(T t) -> decltype(new K(t));

void use() {
  (void)g_cast(1);
  (void)g_new(1);
}
