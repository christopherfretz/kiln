template<class F> static constexpr int call(F f) { return f(); }
static auto mm = []{ return 7; };
template<class T> static int h() { return T{}(); }
namespace lib {
int other() { return h<decltype(mm)>(); } } namespace lib {
int run() { auto a = []{ return 1; }; auto b = []{ return 2; }; return call(b) + a(); }
}
int main() { return lib::run() + lib::other(); }
