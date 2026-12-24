// WP-6272. __builtin_clear_padding takes a trivially copyable class, by the
// same answer as __is_trivially_copyable, so kiln refuses a class with a
// `const` member of class type here too. The wording and g++ allow it, and
// clang 22 and 19, which decide the answer, do not have this builtin.
//@ skip(clang): no __builtin_clear_padding
//@ skip(gcc): g++ follows the wording here
//@ expect: compile-fail
//@ strict-diags
//@ diag: 12:46 error "argument 1 in call to function '__builtin_clear_padding' has pointer to a non-trivially-copyable type"
struct E { char c; int i; };
struct C { const E e; };
void refused(C *p) { __builtin_clear_padding(p); }
void taken(E *p) { __builtin_clear_padding(p); }
