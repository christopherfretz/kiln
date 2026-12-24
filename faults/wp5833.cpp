// WP-5833: rejected by kiln ("must be initialized by a constant expression"); the value is 1.
struct Y { int i; constexpr Y(int) : i(1) {} };
struct Z : Y { using Y::Y; };
template <class T> constexpr int v = Z(0).i;
extern "C" int printf(const char *, ...);
int main() { printf("%d\n", v<int>); }
