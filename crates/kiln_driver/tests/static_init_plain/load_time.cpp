// The attributes that let an address be null, or be chosen at load time
// (`weak`, `weak_import`, `selectany`, `target_clones`), on a variable
// template, a function template, a member template and a member of a class
// template, on the first declaration, a later one, a specialization or the
// template alone. A read of a `weak` constant is off the list too.
// `//= name word` names the expected word of variable `name`.
// clang 19 and 22 run start-up code for the variables `r...` and for
// `X<int>::n`, which read a constant that is itself `weak`; g++ 13, 14 and
// 16.1 run none (x86_64, C++17 to C++23, -O0 and -O2).
#define WEAK __attribute__((weak))
#define SELECT __attribute__((selectany))
#define IMPORT __attribute__((weak_import))
typedef int *P;
typedef int (*F)();

// Without an attribute.
namespace none {
template <class T> const int c = 5;                       //= c yes
template <class T> int v;                                 //= v yes
template <class T> int f() { return 1; }
struct S { template <class T> static const int c = 5; template <class T> static int f() { return 1; } };
int b1 = c<int>;                                          //= b1 yes
int b2 = S::c<int>;                                       //= b2 yes
P a1 = &v<int>;                                           //= a1 yes
F a2 = f<int>;                                            //= a2 yes
F a3 = S::f<int>;                                         //= a3 yes
} // namespace none

// On the variable template.
namespace variable_template {
template <class T> WEAK extern const int c = 5;           //= c yes
template <class T> WEAK inline const int ci = 5;          //= ci yes
template <class T> WEAK int v = 5;                        //= v yes
template <class T> SELECT int s = 5;                      //= s yes
template <class T> extern int i IMPORT;
int r1 = c<int>;                                          //= r1 other
int r2 = ci<int>;                                         //= r2 other
P a1 = &v<int>;                                           //= a1 other
P a2 = &s<int>;                                           //= a2 other
P a3 = &i<int>;                                           //= a3 other
template <class T> struct X { static P m; static int n; };
template <class T> P X<T>::m = &v<T>;                     //= m other
template <class T> int X<T>::n = ci<T>;                   //= n other
const void *use[] = {&X<int>::m, &X<int>::n};             //= use other
} // namespace variable_template

// On a later declaration of it, and on the first of two. After the
// definition this compiler ignores the attribute with a warning, as clang
// does, and in g++ 13, 14 and 16.1 `x` is a weak symbol.
namespace redeclared {
template <class T> extern int v;                          //= v yes
template <class T> WEAK int v = 5;
template <class T> WEAK extern int w;                     //= w yes
template <class T> int w = 5;
extern int x = 5;                                         //= x yes
WEAK extern int x;
P a1 = &v<int>;                                           //= a1 other
P a2 = &w<int>;                                           //= a2 other
P a3 = &x;                                                //= a3 other
} // namespace redeclared

// On a specialization only, and on the template only.
namespace specialization {
template <class T> int v = 5;                             //= v yes
template <> WEAK int v<char> = 6;                         //= v yes
template <class T> WEAK int v<T *> = 7;                   //= v yes
template <class T> WEAK inline const int c = 5;
template <> inline const int c<char> = 6;                 //= c yes
template <class T> inline const int c<T *> = 7;           //= c yes
template <class T> inline const int d = 5;                //= d yes
template <class T> WEAK inline const int d<T *> = 7;      //= d yes
P a1 = &v<int>;                                           //= a1 yes
P a2 = &v<char>;                                          //= a2 other
P a3 = &v<int *>;                                         //= a3 other
int b1 = c<char>;                                         //= b1 other
int b2 = c<int *>;                                        //= b2 other
int b3 = d<int>;                                          //= b3 yes
int r1 = d<int *>;                                        //= r1 other
} // namespace specialization

// On a static member template, and on a member of a class template.
namespace members {
struct S {
    template <class T> WEAK static const int c = 5;
    template <class T> WEAK static int v;                 //= v yes
    template <class T> SELECT static int s;               //= s yes
    template <class T> WEAK static int f() { return 1; }
    template <class T> static int later;                  //= later yes
};
template <class T> int S::v = 5;
template <class T> int S::s = 5;
template <class T> WEAK int S::later = 5;
template <class T> struct C {
    WEAK static const int c = 5;
    template <class U> WEAK static const int cc = 5;
    template <class U> WEAK static int f() { return 1; }
};
int r1 = S::c<int>;                                       //= r1 other
int r2 = C<int>::cc<int>;                                 //= r2 other
int r3 = C<int>::c;                                       //= r3 other
P a1 = &S::v<int>;                                        //= a1 other
P a2 = &S::s<int>;                                        //= a2 other
P a3 = &S::later<int>;                                    //= a3 other
F a4 = S::f<int>;                                         //= a4 other
F a5 = C<int>::f<int>;                                    //= a5 other
} // namespace members

// On a member template of a class template: seen through its partial
// specialization, and where the member template itself was specialized (weak
// in clang). From there no way leads back to the class template's member:
// the member templates of the same name count.
namespace specialized_members {
template <class T> struct C {
    template <class U> WEAK static int v;                 //= v yes
    template <class U> WEAK static int f();
};
template <class T> template <class U> int C<T>::v = 1;
template <class T> template <class U> int C<T>::v<U *> = 2; //= v yes
template <class T> template <class U> int C<T>::f() { return 1; }
template <> template <class U> int C<int>::v = 3;
template <> template <class U> int C<int>::f() { return 3; }
template <class T> struct M { template <class U> static int v; }; //= v yes
template <class T> template <class U> int M<T>::v = 1;
template <> template <class U> int M<int>::v = 3;
template <class T> struct N { struct In { template <class U> WEAK static int v; }; }; //= v yes
template <class T> template <class U> int N<T>::In::v = 1;
template <> template <class U> int N<int>::In::v = 3;
template <> struct M<char> { template <class U> static int v; }; //= v yes
template <class U> int M<char>::v = 4;
P a1 = &C<long>::v<int>;                                  //= a1 other
P a2 = &C<long>::v<int *>;                                //= a2 other
P a3 = &C<int>::v<int>;                                   //= a3 other
F a4 = C<int>::f<int>;                                    //= a4 other
P a5 = &M<long>::v<int>;                                  //= a5 yes
P a6 = &M<int>::v<int>;                                   //= a6 yes
P a7 = &N<int>::In::v<int>;                               //= a7 other
P a8 = &M<char>::v<int>;                                  //= a8 yes
} // namespace specialized_members

// Function templates.
namespace functions {
template <class T> WEAK int f() { return 1; }
template <class T> int later();
template <class T> WEAK int later() { return 1; }
template <class T> int g() { return 1; }
template <> WEAK int g<char>() { return 2; }
template <class T> WEAK int h() { return 1; }
template <> int h<char>() { return 2; }
template <class T> struct X { __attribute__((target_clones("avx2", "default"))) static int clones() { return 1; } };
F a1 = f<int>;                                            //= a1 other
F a2 = later<int>;                                        //= a2 other
F a3 = g<int>;                                            //= a3 yes
F a4 = g<char>;                                           //= a4 other
F a5 = h<char>;                                           //= a5 other
F a6 = X<int>::clones;                                    //= a6 other
} // namespace functions
