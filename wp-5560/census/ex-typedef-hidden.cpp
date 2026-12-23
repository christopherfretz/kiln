using info = decltype(^^int);
struct stat { int a; }; int stat(int);
constexpr info a1 = ^^stat; constexpr info a2 = ^^struct stat; int c1 = stat(1); struct stat c2;
static_assert(a1 != a2);
