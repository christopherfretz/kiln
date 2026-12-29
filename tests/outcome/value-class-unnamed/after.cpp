typedef struct { unsigned x; int y; } S;
template <auto V> int f() { return 1; }
int g() { return f<S{0, 5}>(); }
