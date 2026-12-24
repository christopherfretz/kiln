// An element of an array without its bound is no constant: clang starts v.
int peek();
int early = peek();
struct H {
  int a;
  constexpr H(int x) : a(x) {}
};
namespace N {
extern const int a[];
H v(a[1]);
extern const int a[] = {3, 4, 5};
}
int peek() { return N::v.a; }
int main() { return early * 10 + peek(); }
