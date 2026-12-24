namespace p { int f(int, int b); int f(long); }
namespace p { int h() { int f(int, int = 9); using p::f; return f(0); } }
namespace p { int f(int, int b) { return b; } int f(long) { return 2; } }
int main() { return p::h(); }
