// The object is a member.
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
template <class T> struct E {
  D<T> d;
  constexpr int f() const { return call(d); }
};
int v = E<int>().f();
int peek() { return v; }
int main() { return early * 10 + peek(); }
