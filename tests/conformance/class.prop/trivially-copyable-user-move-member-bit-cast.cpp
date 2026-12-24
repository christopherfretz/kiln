// WP-6272: `T` has no eligible copy or move member, because its copy
// constructor is defaulted as deleted (trivially-copyable-user-move-member.cpp).
// g++ 13, 14 and 16.1 refuse the cast in their own words.
//@ skip(clang): clang says that T is trivially copyable
//@ skip(gcc): other words
//@ expect: compile-fail
//@ strict-diags
//@ args: -Wno-defaulted-function-deleted
//@ diag: 13:31 error "source type must be trivially copyable"
struct X { int i; X() = default; X(X &&); X &operator=(X &&); };
struct T { X m; T(const T &) = default; };

int cast(const T &t) { return __builtin_bit_cast(int, t); }
