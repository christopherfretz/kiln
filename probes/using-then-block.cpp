namespace p { int f(int, int b = 5); int f(long); }
namespace p { int h() { using p::f; int f(int, int); return f(0); } }
namespace p { int f(int, int b) { return b; } int f(long) { return 2; } }
int main() { return p::h(); }
