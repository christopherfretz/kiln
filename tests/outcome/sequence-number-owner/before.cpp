template<class F> static constexpr int call(F f) { return f(); }
namespace lib {
auto mk() { auto a = []{ return 1; }; auto b = []{ return 2; }; a(); return b; }
int g() { return call(mk()); }
}
int main() { return lib::g(); }
