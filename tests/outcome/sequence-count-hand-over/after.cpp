static auto aa = []{ return 1; };
static auto bb = []{ return 2; };
using A = decltype(aa);
using B = decltype(bb);
template<class T> static constexpr int t() { return 1; }
template<class T> static int h() { return T{}(); }
template<class T> __attribute__((used)) static constexpr T v = T{};
extern "C" int r() asm("_ZL1hI3$_0Eiv");
namespace lib { static_assert(&v<B> != nullptr); }
namespace lib { enum Mode { M = t<A>() }; }
int main() { return (h<A>() + h<B>() + (&v<B> != nullptr)) * 0 + r(); }
