// The function's redeclarations at specialization formation determine
// whether its default's closure belongs to the inline numbering stream.
template<class T> int f(T v, int x = [] { return 8; }());
int form_before() { return f(1, 2); }
template<class T> inline int f(T v, int x) { return x + v; }
int use_before() { return f(1); }
int use_after() { return f(1L); }

// An explicit specialization takes inline from its own declaration.
template<> int f<char>(char v, int x) { return x + v; }
int use_specialization() { return f('a'); }
