static auto aa = []{ return 1; };
static auto bb = []{ return 2; };
using A = decltype(aa);
using B = decltype(bb);
template<class T> static constexpr int t() { return 1; }
template<class T> static int h() { return T{}(); }
static_assert(t<B>() == 1);
int g() { return h<A>() * 10 + h<B>(); }
extern "C" int r() asm("_ZL1hI3$_0Eiv");
int main() { return r(); }
