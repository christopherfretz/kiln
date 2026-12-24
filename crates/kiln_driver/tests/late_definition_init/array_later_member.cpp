// A static member without its bound in the class.
int peek();
int early = peek();
struct X {
  static const int a[];
};
int v = X::a[1];
const int X::a[] = {3, 4, 5};
int w = X::a[1];
int peek() { return v * 2 + w; }
int main() { return early * 10 + peek(); }
