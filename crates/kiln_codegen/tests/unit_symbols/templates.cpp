// Member templates, specializations over parameters, alias templates.
int sink(int);
template <bool, class T = void> struct en { using type = T; };
template <class T, class U> struct pr { T a; U b; };
template <class T> using id = T;
template <class T> using ptr = T*;
template <class T, class U> using fst = T;
template <class T> using vd = void;
template <class T> struct A { T v; using value_type = T; };
template <class T> using aa = A<T>;
template <class T> using aad = A<A<T>>;
template <class T, class U = A<T>> struct Df { int g() { return 1; } };
template <class T> using dfa = Df<T>;
namespace n {
    template <class T> struct Box {
        T v;
        Box() { sink(1); }
        template <class U> Box(const Box<U>&) { sink(1); }
        template <class U> Box& operator=(const Box<U>&) { return *this; }
        template <class U> U as() const { return U(); }
        template <class U> static T st(U*) { return T(); }
        template <class U> pr<T, U> p(U, T) { return {}; }
        template <class U> A<U> in(A<U>*, Box<U>, Box<T>&) { return {}; }
        template <class U> struct Re {
            U u;
            template <class V> int h(V, U, T) { return 1; }
            int nt(T) { return 1; }
        };
        template <class U> bool operator==(const Box<U>&) const { return true; }
        template <class U> friend int fr(Box<T>, U) { return 1; }
        template <class U> int refq(U) & { return 1; }
        template <class U> int refq(U) && { return 2; }
        template <int N> int num(int (&)[N]) { return N; }
        struct Nt { template <class U> int q(U) { return 1; } };
        template <class U> operator A<U>() const { return {}; }
    };
}
template <class T> int s1(A<T>) { return 1; }
template <class T, class U> pr<T, U> s2(pr<T, U>*, A<T>, A<A<U>>) { return {}; }
template <class T> n::Box<T>* s3(const n::Box<T>&, const n::Box<A<T>>&) { return nullptr; }
template <class T> typename A<T>::value_type s4(A<T>, typename A<A<T>>::value_type) { return T(); }
template <class T> int s5(Df<T>) { return 1; }
template <class T> int s6(Df<T, int>*) { return 1; }
template <class T> int s7(pr<int, char>*, pr<T, char>, A<int>) { return 1; }
template <class T> int l1(id<T>) { return 1; }
template <class T> int l2(ptr<T>, aa<T>) { return 1; }
template <class T> int l3(aad<T>*, T) { return 1; }
template <class T> fst<T, int> l4(T, dfa<T>) { return T(); }
template <class T> int l5(id<A<id<T>>>, ptr<ptr<T>>) { return 1; }
template <class T> vd<T> l6(T) {}
template <class T> fst<T, typename A<T>::value_type> l7(T) { return T(); }
template <class T> typename aa<T>::value_type l8(T) { return T(); }
template <class T> int l9(A<fst<int, T>>, T) { return 1; }
template <class T> struct Mt {
    using P = ptr<T>;
    int m(P, aa<T>) { return 1; }
    template <class U> int k(P, ptr<U>, fst<T, U>) { return 1; }
    template <class U> P r(U) { return nullptr; }
    template <class U> fst<A<U>, T> r2(U) { return {}; }
};
template <> template <> int n::Box<char>::as<int>() const { return 3; }
int use() {
    n::Box<int> b; n::Box<char> c; n::Box<int> b2(c); b = c; b.as<char>(); c.as<int>();
    b.st((char*)0); b.p('c', 1); b.in((A<char>*)0, c, b); n::Box<int>::Re<char> r; r.h(1L, 'c', 1);
    r.nt(1); (void)(b == c); fr(b, 1); b.refq(1); n::Box<int>().refq('c'); int a[3]; b.num(a);
    n::Box<int>::Nt nt; nt.q(1); (void)(A<char>)b; A<int> ai; pr<int, char> pc; s1(ai);
    s2(&pc, ai, A<A<char>>()); s3(b, n::Box<A<int>>()); s4(ai, ai); s5(Df<int>());
    s6((Df<char, int>*)0); s7(&pc, pc, ai); l1<int>(1); l2((int*)0, ai); l3((A<A<int>>*)0, 1);
    l4(1, Df<int>()); l5<int>(ai, 0); l6(1); l7(1); l8(1); l9(ai, 'c'); Mt<int> m; m.m(0, ai);
    m.k(0, (char*)0, 1); m.r(1); m.r2(1); return 0;
}
// idle _ZN1AIS_IcEE{C1,C2,C5}Ev _ZN1AIcE{C1,C2,C5}EOS0_ _ZN1AIcE{C1,C2,C5}ERKS0_
// idle _ZN1AIcE{C1,C2,C5,D1,D2,D5}Ev _ZN1AIiE{C1,C2,C5}EOS0_ _ZN1AIiE{C1,C2,C5}ERKS0_
// idle _ZN1AIiE{C1,C2,C5,D1,D2,D5}Ev _ZN1n3BoxIcE{C1,C2,C5}EOS1_ _ZN1n3BoxIcE{C1,C2,C5}ERKS1_
// idle _ZN1n3BoxIcE{D1,D2,D5}Ev _ZN1n3BoxIcE{C1,C2,C5}IcEERKNS0_IT_EE _ZN1n3BoxIiE{C1,C2,C5}EOS1_
// idle _ZN1n3BoxIiE{C1,C2,C5}ERKS1_ _ZN1n3BoxIiE{D1,D2,D5}Ev
// idle _ZN1n3BoxIiE{C1,C2,C5}IiEERKNS0_IT_EE _ZN1n3BoxIiE2Nt{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN1n3BoxIiE2ReIcE{C1,C2,C5,D1,D2,D5}Ev _ZN1n3BoxIiEaSEOS1_ _ZN1n3BoxIiEaSERKS1_
// idle _ZN2DfIciE1gEv _ZN2DfIi1AIiEE{C1,C2,C5}Ev _ZN2DfIi1AIiEE1gEv
// idle _ZN2MtIiE{C1,C2,C5,D1,D2,D5}Ev _ZN2prIicE{C1,C2,C5}EOS0_ _ZN2prIicE{C1,C2,C5}ERKS0_
// idle _ZN2prIicE{C1,C2,C5,D1,D2,D5}Ev _ZNK1n3BoxIcEeqIiEEbRKNS0_IT_EE _ZNO1n3BoxIiE4refqIiEEiT_
// idle _ZNR1n3BoxIiE4refqIcEEiT_
// left _Z2l6IiEvT_
// left _Z2l8IiEN2aaIT_E10value_typeES1_
// left _Z2l9IcEi1AIiET_
// left _ZN2MtIiE1kIcEEiPiPT_i
