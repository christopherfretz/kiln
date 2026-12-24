// Not where the member is defined after the use: v starts at run time.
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
int v = call(D<int>());
template <class T> constexpr int D<T>::g() const { return 5; }
int peek() { return v; }
int main() { return early * 10 + peek(); }
