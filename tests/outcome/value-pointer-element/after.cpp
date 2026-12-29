extern int t[2];
template <int * P> int f() { return 1; }
int g() { return f<&t[0]>(); }
