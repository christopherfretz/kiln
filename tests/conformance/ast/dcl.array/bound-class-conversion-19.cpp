//@ expect: ast
//@ std: c++20
//@ requires: clang<22
// [dcl.array]/1, [expr.new]/8: class-type bounds undergo user-defined
// conversion (ImplicitCastExpr <UserDefinedConversion> / CXXMemberCallExpr).
struct CI { constexpr operator int() const { return 2; } };
struct RunCI { operator int() const; };
int ca[CI{}];
struct BF { int x : CI{}; };
enum E { ev = CI{} };
void f() {
  auto p1 = new int[CI{}];
  auto p2 = new int[RunCI{}];
  auto p3 = new int[RunCI{}][CI{}];
}
