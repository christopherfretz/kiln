//@ args: -std=c++14
// The ABI preserves instantiation-dependent throw-lists in function types
// even though non-dependent exception specs do not change C++14 types.
template<class T> void b(T, void (*)() throw(T)) {}
template<class T> void r(T, void (&f)() throw(T)) { f(); }
template<class T> auto q(T) -> void (*)() throw(T, int) { return 0; }
template<class T> void nx(T, void (*)() noexcept(sizeof(T) > 1)) {}
void g() throw(int) {}
void nt() noexcept {}
void concrete(void (*)() noexcept) {}

void use() { b(1, g); r(1, g); q(1); nx(1, nt); concrete(nt); }
