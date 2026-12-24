// In a namespace, where the variables wait for its end.
int peek();
int early = peek();
struct H {
  int a;
  constexpr H(int x) : a(x) {}
};
namespace N {
extern const int a[];
int v = a[1];
int x[2] = {a[1], 1};
H h[2] = {a[1], 1};
extern const int a[] = {3, 4, 5};
}
int peek() { return N::v + N::x[0] + N::h[0].a; }
int main() { return early * 10 + peek(); }
