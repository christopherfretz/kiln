// WP-4543: [dcl.meaning]/3. Point an alias-template note to its using keyword.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 9:126 warning "extra qualification on member 'A'"
//@ diag: 9:126 error "redefinition of 'A' as different kind of symbol"
//@ diag: 9:33 note "previous definition is here"

namespace N { template<class T> using A = T; inline namespace I { template<class T> extern int A; } template<class T> int N::A = 7; }
