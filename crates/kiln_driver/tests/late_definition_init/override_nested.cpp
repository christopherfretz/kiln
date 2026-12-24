// A member template of a class template.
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
template <class U> struct O {
  template <class T> struct I : B {
    constexpr int g() const override { return 5; }
  };
};
int v = call(O<int>::I<int>());
int peek() { return v; }
int main() { return early * 10 + peek(); }
