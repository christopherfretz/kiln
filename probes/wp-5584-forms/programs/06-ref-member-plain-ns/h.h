struct A { const int &r; };
namespace N {
namespace { extern const int v; }
inline A m = {v + 1};
namespace { extern const int v = 4; }
}
using namespace N;
