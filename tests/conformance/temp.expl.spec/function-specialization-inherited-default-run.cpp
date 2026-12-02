//@ expect: run
//@ exit: 0
// [temp.expl.spec]/1, [dcl.fct.default]/4 (WP-3996): the primary's
// default argument remains available across explicit redeclarations.
template<class T> int f(T, int n = sizeof(T)) { return n; }
template<> int f<int>(int, int);
int call() { return f(1); }
template<> int f<int>(int, int actual) { return actual + 7; }
int main() { return call() == sizeof(int) + 7 ? 0 : 1; }
