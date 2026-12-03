// The two aliases name the same namespace. Each raw alias declaration has its
// own route, and the terminal name starts lookup at their common target.
//@ written-refs: qualified-route-distinct-aliases.refs
namespace legacy {
namespace a { inline int ka() { return 7; } }
}
namespace P1 { namespace L = legacy::a; }
namespace legacy {
namespace a { inline int gm() { return 1; } }
namespace P2 { namespace L = a; }
namespace Q {
using namespace P1;
using namespace P2;
}
inline int h() { return Q::L::gm() + Q::L::ka(); }
}
int main() { return legacy::h(); }
