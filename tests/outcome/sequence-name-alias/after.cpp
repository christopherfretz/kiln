using A = decltype([]{});
using B = decltype([]{});
template<class T> static constexpr int t() { return 1; }
namespace n {
template<class T> static int h();
template<> int h<A>() { return 1; }
} namespace n {
template<> int h<B>() { return 2; }
int g() { return t<B>(); }
}
extern "C" int r() __attribute__((alias("_ZN1nL1hI3$_0EEiv")));
int main() { return r(); }
