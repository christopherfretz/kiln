// [basic.contract.eval], [dcl.contract.func]: the instantiated and ordinary
// lambda evaluate their predicates in the same order. A failing first
// precondition calls the handler before any later predicate or the body.
//@ expect: run
//@ std: c++26
//@ skip(clang): clang 22 does not implement P2900 contracts
//@ exit: 7
//@ stdout: 12345 = 3
//@ stdout: 12345 = 3
//@ stdout: 678 = 12
//@ stdout: 1 handler 1 1
//@ stdout: terminate
#include <contracts>
#include <cstdio>
#include <cstdlib>
#include <exception>

struct Value { int value; };
constexpr bool valid(Value x) { return x.value > 0; }

bool step(int n, bool ok = true) {
  std::printf("%d", n);
  return ok;
}
void handle_contract_violation(const std::contracts::contract_violation& v) {
  std::printf(" handler %d %d\n", int(v.kind()), int(v.is_terminating()));
}

template<class T> int invoke(T t) {
  auto lambda = [](const T u) pre(step(1, valid(u))) pre(step(2))
    post(r: step(4, r == u.value + 1)) post(r: step(5, r > 0)) {
    step(3);
    return u.value + 1;
  };
  return lambda(t);
}

template<class T> struct Owner {
  int member = [](const T x) pre(step(6, valid(x))) { return x.value; }(T{7});
  int invoke(T t) {
    return [](T x) {
      return []<class U>(const U y) pre(step(7, valid(T{y.value})))
        post(r: step(8, r == y.value)) { return y.value; }(x);
    }(t) + member;
  }
};

template<class T> concept Checked = requires (T t) {
  [](const T x) pre(valid(x)) post(r: r > 0) { return x.value; }(t);
};
static_assert(Checked<Value>);

int main() {
  std::set_terminate([] {
    std::puts("terminate");
    std::fflush(stdout);
    std::_Exit(7);
  });
  auto ordinary = [](const int u) pre(step(1, u > 0)) pre(step(2))
    post(r: step(4, r == u + 1)) post(r: step(5, r > 0)) {
    step(3);
    return u + 1;
  };
  std::printf(" = %d\n", ordinary(2));
  std::printf(" = %d\n", invoke(Value{2}));
  std::printf(" = %d\n", Owner<Value>{}.invoke(Value{5}));
  return invoke(Value{-1});
}
