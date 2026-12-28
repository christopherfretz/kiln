// The overrider returns a class derived from what the base returns.
int peek();
int early = peek();
struct B {
  constexpr virtual const B *g() const { return this; }
  int x = 1;
};
struct M : B {
  constexpr M() { x = 2; }
};
template <class T> struct D : B {
  M m;
  constexpr const M *g() const override { return &m; }
};
constexpr int call(const B &b) { return b.g()->x; }
int v = call(D<int>());
int peek() { return v; }
int main() { return early * 10 + peek(); }
