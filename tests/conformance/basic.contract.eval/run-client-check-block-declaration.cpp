//@ expect: run
//@ args: -fcontract-evaluation-semantic=observe -fcontracts-client-check=pre
//@ unit: Inputs/client-check-block-declaration-tu2.cpp
//@ skip(clang): clang 22 does not implement P2900 contracts
//@ stdout: pre 'x > 5'
//@ stdout: pre 'x > 6'
//@ stdout: 1 2
// [dcl.contract.func], [temp.inst]/3: the assertions of a block-scope function
// declaration in a template are instantiated with it, for the caller's check, though
// no definition is instantiated through such a declaration (WP-6270). GCC 16.1 fails
// on the dependent parameter ("could not convert"), so the output is kiln's own.
#include <contracts>
#include <cstdio>
void handle_contract_violation(const std::contracts::contract_violation &v) {
  std::printf("pre '%s'\n", v.comment());
}
template <class T> int in_function(T t) { int p(T x) pre(x > 5); return p(t); }
template <class T> struct Q {
  int in_member(T t) { int q(T x) pre(x > 6); return q(t); }
};
int main() {
  int a = in_function(1), b = Q<int>().in_member(2);
  std::printf("%d %d\n", a, b);
}
