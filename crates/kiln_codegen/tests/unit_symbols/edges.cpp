// Forms of a name at the edges of the list.
int sink(int);
int complex(_Complex double, _Complex float*) { return 1; }
typedef int V4 __attribute__((vector_size(16)));
int vector(V4, V4*) { return 1; }
int half(_Float16, _Float16*) { return 1; }
int wide(__int128*, unsigned __int128&) { return 1; }
void nx(void (*)() noexcept, void (&)() noexcept) {}
template <class T> void nt(T) {}
template <class T> void ns(T (*)() noexcept) {}
void refs(void (*)(), int (&&)(int)) {}
struct M { int f() const& noexcept { return 1; } int g() && { return 1; } };
template <class C, class R> int mp(R (C::*)() const& noexcept) { return 1; }
template <class C, class R> int mq(R (C::*)() &&) { return 1; }
int ell(...) { return 1; }
int arr(int (*)[], int (&)[2][3], const int (*)[4]) { return 1; }
int cvv(const volatile void*, int const volatile&) { return 1; }
int block() { extern int block_scope; int block_function(int); return block_scope + block_function(1); }
int block_scope = 1; int block_function(int) { return 1; }
namespace q { int in_block() { extern int qv; extern int qf(int); return qv + qf(1); } int qv = 1; int qf(int) { return 1; } }
extern "C" { int c1(int) { return 1; } extern "C++" { int cpp1(int) { return 1; } namespace z { int cpp2(int) { return 1; } struct Z { int g() { return 1; } static int s; }; int Z::s = 1; } } }
extern "C" int c2(int) { struct L { static int g(int) { return 1; } }; return L::g(1); }
extern "C" { static int sc(int) { return 1; } static int sv = 1; const int cv = 1;
    static int sl(int) { static int s = sink(1); return s; } }
static int stat(int) { return 1; }  static int stv = 1;
namespace { extern "C" int anon_c(int) { return 1; } }
template <class T> struct Wrap { template <class U> struct In { template <class V> int g(T, U, V) { return 1; } }; };
template <class T> int arrp(T (&)[3], T (*)[]) { return 1; }
template <class T, int N> int arrn(T (&)[N], const T (&)[N]) { return 1; }
template <class... T> int packf(int (*...f)(T)) { return 1; }
template <class R, class... A> int fun(R (*)(A...), A...) { return 1; }
template <class T> int rr(T&&, const T&&) { return 1; }
union Un { int a; int g() { return 1; } }; int un(Un, Un*) { return 1; }
enum class Ec : unsigned char { a }; template <Ec E> int ec() { return 1; }
template <char C> int ch() { return 1; } template <bool B> int bo() { return 1; } template <long L> int lo() { return 1; }
template <unsigned long long U> int ull() { return 1; } template <__int128 I> int i128() { return 1; }
template <char8_t C> int c8() { return 1; } template <wchar_t C> int wc() { return 1; }
struct Op { void* operator new(unsigned long); void operator delete(void*) {} int operator[](int) { return 1; }
  int operator()(int) { return 1; } Op& operator++() { return *this; } Op operator++(int) { return *this; } int operator->*(int) { return 1; }
  bool operator<(Op) const { return 1; } int operator,(int) { return 1; } bool operator!() { return 1; } int operator&() { return 1; } int operator&(int) { return 1; } auto operator<=>(int) const { return 1; } };
void* Op::operator new(unsigned long) { return 0; }
int main() {
  nt(nx); nt(&nx); ns<int>(nullptr); mp(&M::f); mq(&M::g); block(); Wrap<int>::In<char>().g(1, 'c', 1.5); int a3[3]; const int ca[3] = {};
  arrp(a3, (int(*)[])0); arrn(a3, ca); packf((int (*)(char))0, (int (*)(M))0); fun((int (*)(int, char))0, 1, 'c'); rr(1, 1); Un u; u.g(); ec<Ec::a>();
  ch<'a'>(); ch<-1>(); bo<true>(); lo<-5>(); lo<5>(); ull<~0ull>(); i128<-3>(); i128<(__int128)1 << 100>(); c8<u8'a'>(); wc<L'b'>(); sc(1); sv++; sl(1); sink(*&cv); stat(1); stv++; Op o; o[1]; o(1); ++o; o++; o->*1; o < o; (o, 1); !o; &o; o & 1; o <=> 1; delete new Op; return z::Z::s;
}
// idle _ZN1z1Z1gEv _ZN2Op{C1,C2,C5}EOS_ _ZN2Op{C1,C2,C5}ERKS_ _ZN2Op{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN2Un{C1,C2,C5,D1,D2,D5}Ev _ZN4WrapIiE2InIcE{C1,C2,C5}Ev _ZdaPv _ZdaPvSt11align_val_t
// idle _ZdaPvm _ZdaPvmSt11align_val_t _ZdlPv _ZdlPvSt11align_val_t _ZdlPvm _ZdlPvmSt11align_val_t
// idle _Znam _ZnamSt11align_val_t _Znwm _ZnwmSt11align_val_t
// left _Z6vectorDv4_iPS_
// left _Z7complexCdPCf
// left _ZGVZ2slE1s
// left _ZL2cv
// left _ZL2sv
// left _ZZ2slE1s
