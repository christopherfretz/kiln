typedef const int T2[2];
namespace N {
namespace { extern const int v; }
inline T2 &m = {v + 1, 2};
namespace { extern const int v = 4; }
}
using namespace N;
