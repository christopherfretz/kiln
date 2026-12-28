// In a namespace, in an inline variable, for an object of class type.
int peek();
int early = peek();
struct B {
  constexpr virtual int g() const { return 1; }
  constexpr virtual ~B() = default;
};
constexpr int call(const B &b) { return b.g(); }
template <class T> struct D : B {
  constexpr int g() const override { return 5; }
};
struct Q {
  int i;
  constexpr Q(int j) : i(j) {}
};
namespace N {
int v = call(D<int>());
inline int w = call(D<char>());
}
Q q = call(D<long>());
int a[2] = {1, call(D<short>())};
int peek() { return N::v + N::w + q.i + a[1]; }
int main() { return early * 10 + peek(); }
