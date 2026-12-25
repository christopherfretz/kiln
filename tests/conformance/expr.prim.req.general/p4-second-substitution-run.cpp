// [expr.prim.req.general]/4: a requires-expression in a generic lambda of a
// function template is substituted twice. The second substitution starts from
// the parameter's type as declared, "array of U" (WP-6276).
//@ expect: run
//@ std: c++20
//@ stdout: 1
extern "C" int printf(const char *, ...);
template <class T> int f() {
  auto l = []<class U>(U *, T) { return requires(T t, U v[]) { 1; } ? 1 : 0; };
  return l((void *)0, T{}) * 10 + l((int *)0, T{});
}
int main() { printf("%d\n", f<int>()); }
