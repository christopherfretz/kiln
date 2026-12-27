// Inherited constructors.
int sink(int);
namespace n { struct X { int q; }; struct Y { int q; }; template <class T> struct Bx { T t; }; }
struct B {
    B(int) { sink(1); }
    B(n::X) { sink(1); }
    B(n::Y, short) { sink(1); }
    B(n::X*, n::X, n::X*) { sink(1); }
    B(B*, double) { sink(1); }
    B(n::X, n::Y) { sink(1); }
    B(const char*, const char*) { sink(1); }
    B(int*, char*, long&) { sink(1); }
    template <class T> B(T, T, int, int) { sink(1); }
    template <class T> B(T*, long, long, long, long) { sink(1); }
};
struct D : B { using B::B; int d = sink(1); };
template <class T> struct TB {
    TB(T) { sink(1); }
    TB(T*, int) { sink(1); }
    TB(TB<T>*) { sink(1); }
    TB(n::Bx<T>, int) { sink(1); }
    TB(n::Bx<n::Bx<T>>, char) { sink(1); }
    TB(T, T, T) { sink(1); }
    TB() {}
};
template <class T> struct TD : TB<T> { using TB<T>::TB; int d = sink(1); };
template <class T> struct TE : TB<int> { using TB<int>::TB; int d = sink(1); };
struct DD : D { using D::D; int e = sink(2); };
struct V : virtual B { using B::B; int d = sink(1); };
namespace n {
    struct Q : X { };
    struct NB { NB(X, int) { sink(1); } NB(NB*, X*) { sink(1); } };
    struct ND : NB { using NB::NB; int d = sink(1); };
}
int use() {
    n::X x; n::Y y; int i = 0; char c; long l;
    D a(1), b(x), b3(y, (short)1), e(&x, x, &x), f((B*)0, 1.0), g(x, y), h("a", "b"), j(&i, &c, l),
        k('c', 'd', 1, 1), m(&x, 1L, 1L, 1L, 1L);
    TD<n::X> t(x), u(&x, 1), v((TB<n::X>*)0), w(n::Bx<n::X>(), 1), z(n::Bx<n::Bx<n::X>>(), 'c'),
        z2(x, x, x);
    TD<int> q(1), r((TB<int>*)0); TE<char> te(1); DD dd(1); n::ND nd(x, 1), ne((n::NB*)0, &x);
    V vv(1); return 0;
}
