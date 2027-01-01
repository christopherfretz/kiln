static auto aa = []{};
static auto bb = []{};
using A = decltype(aa);
using B = decltype(bb);
template<class T> static constexpr int t() { return 1; }
namespace n {
template<class T> static int h();
template<> int h<A>() { return 1; }
} namespace n {
template<> int h<B>() { return 2; }
enum Q { q = t<B>() };
int g() { return h<A>() + h<B>(); }
}
void m() { asm(".globl r\n.set r, _ZN1nL1hI3$_0EEiv"); }
extern "C" int r();
int main() { return r(); }
