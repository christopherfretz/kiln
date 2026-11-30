// [temp.deduct.call]/1, [temp.deduct.type]/5: a braced-init-list argument
// deduces from each element against `P'` of `std::initializer_list<P'>`; a
// pack expansion `P'` (`std::initializer_list<B...>`) deduces nothing (clang's
// `DeduceTemplateArgumentsByTypeMatch` does no deduction for a pack
// expansion), so `B` is the empty pack, `std::initializer_list<>` is a
// substitution failure and the candidate is not viable (clang 19/22 and GCC
// reject). Explicit arguments still make it viable. Reduced from GCC
// g++.dg/cpp0x/initlist91.C. WP-3846.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 20:3 error "no matching constructor for initialization of 'A'"
//@ diag: 18:8 note "candidate constructor (the implicit copy constructor) not viable: no known conversion from 'int' to 'const A' for 1st argument"
//@ diag: 18:8 note "candidate constructor (the implicit move constructor) not viable: no known conversion from 'int' to 'A' for 1st argument"
//@ diag: 18:37 note "candidate template ignored: could not match 'std::initializer_list<B...>' against 'int'"
//@ diag: 21:9 error "no matching function for call to 'f'"
//@ diag: 19:30 note "candidate template ignored: substitution failure [with B = <>]: too few template arguments for class template 'initializer_list'"
#include <initializer_list>
struct A { template <typename... B> A(std::initializer_list<B...>); };
template <typename... B> int f(std::initializer_list<B...>);
A a{0};
int i = f({0});
int j = f<int>({0, 1});
