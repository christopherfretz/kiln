// [expr.const]: f becomes immediate as soon as its body is made.
struct Tag;
consteval int id(int n) { return n; }
template<class T> constexpr int f(int n) { return id(n); }
int direct() { return f<Tag>(1); }
template<class T> constexpr int g(int n) { return f<T>(n); }
constexpr int indirect = g<Tag>(2);
constexpr int h() { return f<Tag>(3); }
static_assert(h() == 3);
int k(int v = f<Tag>(4)) { return v; }
struct H { int m = f<Tag>(5); H() {} };
int main() {
  return direct() != 1 || indirect != 2 || h() != 3 || k() != 4 || H().m != 5;
}
