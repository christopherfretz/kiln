// Nor where it is defined after an earlier use of the vtable.
int peek();
int early = peek();
struct B {
  constexpr virtual int g() const { return 1; }
  constexpr virtual ~B() = default;
};
constexpr int call(const B &b) { return b.g(); }
template <class T> struct D : B {
  constexpr int g() const override;
};
D<int> d;
template <class T> constexpr int D<T>::g() const { return 5; }
int v = call(D<int>());
int peek() { return v; }
int main() { return early * 10 + peek(); }
