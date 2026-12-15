// [basic.contract.eval], [dcl.contract.res]: the postcondition of a generic
// lambda in a template reads the deduced result after the body runs.
//@ expect: run
//@ std: c++26
//@ args: -fcontract-evaluation-semantic=enforce
//@ skip(clang): clang 22 does not implement P2900 contracts
//@ exit: 7
//@ stdout: pre
//@ stdout: body
//@ stdout: handler 2 1
//@ stdout: terminate
#include <contracts>
#include <cstdio>
#include <cstdlib>
#include <exception>

struct Value { int value; };
bool valid(Value v) {
  std::puts("pre");
  return v.value > 0;
}
void handle_contract_violation(const std::contracts::contract_violation& v) {
  std::printf("handler %d %d\n", int(v.kind()), int(v.is_terminating()));
}

template<class T> int invoke(T t) {
  return []<class U>(const U u) pre(valid(T{u.value})) post(r: r == u.value) {
    std::puts("body");
    return u.value - 1;
  }(t);
}
int main() {
  std::set_terminate([] {
    std::puts("terminate");
    std::fflush(stdout);
    std::_Exit(7);
  });
  return invoke(Value{2});
}
