// The final overrider is a member of the base class.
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
template <class T> struct E : D<T> {};
int v = call(E<int>());
int peek() { return v; }
int main() { return early * 10 + peek(); }
