// Every variable here is plain: `static-plain=yes` (spec/ast.md 25.7).
// clang 19 and 22 and g++ 13, 14 and 16.1 emit no start-up code and no
// guard for this file at -O0 and -O2, as C++17, C++20 and C++23.
// `//= name word` names the expected word of variable `name`.
namespace literals {
int i1 = 5;                           //= i1 yes
int i2 = -1;                          //= i2 yes
long i3 = 0x7fffffffffffffff;         //= i3 yes
unsigned long i4 = 0xffffffffffffffff; //= i4 yes
unsigned char i5 = 255;               //= i5 yes
signed char i6 = -128;                //= i6 yes
unsigned long i7 = 5;                 //= i7 yes
bool b1 = true;                       //= b1 yes
bool b2 = 1;                          //= b2 yes
bool b3 = false;                      //= b3 yes
char c1 = 'a';                        //= c1 yes
char c2 = '\xff';                     //= c2 yes
char c3 = 1;                          //= c3 yes
wchar_t c4 = L'\xffffffff';           //= c4 yes
char16_t c5 = u'\xffff';              //= c5 yes
int c6 = 'a';                         //= c6 yes
enum E { E0, E7 = 7, EM = -1 } e1 = E7; //= e1 yes
enum class F : unsigned char { A, B = 200 } e2 = F::B; //= e2 yes
int e3 = EM;                          //= e3 yes
const int k1 = 5;                     //= k1 yes
constexpr int k2 = 5;                 //= k2 yes
volatile int v1 = 5;                  //= v1 yes
static int s1 = 5;                    //= s1 yes
int l1{7};                            //= l1 yes
int l2 = (((7)));                     //= l2 yes
} // namespace literals

namespace zero {
int z1;                               //= z1 yes
int *z2;                              //= z2 yes
int z3[9];                            //= z3 yes
int z4{};                             //= z4 yes
int *z5{};                            //= z5 yes
int *z6 = nullptr;                    //= z6 yes
int *z7 = 0;                          //= z7 yes
decltype(nullptr) z8 = nullptr;       //= z8 yes
int (*z9)() = nullptr;                //= z9 yes
double z10;                           //= z10 yes
double z11{};                         //= z11 yes
} // namespace zero

namespace arithmetic {
int a1 = 2147483647 + 0;              //= a1 yes
int a2 = -2147483647 - 1;             //= a2 yes
int a3 = 46340 * 46340;               //= a3 yes
int a4 = 1 << 30;                     //= a4 yes
unsigned a5 = 1u << 31;               //= a5 yes
int a6 = 7 / -2;                      //= a6 yes
int a7 = -7 % 3;                      //= a7 yes
int a8 = ~5;                          //= a8 yes
unsigned a9 = ~5u;                    //= a9 yes
int a10 = (6 & 3) | (8 ^ 1);          //= a10 yes
int a11 = 1024 >> 3;                  //= a11 yes
unsigned a12 = 4294967294u + 1u;      //= a12 yes
int a13 = +4;                         //= a13 yes
unsigned a14 = 3u - 3u;               //= a14 yes
long a15 = 2147483647L + 1L;          //= a15 yes
struct S { char c; int i; };
int a16 = sizeof(S);                  //= a16 yes
unsigned long a17 = alignof(S) + 1;   //= a17 yes
int a18 = sizeof a17;                 //= a18 yes
unsigned long a19 = sizeof(S &);      //= a19 yes
} // namespace arithmetic

namespace addresses {
int ob;                               //= ob yes
int arr[4];                           //= arr yes
struct B1 { int m; }; struct B2 { int n; };
struct D : B1, B2 { int d; int a[3]; union { int u; char w; }; } der = {{1}, {2}, 3}; //= der yes
struct In { int x; struct { int y; } s; int a[2][3]; int fam; } inn = {1, {2}, {}, 3}; //= inn yes
void f();
void g() noexcept;
struct M { static void sf(); static int so; };
template <class T> void tf() {}
int *p1 = &ob;                        //= p1 yes
const int *p2 = &ob;                  //= p2 yes
int *p3 = arr;                        //= p3 yes
int *p4 = &arr[3];                    //= p4 yes
int *p5 = &arr[0];                    //= p5 yes
int *p6 = &inn.s.y;                   //= p6 yes
int *p7 = &inn.a[1][2];               //= p7 yes
int *p8 = inn.a[1];                   //= p8 yes
int (*p9)[4] = &arr;                  //= p9 yes
B2 *p10 = &der;                       //= p10 yes
int *p12 = &der.u;                    //= p12 yes
void (*f1)() = f;                     //= f1 yes
void (*f2)() = &f;                    //= f2 yes
void (*f3)() = g;                     //= f3 yes
void (*f4)() = &g;                    //= f4 yes
void (*f5)() = &M::sf;                //= f5 yes
int *f6 = &M::so;                     //= f6 yes
void (*f7)() = tf<int>;               //= f7 yes
extern int late;
int *p13 = &late;                     //= p13 yes
} // namespace addresses

namespace aggregates {
struct P { int a; int *p; void (*f)(); };
struct Q { P x; P y[2]; unsigned b : 3; signed c : 3; double d; };
union U { int i; char c; };
struct Base { int m; }; struct Der : Base { int n; };
struct None {};
int ob;                               //= ob yes
void f();
P g1 = {1, &ob, f};                   //= g1 yes
P g2 = {1};                           //= g2 yes
P g3 = {};                            //= g3 yes
Q g4 = {{1, &ob, f}, {{2}, {}}, 7, -4}; //= g4 yes
int g5[] = {1, 2, 3};                 //= g5 yes
int g6[100] = {1};                    //= g6 yes
P g7[2] = {{1, &ob}};                 //= g7 yes
U g8 = {5};                           //= g8 yes
Der g9 = {{1}, 2};                    //= g9 yes
void (*g10[])() = {f, &f, nullptr};   //= g10 yes
char g11[3] = {'a', 'b'};             //= g11 yes
int g12[2][2] = {1, 2, 3};            //= g12 yes
None g13{};                           //= g13 yes
bool g14[2] = {true, false};          //= g14 yes
struct Mp { int a; int None::*m; } g15 = {1}; //= g15 yes
} // namespace aggregates

namespace constants {
const int k0 = 5;                     //= k0 yes
constexpr int k1 = k0 + 1;            //= k1 yes
const unsigned char k2 = 200;         //= k2 yes
enum E { A = 3 };
constexpr E k3 = A;                   //= k3 yes
int ob;                               //= ob yes
constexpr int *k4 = &ob;              //= k4 yes
struct S { static const int k = 7; static constexpr int c = 8; }; //= c yes
int r1 = k0;                          //= r1 yes
int r2 = k1 * 2;                      //= r2 yes
int r3 = k2;                          //= r3 yes
E r4 = k3;                            //= r4 yes
int *r5 = k4;                         //= r5 yes
int r6 = S::k;                        //= r6 yes
int r7 = S::c;                        //= r7 yes
int r8[k0] = {k0, k0};                //= r8 yes
int *r9 = &r8[k0 - 1];                //= r9 yes
} // namespace constants

namespace locals {
int *f() { static int s = 5; return &s; }          //= s yes
int **g() { static int o; static int *t = &o; return &t; } //= o yes  //= t yes
inline int *h() { static int u[2] = {1}; return u; } //= u yes
int *use() { return h(); }
} // namespace locals

namespace closures {
auto cl1 = [](int x) { return x + 1; };             //= cl1 yes
auto cl2 = [](auto x) { return x; };                //= cl2 yes
template <class T> inline auto cl3 = [](T x) { return x; }; //= cl3 yes
int (*use)(int) = nullptr;                          //= use yes
int call() { return cl3<int>(1) + cl3<long>(1); }
} // namespace closures
