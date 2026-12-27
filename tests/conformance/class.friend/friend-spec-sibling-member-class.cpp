// [class.friend]/9: a friend declaration in one member class of a class
// template that names a private member template's specialization of another
// one is accepted, at the definition and in each instantiation: no access is
// asked for to a member of a class that depends on a template parameter
// (deviation, docs/status/deviations.md; clang 19/22 and GCC 13 reject it in
// the instantiation, GCC 14/16.1 accept; the check is WP-6069). WP-5928.
//@ args: -std=c++20
//@ strict-diags
//@ skip(clang): clang rejects the friend for access when W<char> is instantiated
template<class T> struct W { class M { template<class V> int m(V); }; struct K { friend int M::m(int); }; K k; };
W<char> w;
