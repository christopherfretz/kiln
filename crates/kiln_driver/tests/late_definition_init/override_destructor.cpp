// The virtual destructor, called for an object of the base.
int peek();
int early = peek();
struct B {
  constexpr virtual ~B() {}
};
template <class T> struct D : B {
  int *p;
  constexpr D(int *q) : p(q) {}
  constexpr ~D() override { *p = 7; }
};
constexpr int h() {
  int i = 1;
  B *b = new D<int>(&i);
  delete b;
  return i;
}
int v = h();
int peek() { return v; }
int main() { return early * 10 + peek(); }
