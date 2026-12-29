extern const int t;
template <const int * P> int f() { return 1; }
int g() { return f<&t>(); }
