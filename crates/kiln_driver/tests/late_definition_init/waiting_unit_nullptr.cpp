// Waits for the end of the unit, where clang folds an object of any type.
int peek();
int early = peek();
typedef int V __attribute__((vector_size(16)));
struct S { int a, b; };
S s = {1, 10};
constexpr int zero = 10;
constexpr int S::*pick(int i) { return i == 10 ? &S::b : &S::a; }
constexpr const int &at(int i) { return i == 10 ? zero : *(const int *)nullptr; }
enum class En { e };
using Np = decltype(nullptr);
constexpr int f();
struct F {
  int d;
  constexpr F() : d(f()) {}
};
inline int g() {
  static Np n = (f(), nullptr);
  return (n == nullptr ? 10 : 0);
}
constexpr int f() { return 10; }
int peek() { return g(); }
int main() { return early + peek(); }
