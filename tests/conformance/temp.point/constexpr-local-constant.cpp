// [temp.inst]/8: returning sizeof is checked at the reference in a
// local const initializer even when no later constant evaluation uses it.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 7:52 error "invalid application of 'sizeof'"
struct P;
template<class T> constexpr int size_of() { return sizeof(T); }
int g() { const int k = size_of<P>(); return k; }
struct P { char c[3]; };
int main() { return g(); }
