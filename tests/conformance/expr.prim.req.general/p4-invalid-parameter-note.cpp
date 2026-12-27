//@ expect: compile-fail
//@ std: c++20
//@ diag: 9:15 error "static assertion failed"
//@ diag: 8:43 note "because 't' would be invalid: argument may not have 'void' type"
//@ diag: 11:15 error "static assertion failed"
//@ diag: 10:49 note "because 'u' would be invalid: argument may not have 'void' type"
// The note for an invalid parameter names it (WP-6276).
template <class T> concept C = requires(T t) { 1; };
static_assert(C<void>);
template <class... T> concept P = requires(T... u) { 1; };
static_assert(P<int, void>);
