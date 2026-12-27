namespace N {
namespace { extern const int v; }
inline int &&m = v + 1;
namespace { extern const int v = 4; }
}
using namespace N;
