using A = decltype([] {});
using B = decltype([] {});
template<class T> static constexpr int t() { return 1; }
static_assert(t<A>() == 1);
static_assert(t<B>() == 1);
int main() { return 0; }
