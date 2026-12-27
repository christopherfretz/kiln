// [expr.context], [temp.deduct.general] (WP-6759). The lambda default
// argument in a function template's declarator warns once at parse time
// before clang 22 and only on substitution from clang 22 on. A local class
// in a lambda's return type warns before clang 22, even in a template.
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wall -Wno-unused
//@ strict-diags
//@ requires: clang>=22
//@ diag: 16:53 warning "indirection of non-volatile null pointer will be deleted, not trap"
//@ diag: 17:9 note "while substituting deduced template arguments into function template 'q' [with T = int]"
//@ diag: 16:53 note "consider using __builtin_trap() or qualifying pointer with 'volatile'"
//@ diag: 19:59 warning "indirection of non-volatile null pointer will be deleted, not trap"
//@ diag: 20:9 note "in instantiation of default function argument expression for 'outer<int>' required here"
//@ diag: 19:59 note "consider using __builtin_trap() or qualifying pointer with 'volatile'"
template <class T> auto q(T) -> decltype([](int i = *(int *)nullptr) { return i; }(), 1) { return 1; }
int r = q(0);
template <class T> auto unused(T) -> decltype([](int i = *(int *)nullptr) { return i; }(), 1);
template <class T> int outer(T, int i = sizeof([](int j = *(int *)nullptr) { return j; }())) { return i; }
int o = outer(0);
template <class T> void local(T) {
  auto l = [](int) -> decltype(({
    struct L { int m(int i = 1 / 0) { return i; } };
    1;
  })) { return 1; };
}
