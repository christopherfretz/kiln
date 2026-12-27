struct P { int n; constexpr P(int x) : n(x) {} };
namespace N {
namespace { extern const int v; }
inline const P &m = P(v + 1);
namespace { extern const int v = 4; }
}
using namespace N;
