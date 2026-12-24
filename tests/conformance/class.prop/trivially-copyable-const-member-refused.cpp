// WP-6272. Programs that the wording allows and that clang 22 and 19 and kiln
// refuse, because `C` is not trivially copyable for them
// (trivially-copyable-const-member.cpp, docs/status/deviations.md). g++ 13, 14
// and 16.1 accept them. The same holds for std::atomic<C> up to C++17. A
// struct with a `const std::string_view` member is such a class.
//@ skip(gcc): g++ follows the wording here
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:25 error "address argument to atomic operation must be a pointer to a trivially-copyable type ('C *' invalid)"
//@ diag: 14:31 error "source type must be trivially copyable"
struct E { int i; };
struct C { const E e; };
void load(C *a, C *b) { __atomic_load(a, b, 0); }
int cast(const C &c) { return __builtin_bit_cast(int, c); }
