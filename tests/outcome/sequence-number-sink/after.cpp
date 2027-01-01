static auto aa = []{ return 1; };
static auto bb = []{ return 2; };
using A = decltype(aa);
using B = decltype(bb);
template<class T> static constexpr int t() { return 1; }
template<class T> static int h() { return T{}(); }
namespace app {
} namespace lib { class Sink; } namespace app {
enum Mode { M = t<B>() };
int g() { return h<A>() * 10 + h<B>(); }
}
int main() { return app::g(); }
