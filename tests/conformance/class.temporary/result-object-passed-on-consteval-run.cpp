// [expr.const]/16, [class.temporary]/4: the value of an immediate
// invocation is stored without running the call, so the bind of the call's
// result inside it destroys nothing and the object that receives the value
// still needs its own destruction. Braces and conditional arms of the same
// class do not lose it and do not add a second one (WP-5995). A by-value
// parameter that receives such a value is WP-6013: the text asks for 0/1 in
// the last two lines, kiln and clang never destroy the parameter
// (docs/status/deviations.md).
//@ expect: run
//@ std: c++20
//@ stdout: f(ce()) 0/1
//@ stdout: variable 0/1
//@ stdout: Y{ce()} 0/1
//@ stdout: Y{?:} 1/1
//@ stdout: Y{?:} 0/1
//@ stdout: Y{?:} call 1/1
//@ stdout: Y{?:} call 0/1
//@ stdout: variable ?: 1/1
//@ stdout: variable ?: 0/1
//@ stdout: by value, run-time arm 1/1
//@ stdout: by value, consteval arm 0/0
//@ stdout: v(ce()) 0/0
extern "C" int printf(const char*, ...);
int made, gone;
struct M {
  int v;
  constexpr M(int v) : v(v) { if (!__builtin_is_constant_evaluated()) { ++made; } }
  constexpr M(const M& o) : v(o.v) { if (!__builtin_is_constant_evaluated()) { ++made; } }
  constexpr ~M() { if (!__builtin_is_constant_evaluated()) { ++gone; } }
};
struct Y { M a; };
consteval Y ce() { return Y{M(1)}; }
Y mk() { return Y{M(2)}; }
void f(const Y&) {}
void v(Y) {}
// Objects made and destroyed at run time.
#define T(name, ...) made = gone = 0; { __VA_ARGS__; } printf("%s %d/%d\n", name, made, gone);
int main() {
  T("f(ce())", f(ce()))
  T("variable", Y y = ce())
  T("Y{ce()}", f(Y{ce()}))
  for (int i = 1; i >= 0; --i) { T("Y{?:}", f(Y{i ? Y{M(3)} : ce()})) }
  for (int i = 1; i >= 0; --i) { T("Y{?:} call", f(Y{i ? mk() : ce()})) }
  for (int i = 1; i >= 0; --i) { T("variable ?:", Y y = Y{i ? Y{M(3)} : ce()}) }
  bool k = true;
  T("by value, run-time arm", v({k ? Y{M(3)} : ce()}))
  k = false;
  T("by value, consteval arm", v({k ? Y{M(3)} : ce()}))
  T("v(ce())", v(ce()))
}
