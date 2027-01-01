static auto aa = []{ return 1; };
static auto bb = []{ return 2; };
using A = decltype(aa);
using B = decltype(bb);
template<class T> static constexpr int t() { return 1; }
template<class T> static int h() { return T{}(); }
using U = decltype([] { struct { int m() { return 1; } } s; return s.m(); });
namespace lib { enum Mode { M = t<B>() }; }
