extern "C" int printf(const char*, ...);
namespace eh { struct B { int m() { return 1; } }; }
struct OB { int m() { return 2; } };
template <class T> struct D : eh::B, OB { struct eh { using B = OB; }; };
extern D<int> *p0; extern D<long> *p1; extern D<char> *p2; extern D<short> *p3;
template <class T> int dep(T* p) { return p->eh::B::m(); }
template <class T> int depref(T& p) { return p.eh::B::m(); }
template <class T> int spec(D<T>* p) { return p->eh::B::m(); }
template <class T> int nondep(T) { return p3->eh::B::m(); }
int main() { printf("%d ", dep(p0)); printf("%d ", depref(*p1)); printf("%d ", spec(p2)); printf("%d\n", nondep(1)); }
D<int> d0; D<long> d1; D<char> d2; D<short> d3;
D<int> *p0 = &d0; D<long> *p1 = &d1; D<char> *p2 = &d2; D<short> *p3 = &d3;
