// The two objects share an initializer, and `f` is defined between them: 4 and 5. Neither is constant (clang notes the
// division), so each is folded again and its destructor runs outside a constant context, where it does nothing.
extern "C" int printf(const char *, ...);
constexpr int f();
struct H {
  int n;
  constexpr H(int x) : n(x) {}
  constexpr ~H() { if (__builtin_is_constant_evaluated() && n < 6) printf("end\n"); }
};
template <class T> auto *shared() {
  static const H h = (1.0 / 0.0 > 0 ? 4 : 0) + __builtin_constant_p(f());
  return &h;
}
int a = shared<int>()->n;
constexpr int f() { return 10; }
int b = shared<long>()->n;
int main() { return a * 10 + b; }
