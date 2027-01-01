static auto aa = []{ return 1; };
static auto bb = []{ return 2; };
using A = decltype(aa);
using B = decltype(bb);
template<class T> static constexpr int t() { return 1; }
template<class T> static int h() { return T{}(); }
template<int V> struct E2 { static int k; };
template<int I> static int w() { return h<A>() * 10 + h<B>(); }
extern "C" int r() asm("_ZL1hI3$_0Eiv");
int main() { w<0>(); return r(); }
decltype(E2<t<B>()>::k);
static_assert(true);
