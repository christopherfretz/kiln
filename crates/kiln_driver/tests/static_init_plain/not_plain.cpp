// Forms off the closed list, each beside a plain one of plain.cpp, with
// the word of the reason (spec/ast.md 25.7). `other` does not say that a
// compiler runs code for the variable.
// `//= name word` names the expected word of variable `name`.
// The word before each group says which compilers run start-up code (or a
// guarded initialization) for which of its variables. Measured with clang
// 19 and 22 and g++ 13, 14 and 16.1 for x86_64, as C++17, C++20 and C++23,
// at -O0 and -O2, which agree where no level is named.
extern "C++" int run();
// Start-up code: none.
namespace conversions {
int n1 = 4294967295u;                 //= n1 other
unsigned n2 = -1;                     //= n2 other
unsigned long npos = -1;              //= npos other
signed char n4 = 128;                 //= n4 other
unsigned char n5 = 256;               //= n5 other
bool n6 = 2;                          //= n6 other
int n7 = (int)5L;                     //= n7 other
char n8 = static_cast<char>(5);       //= n8 other
int n9 = 'ab';                        //= n9 other
enum E { A } n10 = (E)0;              //= n10 other
int n11 = -1LL;                       //= n11 yes
} // namespace conversions

// Start-up code: `o9` and `o10` in the three g++, in both clang at -O0 only.
namespace arithmetic {
int o1 = 2147483647 + 1;              //= o1 overflow
int o2 = -2147483647 - 2;             //= o2 overflow
int o3 = 46341 * 46341;               //= o3 overflow
int o4 = -(-2147483647 - 1);          //= o4 overflow
int o5 = (-2147483647 - 1) / -1;      //= o5 overflow
int o6 = (-2147483647 - 1) % -1;      //= o6 overflow
long o7 = 2147483647 + 1;             //= o7 overflow
long o8 = 9223372036854775807L + 1;   //= o8 overflow
int o9 = 1 / 0;                       //= o9 other
int o10 = 1 % 0;                      //= o10 other
unsigned w1 = 0u - 1u;                //= w1 other
unsigned w2 = 4294967295u + 1u;       //= w2 other
unsigned w3 = 3000000000u * 2u;       //= w3 other
unsigned w4 = -1u;                    //= w4 other
int o11[2] = {1, 2147483647 + 1};     //= o11 overflow
} // namespace arithmetic

// Two words: before C++20, from C++20 on ([expr.shift]).
// Start-up code: `s3` in the three g++.
namespace shifts {
int s1 = 1 << 32;                     //= s1 overflow
unsigned s2 = 1u << 32;               //= s2 overflow
int s3 = 1 << -1;                     //= s3 overflow
int s4 = 1 >> 32;                     //= s4 overflow
int s5 = -1 << 1;                     //= s5 overflow other
int s6 = 3 << 31;                     //= s6 overflow other
int s7 = 1 << 31;                     //= s7 other
unsigned s8 = 3u << 31;               //= s8 other
int s9 = -8 >> 1;                     //= s9 other
} // namespace shifts

// Start-up code: none.
namespace operators {
int ob;                               //= ob yes
const int k = 1;                      //= k yes
int q1 = k ? 1 : 2;                   //= q1 other
bool q2 = k && 1;                     //= q2 other
bool q3 = k || 0;                     //= q3 other
bool q4 = 1 < 2;                      //= q4 other
bool q5 = 1 == 2;                     //= q5 other
bool q6 = !k;                         //= q6 other
int q7 = (1, 2);                      //= q7 other
bool q8 = sizeof(int) == 4;           //= q8 other
bool q9 = noexcept(run());            //= q9 other
int q10 = __extension__ 5;            //= q10 other
int q11 = __alignof__(int);           //= q11 other
int q12 = int();                      //= q12 other
} // namespace operators

// Start-up code: `d2`, `d3`, `d9` and `d13` in the three g++, which do not
// fold an infinity or a NaN made by arithmetic (g++ 13 and 14 for aarch64
// neither), while both clang do; `d7` in g++ 16.1; `d12` in both clang.
namespace floating {
double d1 = 0.5;                      //= d1 other
double d2 = 1.0 / 0.0;                //= d2 non_finite
double d3 = 1e308 * 10;               //= d3 non_finite
float d4 = (float)1e300;              //= d4 non_finite
double d5 = 1;                        //= d5 other
int d6 = 1.0;                         //= d6 other
int d7 = (int)1e10;                   //= d7 other
double d8 = 1.0 / 3.0;                //= d8 other
double d9[2] = {1.0 / 0.0};           //= d9 other
double d10 = __builtin_inf();         //= d10 builtin_call
double d11 = -__builtin_inf();        //= d11 builtin_call
double d12 = __builtin_sqrt(2.0);     //= d12 builtin_call
double d13 = 0.0 / 0.0;               //= d13 non_finite
double d14{1.0};                      //= d14 other
// The same as static data members of a class template.
template <class T> struct X { static double m, n; };
template <class T> double X<T>::m = 1.0 / 0.0;  //= m non_finite
template <class T> double X<T>::n = 1e308 * 10; //= n non_finite
double *members[] = {&X<int>::m, &X<long>::m, &X<int>::n, &X<long>::n}; //= members yes
} // namespace floating

// Start-up code: none.
namespace strings {
const char *t1 = "a";                 //= t1 other
char t2[] = "a";                      //= t2 other
const char *t3[] = {"a", "b"};        //= t3 other
struct View { const char *p; unsigned long n; constexpr View(const char *s) : p(s), n(0) { while (s[n]) ++n; } };
constexpr View t4[] = {"a", "b"};     //= t4 other
constexpr View t5 = "a";              //= t5 other
struct Raw { const char *p; unsigned long n; };
constexpr Raw t6[] = {{"a", 1}};      //= t6 other
} // namespace strings

// Start-up code: `c2`, `c8` and `c15` in all five, `c12` and `c14` in clang 19.
namespace calls {
constexpr int one() { return 1; }
struct Lit { int v; constexpr Lit(int x) : v(x) {} constexpr operator int() const { return v; } };
struct Tr { int v; };
struct Dyn { int v; Dyn(); };
int c1 = one();                       //= c1 other
int c2 = run();                       //= c2 other
Lit c3 = 1;                           //= c3 other
Lit c4{1};                            //= c4 other
int c5 = Lit(1);                      //= c5 other
Tr c6;                                //= c6 other
Tr c7 = Tr{1};                        //= c7 other
Dyn c8;                               //= c8 other
int c9 = [] { return 1; }();          //= c9 other
int (*c10)() = [] { return 1; };      //= c10 other
int c11 = __builtin_strlen("ab");     //= c11 builtin_call
int c12 = __builtin_abs(-1) + 2147483647 + 1; //= c12 builtin_call
int c13[2] = {1, one()};              //= c13 other
int c14[2] = {1, __builtin_abs(-1)};  //= c14 builtin_call
Tr c15[2] = {{1}, {run()}};           //= c15 other
} // namespace calls

// Start-up code: none.
namespace closures {
extern int ob;
auto l1 = [c = 1] { return c; };      //= l1 other
auto l2 = [p = &ob] { return p; };    //= l2 other
auto l3 = [] { return 1; };           //= l3 yes
} // namespace closures

// Start-up code: `so`, `vo`, `b7` and `b8` in all five; the reads and
// addresses of `weak` templates are in load_time.cpp.
namespace addresses {
int a0, arr[4];                       //= a0 yes  //= arr yes
extern int unbounded[];
thread_local int tl;                  //= tl other
thread_local int tl5 = 5;             //= tl5 other
struct S { int a; int &r; int b[2]; static int st; void m(); } so = {1, a0, {}}; //= so other
struct T { int a; int b[2]; static int st; } to = {}; //= to yes
extern int weak_var __attribute__((weak));
int weak_fn() __attribute__((weak));
#pragma weak pragma_fn
extern "C" int pragma_fn();
constexpr T *cp = &to;                //= cp yes
int &ref = a0;                        //= ref other
const int &tmp = 5;                   //= tmp other
int *b1 = &arr[4];                    //= b1 other
int *b2 = arr + 1;                    //= b2 other
int *b3 = &*arr;                      //= b3 other
int *b4 = &cp->a;                     //= b4 other
int *b5 = &unbounded[0];              //= b5 other
int *b6 = &ref;                       //= b6 other
int *b7 = &so.r;                      //= b7 other
int *b8 = &tl;                        //= b8 other
int *b9 = &weak_var;                  //= b9 other
int (*b10)() = weak_fn;               //= b10 other
int (*b11)() = pragma_fn;             //= b11 other
const void *b12 = &a0;                //= b12 other
int T::*b13 = &T::a;                  //= b13 other
int T::*b14 = nullptr;                //= b14 other
void (S::*b15)() = &S::m;             //= b15 other
unsigned long b16 = (unsigned long)&a0; //= b16 other
int *b17 = (int *)16;                 //= b17 other
bool b18 = &a0;                       //= b18 other
int *b19 = (int *)&a0;                //= b19 other
long b20 = &arr[2] - arr;             //= b20 other
int *b21 = &to.st;                    //= b21 other
struct V1 { int v; }; struct V2 : virtual V1 { int w; } vo; //= vo other
V1 *b22 = &vo;                        //= b22 other
int *b23 = &vo.v;                     //= b23 other
int *b24 = &2[arr];                   //= b24 other
int *b25 = &(&to)->a;                 //= b25 other
int *b26 = __null;                    //= b26 other
constexpr struct R { int &r; } rs = {a0}; //= rs other
int *b27 = &rs.r;                     //= b27 other
template <class U> __attribute__((weak)) void weak_template();
template <class U> struct W {
    static int m __attribute__((weak));
    __attribute__((weak)) static void f() {}
};
template <class U> int W<U>::m = 0;   //= m yes
void (*b28)() = weak_template<int>;   //= b28 other
int *b29 = &W<int>::m;                //= b29 other
void (*b30)() = W<int>::f;            //= b30 other
void weak_later();
void (*b31)() = weak_later;           //= b31 other
void weak_later() __attribute__((weak));
extern int any __attribute__((selectany)); //= any yes
int *b32 = &any;                      //= b32 other
} // namespace addresses

// Start-up code: `r3` and `r4` in all five.
namespace constants {
struct T { int a; int b[2]; };
constexpr T table = {1, {2, 3}};      //= table yes
constexpr int one() { return 1; }
const int from_call = one();          //= from_call other
const int over = 2147483647 + 1;      //= over overflow
const volatile int vol = 1;           //= vol yes
const double zero_double = {};        //= zero_double yes
_Complex int zero_complex;            //= zero_complex other
typedef int Vector __attribute__((vector_size(16)));
Vector zero_vector;                   //= zero_vector other
double from_double = zero_double;     //= from_double other
static int target;                    //= target yes
int *const const_pointer = &target;   //= const_pointer yes
int *from_pointer = const_pointer;    //= from_pointer other
int plain_int = 1;                    //= plain_int yes
const double dbl = 0.5;               //= dbl other
struct K { static const int split; };
const int K::split = 1;               //= split yes
int r1 = from_call;                   //= r1 other
int r2 = over;                        //= r2 overflow
int r3 = vol;                         //= r3 other
int r4 = plain_int;                   //= r4 other
int r5 = table.a;                       //= r5 other
int r6 = table.b[1];                   //= r6 other
int r7 = K::split;                    //= r7 other
double r8 = dbl;                      //= r8 other
struct Dm { int a = 3; } r9 = {};     //= r9 other
Dm r13[3] = {{5}};                    //= r13 other
struct Bits { unsigned b : 3; } r10 = {8}; //= r10 other
struct Bits r11 = {7};                //= r11 yes
int f() { constexpr int local = 3; static int r12 = local; return r12; } //= r12 other
} // namespace constants

// A default member initializer that calls a function runs at start-up
// however the object is declared (WP-5909: not a question of side effects).
// Start-up code: every `other` row in all five, `unused` at -O0 only (at
// -O2 the variable is dropped).
namespace member_initializers {
int e();
struct G { int f = e(); };
static G unused{};                    //= unused other
static G used{};                      //= used other
inline G inline_var{};                //= inline_var other
struct Z { inline static G member{}; }; //= member other
template <class U> struct X { static G outside; inline static G inside{}; }; //= inside other
template <class U> G X<U>::outside{}; //= outside other
template struct X<int>;
template <class U> G variable{};      //= variable other
G *uses[] = {&used, &variable<int>};  //= uses yes
G array[2] = {};                      //= array other
struct Nested { int a; G g; } nested{1}; //= nested other
int read = G{}.f;                     //= read other
} // namespace member_initializers
