namespace mp {
int f(int);
struct S { int get() { return v; } int v = 1; };
template <class T> int call(T t) { return f(t); }
}
