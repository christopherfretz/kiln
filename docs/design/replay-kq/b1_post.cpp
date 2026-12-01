namespace acme { template <class T> constexpr int operator+(T&, T&) { return 2; } }
namespace acme {
struct P { constexpr int operator+(const P&) const { return 1; } };
template <class T> constexpr int k() { T a{}, b{}; return a + b; }
}
static_assert(acme::k<acme::P>() == 2);
