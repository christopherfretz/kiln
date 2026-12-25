// The templates of p3-member-qualifier-destructor-pch-run.cpp.
struct B1 { int *p; ~B1() { *p = 1; } int m() { return 1; } };
struct B2 { int *q; ~B2() { *q = 2; } int m() { return 2; } };
namespace N { using B = B1; }
struct HN { struct N { using B = B2; }; };
template <class T> void destroy(T *t) { t->N::B::~B(); }
template <class T> void destroy_local(void *v) { struct L : T {}; static_cast<L *>(v)->N::B::~B(); }
template <class T> int call(void *v) { struct L : T {}; return static_cast<L *>(v)->N::B::m(); }
