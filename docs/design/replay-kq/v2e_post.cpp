namespace n { void f(long); } namespace m { void f(char); }
using namespace n;
template <class T> constexpr bool c = requires { f(1); };
static_assert(c<int>);
