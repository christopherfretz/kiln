namespace acme { template <class T> constexpr int operator+(T&, T&) { return 2; } }
namespace legacy {
struct P { constexpr int operator+(const P&) const { return 1; } };
template <class T> constexpr int k() { T a{}, b{}; return a + b; }
}
static_assert(legacy::k<legacy::P>() == 1);
