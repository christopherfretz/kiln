// Virtual calls through a base, qualified, in an instantiation and not.
struct B { constexpr virtual int g() const { return 1; } };
constexpr int late();
template <class T> struct D : B { constexpr int g() const override { return late(); } };
struct E : B { constexpr int g() const override; };
constexpr int call(const B &b) { return b.g(); }
template <class T> int v1 = call(D<T>());
template <class T> int v2 = (sizeof(T), D<T>().B::g() + call(D<T>()));
constexpr E e;
template <class T> int v3 = static_cast<const B &>(e).g() + sizeof(T);
template <class T> struct H { E d; const B &b; constexpr H() : b(d) {} constexpr int r() const { return b.g(); } };
template <class T> int v4 = H<T>().r();
int u1 = v1<int>, u2 = v2<int>, u3 = v3<int>, u4 = v4<int>;
constexpr int late() { return 5; }
constexpr int E::g() const { return 6; }
int main() { return v1<int> + v2<int> + v3<int> + v4<int>; }
