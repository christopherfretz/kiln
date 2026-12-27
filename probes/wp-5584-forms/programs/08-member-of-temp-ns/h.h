struct P { int n; constexpr P(int x) : n(x) {} };
namespace N {
namespace { extern const int v; }
inline const int &m = P(v + 1).n;
namespace { extern const int v = 4; }
}
using namespace N;
