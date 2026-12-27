struct A { const int &r; const int &s; };
namespace N {
namespace { extern const int v; }
inline A m = {5, v + 1};
namespace { extern const int v = 4; }
}
using namespace N;
