// [expr.const]/2: `v` is not a constant where it is declared (the callee is
// defined later: by a friend an instantiation defines, or further down the
// unit or the class), so it is initialized at run time, a later use in the
// same function reads it, and a lambda captures it. In a template the
// moment is the instantiation, so two specializations of one initializer
// that depends on nothing can differ. Same in clang 19 and 22 and GCC.
//@ expect: run
//@ std: c++20
//@ args: -w
//@ stdout: 55 55 55 55
//@ stdout: 55 55 55 55
//@ stdout: 55 30 55
extern "C" int printf(const char *, ...);
#define CE (__builtin_is_constant_evaluated() ? 30 : 55)
constexpr int f(int);
int plain() { const int v = f(0); return v; }
int by_pointer() { const int v = f(0); const int *p = &v; return *p; }
int chain() { const int v = f(0); const int w = v; return w; }
int in_condition() { if (const int v = f(0)) return v; return 0; }
int bound() { const int v = f(0); char a[v]; return sizeof a; }
int query() { const int v = f(0); return __builtin_constant_p(v) ? 30 : 55; }
extern const int a30, a55;
constexpr const int &pick(int);
int reference() { const int &r = pick(0); return r; }
struct S {
  int member() { const int v = later(); return v; }
  static constexpr int later() { return CE; }
};
template <class T> auto shared() { const int v = f(0); return +v; }
int early = sizeof(shared<int>());
struct Tag { friend constexpr int flag(Tag); friend constexpr const int &rflag(Tag); };
template <class T> struct Inj {
  friend constexpr int flag(Tag) { return CE; }
  friend constexpr const int &rflag(Tag) { return __builtin_is_constant_evaluated() ? a30 : a55; }
};
int captured() {
  const int v = flag(Tag{});
  const int &r = rflag(Tag{});
  Inj<int> inj;
  auto l = [=] { return v; };
  auto m = [=] { return r; };
  return sizeof(l) == sizeof(int) && sizeof(m) == sizeof(int) ? (l() + m()) / 2 : 1;
}
constexpr int f(int) { return CE; }
constexpr const int &pick(int) { return __builtin_is_constant_evaluated() ? a30 : a55; }
extern const int a30 = 30, a55 = 55;
int main() {
  printf("%d %d %d %d\n", plain(), by_pointer(), chain(), in_condition());
  printf("%d %d %d %d\n", bound(), query(), reference(), S().member());
  printf("%d %d %d\n", shared<int>(), shared<long>(), captured());
}
