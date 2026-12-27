// [class.access]/5, [class.base.init]: the temporary that the mem-initializer
// of a reference member makes is not the member, so its access error does not
// say "field of type".
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang gives the same error and one more, for the reference member that binds a temporary
//@ diag: 11:32 error "calling a private constructor of class 'P'"
//@ diag: 10:11 note "implicitly declared private here"
class P { P(int); public: P(char *); };
struct H { const P &r; H() : r(1) {} };
