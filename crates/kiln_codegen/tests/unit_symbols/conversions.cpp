// Addresses and references converted to the type of the parameter.
int sink(int);
extern int gx;
int gx = 1;
const int cgx = sink(1);
extern const int ecg = 2;
int arr[3];
struct B { int a; int b[2]; };
struct D : B {
    int c;
    int f() { return 1; }
    void g() const {}
    virtual int v() { return 1; }
    static int sm[2];
    static int si;
    static int sfn(int) { return 1; }
};
int D::sm[2];
int D::si;
D gd;
struct E1 : D {};
B gb;
template <const int* P> int cp() { return 1; }
template <int* P> int p() { return 1; }
template <const volatile int* P> int cvp() { return 1; }
template <int (*P)[3]> int pa() { return 1; }
template <int (&P)[3]> int ra() { return 1; }
template <void* P> int vp() { return 1; }
template <B* P> int pb() { return 1; }
template <int* const P> int pk() { return 1; }
template <int& P> int r() { return 1; }
template <const B& P> int rb() { return 1; }
template <D* P> int pd() { return 1; }
template <void (*P)()> int fv() { return 1; }
template <void (*P)() noexcept> int fne() { return 1; }
template <int D::*P> int md() { return 1; }
template <int (D::*P)()> int mdf() { return 1; }
template <void (D::*P)() const> int mdc() { return 1; }
template <int (*P)(int)> int fp() { return 1; }
template <int B::*P> int mb() { return 1; }
void nx() noexcept {}
void n2() {}
template <class T> int tf(T) { return 1; }
template <class T> struct X {
    static int s;
    static int sf(int) { return 1; }
    int m;
    int mf() { return 1; }
};
template <class T> int X<T>::s;
int ov(int) { return 1; }
int ov(char) { return 2; }
extern "C" int cfn(int);
extern "C" int cv;
static int st;
int cfn(int) { return 1; }
int cv;
inline int iv = 1;
inline int inf(int) { return 1; }
thread_local int tlv;
template <class T, T* P> struct H { int g() { return 1; } };
template <const char* S> int cs() { return 1; }
extern const char hello[];
const char hello[] = "hi";
template <const char (&S)[3]> int csr() { return 1; }
int use() {
    return cp<&gx>() + cp<&ecg>() + cp<nullptr>() + p<&gx>() + cvp<&gx>() + pa<&arr>() + ra<arr>() +
        vp<nullptr>() + pb<&gb>() + pk<&gx>() + r<gx>() + rb<gb>() + pd<&gd>() + fv<n2>() +
        fv<nx>() + fne<nx>() + md<&D::c>() + mdf<&D::f>() + mdf<&D::v>() + mdc<&D::g>() +
        fp<&D::sfn>() + fp<ov>() + fp<tf<int>>() + fp<X<int>::sf>() + p<&X<int>::s>() + fp<cfn>() +
        p<&cv>() + p<&iv>() + fp<inf>() + p<&D::si>() + mb<&B::a>() + H<int, &gx>().g() +
        csr<hello>() + mdf<nullptr>() + p<&st>() + pa<nullptr>();
}
// idle _Z2tfIiEiT_ _Z3infi _ZN1B{C1,C2,C5,D1,D2,D5}Ev _ZN1BaSEOS_ _ZN1BaSERKS_ _ZN1D{D1,D2,D5}Ev
// idle _ZN1D1fEv _ZN1D3sfnEi _ZN1DaSEOS_ _ZN1DaSERKS_ _ZN1HIiXadL_Z2gxEEE{C1,C2,C5}Ev _ZN1XIiE1sE
// idle _ZN1XIiE2mfEv _ZN1XIiE2sfEi _ZN2E1{D1,D2,D5}Ev _ZN2E1aSEOS_ _ZN2E1aSERKS_ _ZNK1D1gEv iv
// left _Z2cpIXadL_Z2gxEEEiv
// left _Z2fvIXadL_Z2nxvEEEiv
// left _Z2rbIL_Z2gbEEiv
// left _Z3csrIL_Z5helloEEiv
// left _Z3cvpIXadL_Z2gxEEEiv
