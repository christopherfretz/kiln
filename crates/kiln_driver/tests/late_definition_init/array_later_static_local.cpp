// In an inline function.
int peek();
int early = peek();
struct H {
  int a;
  constexpr H(int x) : a(x) {}
};
extern const int a[];
inline int g() {
  static int v = a[1];
  static H h(a[1]);
  return v + h.a;
}
extern const int a[] = {3, 4, 5};
int peek() { return g(); }
int main() { return early * 10 + peek(); }
