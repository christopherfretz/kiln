// Which initializers g++ runs no code for. All variables are used by their address.
int sink(int);
int fg(int);
extern int xg;
struct P { int a; int b; };
struct Q { P p; int c[2]; const char* s; };
struct Df { int a = 3; };
struct Cx { int v; constexpr Cx(int x) : v(x) {} };
struct Ds { int v; constexpr Ds() : v(1) {} constexpr ~Ds() {} };
union U { int a; float b; };
struct B { int a : 3; int b : 3; };
typedef int V __attribute__((vector_size(16)));
int nx(int) noexcept;
template <class T> T ft(T x) { return x; }
template <class T> T vt_three = 3;
enum K { k0, k1 };
enum class L { a, b };
constexpr int count(int n) { int s = 0; for (int i = 0; i < n; ++i) ++s; return s; }
constexpr int two(int x) { return x * 2; }
// None, literals, addresses and braces of these.
inline int zero;
inline int zeros[3];
inline const char* no_name;
inline int three = 3;
inline int minus = -3;
inline long widened = 3;
inline char letter = 'c';
inline bool yes = true;
inline double half = 1.5;
inline double minus_half = -1.5;
inline int empty{};
inline int braced{4};
inline int parens = (6);
inline int* null = nullptr;
inline int* null_zero = 0;
inline const char* text = "ab";
inline int* address = &three;
inline const int* const_address = &three;
inline int* elsewhere = &xg;
inline P pair = {1, 2};
inline P no_pair = {};
inline Q nested = {{1, 2}, {3}, "x"};
inline K enumerator = k1;
inline L scoped = L::b;
inline int from_enumerator = k1;
inline int array[3] = {1, 2, 3};
inline char chars[] = "abc";
inline const char* names[] = {"a", "b"};
inline int (*function)(int) = fg;
inline int (*function_address)(int) = &fg;
[[gnu::used]] inline int& reference = three;
[[gnu::used]] inline const int& const_reference = three;
inline double huge = 1e999;
inline float huge_minus = -1e99f;
inline char cut = 300;
inline unsigned char cut_minus = -1;
inline int cut_long = 3000000000;
inline unsigned not_negative = -1;
inline U either = {1};
inline B bits = {1, 9};
inline V vector = {1, 2, 3, 4};
inline wchar_t wide[4] = L"ab";
inline int* of_template = &vt_three<int>;
inline int (*function_template)(int) = ft<int>;
inline int (*nothrow)(int) = nx;
inline const volatile int* more_const = &three;
inline const void* untyped = &three;
inline void* untyped_array = array;
inline int* decayed = array;
inline thread_local int tls_zero;
inline K braced_enumerator{K::k1};
inline int* braced_address{&three};
inline int P::* no_member{};
inline thread_local int tls_three = 3;
thread_local int tls_plain = 5;
template <class T> T vt_zero;
template <class T> struct M { static T s; static inline T i = 3; static inline T* a = &s; };
template <class T> T M<T>::s = 4;
inline const void* locals() {
    static int l_zero; static int l_three = 3; static const char* l_text = "x";
    static int* l_address = &l_zero; static P l_pair = {1, 2};
    static const void* v[] = {&l_zero, &l_three, &l_text, &l_address, &l_pair}; return v;
}
// What a compiler folds or not.
inline _Complex double complex = {1.0, 2.0};
inline double by_zero = 1.0 / 0.0;
inline float overflow = 1e38f * 10;
inline float invalid = 0.0f / 0.0f;
inline int big = count(300000);
inline int called = two(4);
inline int sum = 1 + 2;
inline float narrowed = 1.5;
inline double from_int = 1;
inline P no_init;
inline Df member_init = {};
inline Cx object(3);
inline Cx objects[2] = {1, 2};
inline Ds destroyed;
inline double constant_sum = 1.5 + 2;
inline int* element = &array[1];
inline long as_long = (long)&three;
inline auto closure = [](int x) { return x; };
struct S {
    static inline double m_by_zero = 1.0 / 0.0; static inline int m_big = count(300000);
    static thread_local float m_overflow;
};
thread_local float S::m_overflow = 1e38f * 10;
template <class T> T vt_by_zero = T(1.0) / 0;
template <class T> T vt_big = count(300000);
thread_local float tls_overflow = 1e38f * 10;
thread_local float tls_invalid = 0.0f / 0.0f;
inline const void* folded_locals() {
    static double l_by_zero = 1.0 / 0.0; static int l_big = count(300000); static Cx l_object(3);
    static float l_overflow = 1e38f * 10;
    static const void* v[] = {&l_by_zero, &l_big, &l_object, &l_overflow}; return v;
}
inline int dynamic = sink(1);
const void* use() {
    static const void* v[] = {
        &zero, &zeros, &no_name, &three, &minus, &widened, &letter, &yes, &half, &minus_half, &empty,
        &braced, &parens, &null, &null_zero, &text, &address, &const_address, &elsewhere, &pair,
        &no_pair, &nested, &enumerator, &scoped, &from_enumerator, &array, &chars, &names, &function,
        &function_address, &reference, &const_reference, &decayed, &vt_three<int>, &vt_zero<int>,
        &M<int>::s, &M<int>::i, &M<int>::a, &by_zero, &overflow, &invalid, &big, &called, &sum,
        &narrowed, &from_int, &no_init, &member_init, &object, &objects, &destroyed, &constant_sum,
        &element, &as_long, &closure, &S::m_by_zero, &S::m_big, &vt_by_zero<double>,
        &vt_big<int>, &dynamic, &huge, &huge_minus, &cut, &cut_minus, &cut_long, &not_negative,
        &either, &bits, &vector, &wide, &of_template, &function_template, &nothrow, &more_const,
        &complex, &untyped, &untyped_array};
    tls_zero++; tls_three++; S::m_overflow++; tls_overflow++; tls_invalid++; tls_plain++;
    locals(); folded_locals(); return v;
}
// idle _Z3twoi _ZN1B{D1,D2,D5}Ev _ZN1P{C1,C2,C5,D1,D2,D5}Ev _ZN1Q{D1,D2,D5}Ev _ZN1U{D1,D2,D5}Ev
// idle _ZN2Cx{C1,C2,C5}EOS_ _ZN2Cx{C1,C2,C5}ERKS_ _ZN2Cx{C1,C2,C5}Ei _ZN2Cx{D1,D2,D5}Ev
// idle _ZN2Df{D1,D2,D5}Ev _ZN2Ds{C1,C2,C5}Ev _ZN7closureMUliE_4_FUNEi
// idle _ZN7closureMUliE_{D1,D2,D5}Ev _ZNK7closureMUliE_clEi _ZNK7closureMUliE_cvPFiiEEv
// idle braced_address braced_enumerator no_member
// left _ZGV10vt_by_zeroIdE
// left _ZGV3big
// left _ZGV6vt_bigIiE
// left _ZGV7by_zero
// left _ZGV7invalid
// left _ZGV8overflow
// left _ZGV9destroyed
// left _ZGVN1S5m_bigE
// left _ZGVN1S9m_by_zeroE
// left _ZGVZ13folded_localsvE10l_overflow
// left _ZGVZ13folded_localsvE5l_big
// left _ZGVZ13folded_localsvE9l_by_zero
// left _ZTH11tls_invalid
// left _ZTH12tls_overflow
// left _ZTHN1S10m_overflowE
// left _ZTW11tls_invalid
// left _ZTW12tls_overflow
// left _ZTWN1S10m_overflowE
