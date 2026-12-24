#include <new>
struct D { D(); ~D(); D(const D&); D(D&&); operator int() const; };
struct N { N(); static void *operator new(__SIZE_TYPE__); static void operator delete(void*); ~N(); };
struct V { virtual void key(); virtual ~V(); };          // key function elsewhere
struct W : V { W() {} ~W() override {} void key() override; };
struct X { virtual void k2(); int i; };
struct Y { virtual void k3(); };
struct R { ~R(); };
R mk(); void sink(int); void thr();
struct M { D d; R r; };
template<class T> void t() { T a; T b(a); T c(static_cast<T&&>(a)); sink(b); mk(); }
void go() { t<D>(); delete new N; V v; X x; (void)x; Y y; int *p = new int; delete p; int *q = new int[3]; delete[] q; }
void g2(V *a) { dynamic_cast<X*>(a); }
void g3() { throw X(); }
void g4(M m) { M k = m; }
void g5() { D arr[3]; for (D &e : arr) sink(e); static D s; thread_local D tl; (void)tl; }
