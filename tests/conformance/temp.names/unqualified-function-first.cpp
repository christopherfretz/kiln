// [temp.names] Ordinary lookup finds the function template first.
//@ expect: compile-fail
//@ args: -std=gnu++23
//@ skip(clang): clang reports ambiguity at both uses of Item
//@ strict-diags
//@ diag: 14:12 error "expected class name"
//@ diag: 15:8 error "explicit specialization of non-template struct 'Item'"
//@ diag: 15:8 error "template 'Item' cannot be referenced with the 'struct' specifier"
//@ diag: 11:43 note "declared here"

namespace acme { template<class T> struct Item {}; }
template<class T> int Item(T);
using namespace acme;
struct E : Item<int> {};
struct Item<int> y;
