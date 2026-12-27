struct A { const int &r; };
namespace { extern const int v; }
inline A m = {v + 1};
namespace { extern const int v = 4; }
