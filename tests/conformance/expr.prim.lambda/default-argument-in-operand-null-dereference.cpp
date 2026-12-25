// [expr.context] (WP-6464): the default argument of a generic lambda inside the default argument
// of another lambda, which stands in an unevaluated operand. The call instantiates it, and only
// that warns, once, as in clang.
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wall -Wextra -Wno-unused
//@ strict-diags
//@ skip(clang): the same warning without the notes on the instantiation
//@ diag: 15:47 warning "indirection of non-volatile null pointer will be deleted, not trap"
//@ diag: 15:47 note "in instantiation of default function argument expression for 'operator()<int>' required here"
//@ diag: 15:77 note "while substituting deduced template arguments into function template 'operator()' [with auto:1 = int]"
//@ diag: 15:47 note "consider using __builtin_trap() or qualifying pointer with 'volatile'"
struct Class {
  int member() {
    return sizeof([](int i = [](auto, int j = *(int *)nullptr) { return j; }(0)) { return i; });
  }
};
