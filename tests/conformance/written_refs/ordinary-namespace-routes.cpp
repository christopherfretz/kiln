// Unqualified lookup can find a namespace directly and find a distinct alias
// of it through a directive. Namespace-only lookups use the same evidence.
//@ written-refs: ordinary-namespace-routes.refs
namespace legacy {
namespace a { inline int ka() { return 7; } }
}
namespace legacy {
namespace a { inline int gm() { return 1; } }
namespace P { namespace a = ::legacy::a; }
using namespace P;
inline int h() { return a::gm(); }
}
int main() { return legacy::h(); }

namespace own {
namespace det { namespace a { constexpr int f() { return 2; } } }
using namespace det;
namespace Direct = det;
namespace L = a;
using namespace a;
static_assert(det::a::f() == 2);
static_assert(L::f() == 2);
}

namespace template_args {
namespace source { namespace lib { template<class T> struct C {}; } }
using namespace source;
template<template<class> class TT> struct Holder {};
Holder<lib::C> holder;
}
