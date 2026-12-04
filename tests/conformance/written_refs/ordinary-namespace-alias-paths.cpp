// Two written directives to the same namespace give distinct routes to the
// namespace declaration found through them.
//@ written-refs: ordinary-namespace-alias-paths.refs
namespace legacy {
namespace b {
namespace a { inline int ka() { return 7; } }
}
}
namespace legacy {
namespace b {
namespace a { inline int gm() { return 1; } }
}
namespace q {
using namespace b;
using namespace ::legacy::b;
inline int h() { return a::gm(); }
}
}
int main() { return legacy::q::h(); }
