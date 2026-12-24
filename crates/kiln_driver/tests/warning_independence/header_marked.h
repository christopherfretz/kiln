#pragma GCC system_header
extern const int v;
static const int m = v + 1;
inline int h() { return m + 1; }
extern const int v = 4;
