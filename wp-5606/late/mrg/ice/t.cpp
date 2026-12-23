
constexpr int f(int);
inline int bcp_a() { const int v = f(0); return __builtin_constant_p(v) ? 30 : 55; }
inline int bcp_s() { static const int v = f(0); return __builtin_constant_p(v) ? 30 : 55; }
inline int ice_a() { const int v = f(0); return v; }
inline int ice_s() { static const int v = f(0); return v; }
constexpr int f(int) { return __builtin_is_constant_evaluated() ? 1 : 2; }
extern "C" int printf(const char *, ...);
int main() { printf("bcp auto %d static %d | ice auto %d static %d\n", bcp_a(), bcp_s(), ice_a(), ice_s()); }
