// [support.contract.violation], [cpp.replace.general], spec/ast.md §5.8
// "Position" (WP-5556): the location of a contract assertion written in a
// macro invocation is where the outermost invocation STARTS, as GCC 16.1
// gives it. (The clang source-location builtins take the invocation's
// last token: support.srcloc/macro-end-table-run.cpp.)
//@ expect: run
//@ args: -fcontract-evaluation-semantic=observe --gcc-toolchain=%{gcc_toolchain}
//@ skip(clang): clang does not implement P2900 contracts
//@ oracle: gcc
//@ stdout: a0
//@ stdout: 38:13 void a0() 'n == 1'
//@ stdout: a1
//@ stdout: 40:3 void a1() 'n == 1'
//@ stdout: a2
//@ stdout: 45:3 void a2() 'n == 1'
//@ stdout: a3
//@ stdout: 51:3 void a3() 'n == 1'
//@ stdout: a4
//@ stdout: 56:3 void a4() 'n == 1'
//@ stdout: p1
//@ stdout: 60:16 void p1(int) 'x == 1'
//@ stdout: p2
//@ stdout: 64:15 int p2(int) 'r == 1'
//@ stdout: p3
//@ stdout: 68:1 void p3(int) 'x == 1'
//@ stdout: a5
//@ stdout: 74:3 void a5() 'n == 1'
#include <contracts>
#include <cstdio>
#define ID(...) __VA_ARGS__
#define HEAD ID(
#define BODY(x) contract_assert(x)
void handle_contract_violation(const std::contracts::contract_violation &v) {
  auto l = v.location();
  std::printf("%u:%u %s '%s'\n", (unsigned)l.line(), (unsigned)l.column(), l.function_name(), v.comment());
}
int n = 0;
void a0() { contract_assert(n == 1); }
void a1() {
  ID(
      contract_assert(n == 1);
  )
}
void a2() {
  ID( ID(
      contract_assert(n == 1)
    )
  );
}
void a3() {
  BODY(
      n == 1
  );
}
void a4() {
  HEAD
      contract_assert(n == 1);
  )
}
void p1(int x) ID(
    pre(x == 1)
  )
{}
int p2(int x) ID(
    post(r : r == 1)
  )
{ return x; }
ID(
  void p3(int x)
     pre(x == 1)
  {}
)
void a5() {
  contract_assert(
    ID( n == 1
    ) );
}
int main() {
  std::puts("a0"); a0(); std::puts("a1"); a1(); std::puts("a2"); a2(); std::puts("a3"); a3(); std::puts("a4"); a4();
  std::puts("p1"); p1(0); std::puts("p2"); p2(0); std::puts("p3"); p3(0); std::puts("a5"); a5();
}
