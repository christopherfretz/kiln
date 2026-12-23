// [temp.constr.atomic]/3: a limit of kiln, not of the language (the program is
// valid; g++ 14.2 and 16.1 compile it). The constraint of the lambda in the
// member template's signature names `U`, in an expression nested deeper than
// kiln looks, so kiln checks it before `U` is known. That must be an error: to
// leave the constraint unchecked would accept a false one (WP-5697).
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): the limit is kiln's; clang 22 accepts the program, clang 19 calls the constraint a non-constant expression
//@ diag: 13:67 error "is still value-dependent after substitution with concrete arguments"
#define ZEROS +0 + 0 + 0 + 0 + 0 + 0 + 0 + 0 + 0 + 0
#define ZEROS100 ZEROS ZEROS ZEROS ZEROS ZEROS ZEROS ZEROS ZEROS ZEROS ZEROS
template <class T> struct S {
  template <class U> static auto f(U u) -> decltype([]() requires((sizeof(U) ZEROS100 ZEROS100 ZEROS100) == 1) { return U(); }()) { return u; }
};
int main() { return S<int>::f('a') != 'a'; }
