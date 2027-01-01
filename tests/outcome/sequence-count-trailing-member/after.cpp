static auto aa = []{ return 1; };
static auto bb = []{ return 2; };
using A = decltype(aa);
using B = decltype(bb);
template<class T> static constexpr int t() { return 1; }
template<class T> static int h() { return T{}(); }
template<class T> struct S { static int m; };
template<class T> int S<T>::m = 1;
template<int I> static int w() { return h<A>() * 10 + h<B>() + t<B>() + S<int>::m * 0; }
extern "C" int r() asm("_ZL1hI3$_0Eiv");
int main() { w<0>(); return r(); }
static_assert(t<B>() == 1);
class Sink;
