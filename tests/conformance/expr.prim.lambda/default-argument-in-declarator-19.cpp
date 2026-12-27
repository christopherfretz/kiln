// [expr.context], [temp.deduct.general] (WP-6759). The lambda default
// argument in a function template's declarator warns once at parse time
// before clang 22 and only on substitution from clang 22 on. A local class
// in a lambda's return type warns before clang 22, even in a template.
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wall -Wno-unused
//@ strict-diags
//@ requires: clang<22
//@ diag: 21:53 warning "indirection of non-volatile null pointer will be deleted, not trap"
//@ diag: 21:53 note "consider using __builtin_trap() or qualifying pointer with 'volatile'"
//@ diag: 23:58 warning "indirection of non-volatile null pointer will be deleted, not trap"
//@ diag: 23:58 note "consider using __builtin_trap() or qualifying pointer with 'volatile'"
//@ diag: 24:59 warning "indirection of non-volatile null pointer will be deleted, not trap"
//@ diag: 24:59 note "consider using __builtin_trap() or qualifying pointer with 'volatile'"
//@ diag: 28:32 warning "division by zero is undefined"
//@ diag: 39:28 warning "indirection of non-volatile null pointer will be deleted, not trap"
//@ diag: 39:28 note "consider using __builtin_trap() or qualifying pointer with 'volatile'"
//@ diag: 39:28 warning "indirection of non-volatile null pointer will be deleted, not trap"
//@ diag: 39:28 note "consider using __builtin_trap() or qualifying pointer with 'volatile'"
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

// Explicit substitution also keeps just the original warning.
int another = q<long>(0);

// The inner lambda belongs to the outer call operator. Rebuilding
// that operator warns again, as it does in clang 19.
template <class T> auto nested(T) -> decltype([](int)
    -> decltype([](int i = *(int *)nullptr) { return i; }(), 1) { return 1; }(0), 1) {
  return 1;
}
int inner = nested(0);
