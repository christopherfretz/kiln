// Explicit specializations of tagged templates.
#define TAG(x) __attribute__((abi_tag(x)))
template <class T> TAG("x") int xt = 1; template <> int xt<int> = 2;
template <> TAG("x") int xt<char> = 3; template <> TAG("y") int xt<short> = 3;
template <class T> TAG("x") inline int xi = 1; template <> inline int xi<int> = 2;
template <class T> TAG("p") int pt = 1; template <class T> int pt<T*> = 2;
template <class T> TAG("q") int pt<T**> = 2;
template <class T> TAG("f") int ft(T) { return 1; } template <> int ft<int>(int) { return 2; }
template <> TAG("f") int ft<char>(char) { return 2; }
template <class T> struct TAG("c") Ct { int g() { return 1; } static int s; };
template <> struct Ct<int> { int g() { return 2; } static int s; }; int Ct<int>::s = 1;
template <class T> struct M { template <class U> TAG("mv") static int v;
    template <class U> TAG("mf") static int f(U) { return 1; } TAG("ms") static int s;
TAG("mg") int g() { return 1; } };
template <class T> template <class U> int M<T>::v = 1; template <class T> int M<T>::s = 1;
template <> template <> int M<int>::v<int> = 2;
template <> template <> int M<int>::f<int>(int) { return 2; } template <> int M<int>::s = 2;
template <> int M<int>::g() { return 2; }
struct Pl { template <class U> TAG("mv") static int v; }; template <class U> int Pl::v = 1;
template <> int Pl::v<int> = 2;
const int* use() { ft(1); ft('c'); Ct<int>().g(); Ct<char>().g(); M<int>::f(1); M<int>().g();
    M<char>().g(); static const int* all[] = { &xt<int>, &xt<char>, &xt<long>, &xt<short>,
    &xi<int>, &xi<long>, &pt<int*>, &pt<int>, &pt<int**>, &Ct<int>::s, &M<int>::v<int>,
&M<int>::v<char>, &M<int>::s, &M<char>::s, &Pl::v<int>, &Pl::v<char> }; return all[0]; }
// idle _ZN1MIcE{C1,C2,C5}Ev _ZN1MIiE{C1,C2,C5}Ev _ZN2CtB1cIcE{C1,C2,C5}Ev _ZN2CtB1cIcE1sE
// left _Z2ftIcEiT_
// left _Z2ftIiEiT_
// left _Z2ptIPPiE
// left _Z2ptIPiE
// left _Z2ptIiE
// left _Z2xiIiE
// left _Z2xiIlE
// left _Z2xtIcE
// left _Z2xtIiE
// left _Z2xtIlE
// left _Z2xtIsE
// left _ZN1MIcE1gB2mgEv
// left _ZN1MIcE1sB2msE
// left _ZN1MIiE1fIiEEiT_
// left _ZN1MIiE1gEv
// left _ZN1MIiE1sB2msE
// left _ZN1MIiE1vB2mvIcEE
// left _ZN1MIiE1vIiEE
// left _ZN2CtB1cIiE1gEv
// left _ZN2CtB1cIiE1sE
// left _ZN2Pl1vB2mvIcEE
// left _ZN2Pl1vIiEE
