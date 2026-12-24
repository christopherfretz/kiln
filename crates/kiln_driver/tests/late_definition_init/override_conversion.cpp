// A conversion function.
int peek();
int early = peek();
struct B {
  constexpr virtual operator int() const { return 1; }
};
template <class T> struct S : B {
  constexpr operator int() const override { return 5; }
};
constexpr int conv(const B &b) { return b; }
int v = conv(S<int>());
int peek() { return v; }
int main() { return early * 10 + peek(); }
