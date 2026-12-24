// A read of a constant that is declared more than once. g++ takes the value
// from the declaration that the name finds, so the constant is on the
// closed list only if every declaration of it has the initializer, apart
// from the definition of a static data member outside its class.
// `runs code` below: g++ 13, 14 and 16.1 initialize the reader at program
// start, or on first use behind a guard, while clang 19 and 22 emit static
// data, except for `a4` in `c_linkage`, which they start too. Measured at
// -O0 and -O2 as C++17, C++20 and C++23, for x86_64 and for aarch64 (there
// without g++ 16.1). `no compiler does`: none of them runs code, and the
// promise is only not made.
// `//= name word` names the expected word of variable `name`.
enum E { E5 = 5 };
int ob, arr[9];                                           //= ob yes  //= arr yes

// Declared once.
namespace once {
extern const int k = 5;                                   //= k yes
extern "C" const int c_once = 4;                          //= c_once yes
int *f() { static int a = k; return &a; }                 //= a yes
int b = c_once;                                           //= b yes
int *g() { static int *p = &arr[k]; return p; }           //= p yes
} // namespace once

// `extern` in a block hides the declaration with the value: runs code.
namespace block {
extern const int k = 5;                                   //= k yes
static const int s = 5;                                   //= s yes
constexpr int c = 5;                                      //= c yes
extern const E e = E5;                                    //= e yes
extern constexpr int *q = &ob;                            //= q yes
struct P { int a, b; };
int *f1() { extern const int k; static int a = k; return &a; }           //= a other
int *f2() { extern const int s; static int a = s; return &a; }           //= a other
int *f3() { extern const int c; static int a = c + 1; return &a; }       //= a other
E *f4() { extern const E e; static E a = e; return &a; }                 //= a other
int **f5() { extern int *const q; static int *a = q; return &a; }        //= a other
int **f6() { extern const int k; static int *a = &arr[k]; return &a; }   //= a other
P *f7() { extern const int k; static P a = {k, 1}; return &a; }          //= a other
int *f8() { { extern const int k; { static int a[2] = {k, k}; return a; } } } //= a other
template <class T> T *f9() { extern const int k; static T a = k; return &a; } //= a other
int *u9() { return f9<int>(); }
inline int *f10() { extern const int k; static int a = k; return &a; }   //= a other
int *u10() { return f10(); }
int *f11() { return [] { extern const int k; static int a = k; return &a; }(); } //= a other
struct M { static int *m() { extern const int k; static int a = k; return &a; } }; //= a other
int *u12() { return M::m(); }
// No compiler does: the name finds the declaration with the value.
int outside = k;                                          //= outside other
int *f13() { extern const int k; static int a = block::k; return &a; }   //= a other
} // namespace block

// One entity with C language linkage in two namespaces ([dcl.link]/6). The
// reads through `without` run code, those through `with` do not.
namespace with { extern "C" const int kk = 4; extern "C" { constexpr int *qq = &ob; } } //= kk yes  //= qq yes
namespace without { extern "C" const int kk; extern "C" int *const qq; }
namespace c_linkage {
int a1 = without::kk;                                     //= a1 other
int a2[2] = {1, without::kk};                             //= a2 other
int *a3 = &arr[without::kk];                              //= a3 other
int *a4 = without::qq;                                    //= a4 other
template <class T> struct X { static T m; };
template <class T> T X<T>::m = without::kk;               //= m other
int *a5[] = {&X<int>::m};                                 //= a5 yes
using without::kk;
int a6 = kk;                                              //= a6 other
int a7 = with::kk;                                        //= a7 other
} // namespace c_linkage

// Again in the same scope: no compiler does.
namespace same_scope {
extern const int k = 5;                                   //= k yes
extern const int k;
int a = k;                                                //= a other
} // namespace same_scope

// A static data member: its definition outside the class repeats no value,
// and every compiler reads the one in the class.
namespace members {
struct S { static const int k = 3; static constexpr int c = 4; };        //= k yes  //= c yes
const int S::k;
constexpr int S::c;
int a1 = S::k;                                            //= a1 yes
int a2 = S::c;                                            //= a2 yes
template <class T> struct X { static const int k = 3; struct N { static const int n = 3; }; }; //= k yes //= n yes
template <class T> const int X<T>::k;
template <class T> const int X<T>::N::n;
int a3 = X<int>::k;                                       //= a3 yes
int a4 = X<int>::N::n;                                    //= a4 yes
template <class T> struct X<T *> { static const int k = 4; }; //= k yes
template <class T> const int X<T *>::k;
int a5 = X<int *>::k;                                     //= a5 yes
struct V { template <class T> static const int v = 6; };
template <class T> const int V::v;
int a6 = V::v<int>;                                       //= a6 yes
// Explicit instantiation. No compiler runs code; that of the member is a
// declaration of it without the initializer.
template <class T> struct I { static const int k = 3; };  //= k yes
template <class T> const int I<T>::k;
template struct I<int>;
template const int I<long>::k;
int a7 = I<int>::k;                                       //= a7 yes
int a8 = I<long>::k;                                      //= a8 other
} // namespace members

// An explicit specialization without an initializer declares the member
// without a value: the reads run code. (No valid program defines such a
// member in g++, so this is seen in the object file only.)
namespace specialized {
template <class T> struct X { static const int k = 3; struct N { static const int n = 3; }; };
template <> const int X<char>::k;
template <> const int X<char>::N::n;
int a1 = X<char>::k;                                      //= a1 other
int a2 = X<char>::N::n;                                   //= a2 other
int a3[2] = {X<char>::k, 1};                              //= a3 other
int *a4 = &arr[X<char>::k];                               //= a4 other
template <class T> struct Y { static int m; };
template <class T> int Y<T>::m = X<T>::k;                 //= m other
int *a5[] = {&Y<char>::m};                                //= a5 yes
int *f() { static int a = X<char>::k; return &a; }        //= a other
int a6 = X<int>::k;                                       //= a6 yes
template <class T> struct X<T *> { static const int k = 4; };
template <> const int X<int *>::k;
int a7 = X<int *>::k;                                     //= a7 other
// A variable template's explicit specialization is a variable of its own.
template <class T> constexpr int v = 1;
template <> constexpr int v<char> = 2;                    //= v yes
int a8 = v<char>;                                         //= a8 yes
template <class T> extern const int w;
template <> const int w<char> = 2;                        //= w yes
int a9 = w<char>;                                         //= a9 yes
} // namespace specialized
