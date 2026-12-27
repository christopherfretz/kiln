constexpr int a[2] = {3, 4};
constexpr const int &at(double x) { return a[x / 0.0 > 0]; }
namespace N {
namespace { extern const int v; }
inline const double &m = at(1) + 1;
namespace { extern const int v = 4; }
}
using namespace N;
