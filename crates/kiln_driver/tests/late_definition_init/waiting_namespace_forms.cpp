// Waits for the end of the namespace, where clang folds an object of any type.
int peek();
int early = peek();
namespace N {
constexpr int f();
struct F {
  int d;
  constexpr F() : d(f()) {}
};
F n[2];
F m[2][2];
_Complex double z = f();
_Atomic int a = f();
constexpr int f() { return 10; }
}
int peek() { return N::n[1].d + N::m[1][1].d + (int)__real__ N::z + N::a; }
int main() { return early + peek(); }
