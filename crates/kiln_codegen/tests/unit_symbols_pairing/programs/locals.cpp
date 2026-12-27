// Local classes and closures.
int sink(int);
namespace n { template <class T> struct B { T v; int g() { return 1; } B() { sink(1); } }; }
template <class T> int take(T t) { return 1; }
template <class T> int takep(T*) { return 1; }
template <class F> int call(F f) { return f(1); }
int a1() {
    struct L { int g() { return 1; } L() { sink(1); } ~L() { sink(2); } struct In { int h(L*) {
        return 1; } }; enum E { e }; int e1(E) { return 1; } };
    enum LE { x }; L l; L::In i; i.h(&l); l.e1(L::e); n::B<L> b; b.g();
    { struct L { int g() { return 2; } }; L k; k.g(); take(k); n::B<L> bb; } takep(&l); take(x);
    return l.g();
}
inline int a2(int q) {
    struct L { int g() { return 1; } } l; auto f = [](int x) { return x; };
    auto h = [&](auto x) { return q; }; { struct L { int g() { return 1; } } l; l.g(); }
    { struct M {} m; take(m); } { struct M {} m; take(m); }
    return l.g() + call(f) + call(h) + call([=](int) { return q; });
}
template <class T> int a3(T q) {
    struct L { T g() { return T(); } } l; auto f = [&](int x) { return x; }; takep(&l);
    return l.g() + call(f);
}
struct C {
    int m() {
        struct L { int g() { return 1; } } l; return l.g() + call([this](int) { return 1; });
    }
    int m2(int) const { return call([](int) { return 2; }); }
    C() { struct L { int g() { return 1; } } l; l.g(); call([](int) { return 1; }); }
    ~C() { call([](int) { return 1; }); }
    int d = call([](int) { return 4; });
    static int s;
    template <class T> int mt(T) { return call([](T) { return 1; }); }
    int out();
};
int C::out() { return call([](int) { return 1; }); }
int C::s = call([](int) { return 9; });
template <class T> struct D {
    int m() { struct L { int g(T) { return 1; } } l; return l.g(T()) + call([](T) { return 1; }); }
    D() { call([](int) { return 1; }); }
    static int s;
};
template <class T> int D<T>::s = call([](int) { return 1; });
int gl = call([](int) { return 1; });
inline int il = call([](int) { return 1; });
static int sl = call([](int) { return 1; });
namespace n {
    int nl = call([](int) { return 1; });
    inline int inl = call([](int) { return call([](int) { return 1; }); });
}
template <class T> int vt = call([](T) { return 1; });
auto glam = [](int) { return 1; };
inline auto ilam = [](int) { return 1; };
const auto clam = [](int x, auto y) { return 1; };
static int sf() {
    struct L { int g() { return 1; } } l; return l.g() + call([](int) { return 1; });
}
namespace {
    int anf() { struct L { int g() { return 1; } } l; return l.g() + call([](int) { return 1; }); }
}
int nest() {
    return call([](int) { struct L { int g() { return 1; } } l; auto i = [](int) { return 2; };
        return l.g() + call(i) + call([](int) { return 3; }); });
}
int defarg(int x = call([](int) { return 1; })) { return x; }
int use() {
    C c; C c2; D<int> d; D<char> dc; a1(); a2(1); a3(1); a3('c'); c.m(); c.m2(1); c.mt(1);
    c.mt('c'); d.m(); dc.m(); glam(1); ilam(1); clam(1, 2); take(glam); take(ilam); nest(); sf();
    anf(); defarg(); return gl + il + sl + vt<int> + vt<char> + D<int>::s + sink(C::s);
}
