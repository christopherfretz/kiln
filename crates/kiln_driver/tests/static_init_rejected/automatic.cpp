// Automatic `const` variables whose initializer relies on an out-of-range
// enumeration value: constant at compat 19, folded outside a constant context
// at compat 22.
extern "C" int printf(const char *, ...);
enum E { A, B };
constexpr bool ice() { return __builtin_is_constant_evaluated(); }
constexpr int call() { const int n = ice() ? (int)(E)(98 + 1) : 7; return n; }
int plain() { const int n = ice() ? (int)(E)(98 + 1) : 7; return n; }
int through_pointer() { const int n = ice() ? (int)(E)(98 + 1) : 7; const int *p = &n; return *p; }
int enumeration() { const E n = ice() ? (E)(98 + 1) : B; return n; }
int lambda() { const int n = ice() ? (int)(E)(98 + 1) : 7; return [=] { return n; }(); }
template <int I> int instantiated() { const int n = ice() ? (int)(E)(98 + I) : 7; return n; }
int chain() { const int n = ice() ? (int)(E)(98 + 1) : 7; const int m = n + (ice() ? 100 : 20); return m; }
int main() {
  printf("%d %d %d %d %d %d %d\n", call(), plain(), through_pointer(), enumeration(), lambda(),
         instantiated<1>(), chain());
}
