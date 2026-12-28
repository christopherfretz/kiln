// [support.srcloc.cons]/2, [meta.const.eval], [basic.contract.eval],
// spec/ast.md §5.8 "Position" (WP-5556): a builtin written directly in an
// immediate invocation of a default member initializer has its own place,
// also where the invocation is evaluated again: a contract violation under
// observe keeps sema from storing its value, and code generation has
// folded the __builtin_is_within_lifetime around it for the use before.
//@ expect: run
//@ std: c++26
//@ args: -fcontract-evaluation-semantic=observe
//@ requires: clang>=22
//@ skip(clang): clang 22 does not implement P2900 contracts
//@ stdout: 1
extern "C" int printf(const char *, ...);
union U { int a; char b; };
struct D { int x; U y; };
constexpr D d{1, {.b = 1}};
consteval const int *pick(bool first) {
  contract_assert(false);
  return first ? &d.x : &d.y.a;
}
struct S { bool a = __builtin_is_within_lifetime(pick(__builtin_LINE() < 50)); };
#line 100
int main() {
  S s{};
  printf("%d\n", s.a);
}
