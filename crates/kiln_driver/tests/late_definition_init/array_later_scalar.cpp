// The same for a scalar, an array and a call, which main emitted as data.
int peek();
int early = peek();
extern const int a[];
constexpr int g(bool b) { return b ? a[1] : 0; }
int v = a[1];
int w = *a;
int x[2] = {a[1], 1};
int y = g(true);
extern const int a[] = {3, 4, 5};
int peek() { return v + w + x[0] + y; }
int main() { return early * 10 + peek(); }
