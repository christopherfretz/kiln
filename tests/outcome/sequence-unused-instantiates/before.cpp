template<int> int f() { return 1; }
template<int> int m() { return f<0>(); }
inline int p() { return m<0>() + f<0>(); }
int g() { return m<0>(); }
int h() { return f<0>(); }
