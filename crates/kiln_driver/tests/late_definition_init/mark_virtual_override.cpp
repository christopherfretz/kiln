// The override that the virtual call reaches is defined after the first use of `v<int>`.
struct B { constexpr virtual int g() const { return 1; } };
struct D : B { constexpr int g() const override; };
template <class T> struct Holder { D d; const B &b; constexpr Holder() : b(d) {} };
template <class T> int v = Holder<T>().b.g();
int first = v<int>;
constexpr int D::g() const { return 5; }
int main() { return v<int>; }
