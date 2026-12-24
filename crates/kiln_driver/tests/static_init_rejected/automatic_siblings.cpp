// The other automatic forms beside `automatic.cpp`: a class object, an object
// of enumeration type, a reference and a structured binding.
extern "C" int printf(const char *, ...);
enum E { A, B };
constexpr int via(int v) { return E(v); }
constexpr E ve(int v) { return E(v); }
struct S { int a, b; };
int main() {
  const S s{__builtin_is_constant_evaluated() ? via(99) : 7, 1};
  const E e = __builtin_is_constant_evaluated() ? ve(99) : B;
  const int &r = __builtin_is_constant_evaluated() ? via(99) : 7;
  const auto [x, y] = S{__builtin_is_constant_evaluated() ? via(99) : 7, 1};
  printf("%d %d %d %d\n", s.a, (int)e, r, x);
}
