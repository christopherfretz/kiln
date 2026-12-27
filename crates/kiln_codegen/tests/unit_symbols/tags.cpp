// Abi tags.
int sink(int);
namespace n {
    inline namespace __attribute__((abi_tag("v1"))) v1 { struct S { S(); ~S(); int q; S& self() {
        return *this; } }; S::S() : q(1) {} S::~S() {} }
    struct __attribute__((abi_tag("t"))) T { int v; int g() { return v; } T() { sink(1); } ~T() {
        sink(2); } T& operator+=(const T&) { return *this; } static int st; };
    int T::st = sink(3);
}
struct __attribute__((abi_tag("a", "b"))) Two { int q; };
__attribute__((abi_tag("f"))) int own(int x) { return x; }
n::S ret() { return {}; }
n::S arg(n::S s) { return s; }
n::S* rp(int) { return nullptr; }
n::T rt() { return {}; }
n::T at(n::T* t) { return *t; }
Two two(int) { return {}; }
Two two2(Two) { return {}; }
int both(n::T*, Two*) { return 1; }
template <class T> struct Box {
    T v;
    Box() { sink(1); }
    ~Box() {}
    T get() { return v; }
    Box& me() { return *this; }
    static Two make(int) { return {}; }
};
Box<Two> rb() { return {}; }
Box<n::S>* rbs(int) { return nullptr; }
n::S gs;
n::T gt;
Two g2;
Two arr2[3];
namespace n { S ns; T nt; extern T* np; T* np = &nt; }
Box<Two> gb;
inline n::T it;
inline n::S is;
template <class T> T conv(int x) { return T(); }
template <class T> n::S mk(T) { return {}; }
template <class T> n::T mkt(T) { return {}; }
template <class T> __attribute__((abi_tag("ft"))) T tagt(T t) { return t; }
template <class T> int take(T*) { return 1; }
struct C {
    n::T m();
    n::S s() const { return {}; }
    static Two st(int) { return {}; }
    Two cm(Two*) { return {}; }
    __attribute__((abi_tag("m"))) int own() { return 1; }
    n::T operator()(int) { return {}; }
    struct __attribute__((abi_tag("in"))) In { int g() { return 1; } In(int) { sink(1); } };
    In mi() { return In(1); }
    Two* mem;
    static Two sm;
    static Two* smp;
};
n::T C::m() { return {}; }
Two C::sm;
Two* C::smp;
inline n::T statics(int x) {
    static int cnt = sink(x); static n::T t; static Two tw = two(1); return t;
}
inline int plain(int x) { static n::T t; static Two tw = two(1); return t.v + tw.q; }
template <class T> T vt = T();
template <class T> int vti = sink(sizeof(T));
extern "C" n::T cfun() { return {}; }
namespace __attribute__((abi_tag)) nt { int x; }
int use() {
    C c; Box<Two> b; Box<n::T> bt; two2(b.get()); bt.get(); b.me(); Box<int>::make(1);
    Box<n::S>::make(2); conv<n::T>(1); conv<Two>(1); conv<n::S>(1); mk(1); mkt(2); mkt(Two());
    mk(n::T()); tagt(1); tagt(Two()); take((Two*)0); take((n::S*)0); c.m(); c.s(); C::st(1);
    c.cm(nullptr); c.own(); c(1); c.mi().g(); statics(1); plain(1); (void)&vt<Two>; (void)&vt<n::T>;
    gs.self(); gt.g(); gt += gt; it.g(); is.self(); return vti<Two> + vti<n::S>;
}
// idle _Z2vtI3TwoB1aB1bE _ZN1C{C1,C2,C5,D1,D2,D5}Ev _ZN1C2InB2in{C1,C2,C5}EOS0_
// idle _ZN1C2InB2in{C1,C2,C5}ERKS0_ _ZN1n1TB1t{C1,C2,C5}ERKS0_ _ZN1n2v11S{C1,C2,C5}ERKS1_
// idle _ZN3BoxI3TwoB1aB1bE{C1,C2,C5}ERKS1_ _ZN3BoxI3TwoB1aB1bE4makeEi
// idle _ZN3BoxIN1n1TB1tEE{C1,C2,C5}ERKS2_ _ZN3BoxIN1n1TB1tEE2meEv _ZN3BoxIN1n1TB1tEE4makeB1aB1bEi
// idle _ZN3BoxIN1n2v11SEE{C1,C2,C5}ERKS3_ _ZN3BoxIN1n2v11SEE{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN3BoxIN1n2v11SEE2meEv _ZN3BoxIN1n2v11SEE3getEv _ZN3BoxIiE{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN3BoxIiE2meEv _ZN3BoxIiE3getEv _ZN3TwoB1aB1b{C1,C2,C5}EOS_ _ZN3TwoB1aB1b{C1,C2,C5}ERKS_
// idle _ZN3TwoB1aB1b{C1,C2,C5,D1,D2,D5}Ev
// left _Z4tagtI3TwoB1aB1bET_S1_
// left _Z4tagtIiET_S0_
// left _ZGVZ7staticsB1tiE1t
// left _ZZ7staticsB1tiE1t
