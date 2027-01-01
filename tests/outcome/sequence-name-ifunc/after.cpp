static auto aa = []{};
static auto bb = []{};
using A = decltype(aa);
using B = decltype(bb);
template<class T> static constexpr int t() { return 1; }
namespace n {
int a() { return 1; }
int b() { return 2; }
template<class T> static auto h() -> int(*)();
template<> auto h<A>() -> int(*)() { return a; }
} namespace n {
template<> auto h<B>() -> int(*)() { return b; }
enum Q { q = t<B>() };

}
extern "C" int r() __attribute__((ifunc("_ZN1nL1hI3$_0EEPFivEv")));
int main() { return r(); }
