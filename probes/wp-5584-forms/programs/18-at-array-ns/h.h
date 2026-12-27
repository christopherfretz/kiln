constexpr int a[2] = {3, 4};
constexpr const int &at(double x) { return a[x / 0.0 > 0]; }
typedef const int T2[2];
namespace N {
namespace { extern const int v; }
inline T2 &m = {at(1) + 1, 2};
namespace { extern const int v = 4; }
}
using namespace N;
