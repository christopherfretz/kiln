using info = decltype(^^int);
namespace { int h(); namespace deep { int d(); } }
static union { int au; };
constexpr info a1 = ^^h;  int c1 = h();
constexpr info a2 = ^^deep; int c2 = deep::d();
constexpr info a3 = ^^au; int c3 = au;
