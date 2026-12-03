//@ args: -std=c++14
// The ABI preserves instantiation-dependent throw-lists in function types
// even though non-dependent exception specs do not change C++14 types.
template<class T> void b(T, void (*)() throw(T)) {}
template<class T> void r(T, void (&f)() throw(T)) { f(); }
template<class T> auto q(T) -> void (*)() throw(T, int) { return 0; }
void g() throw(int) {}

void use() { b(1, g); r(1, g); q(1); }
