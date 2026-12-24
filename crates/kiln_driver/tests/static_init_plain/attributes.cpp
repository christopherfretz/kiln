// The allow-list of attributes: a function or variable with a written
// attribute off the list has no plain address and is no plain constant,
// whatever kiln does with the attribute (keeps it, ignores it, does not
// know it) and whichever declaration it is on. The harmless ones change
// nothing. `//= name word` names the expected word of variable `name`.
// `lost1` holds the address of an undefined weak symbol in clang 19 and 22,
// `after` that of a weak variable in g++ 13, 14 and 16.1.
#define A(x) __attribute__((x))
typedef int *P;
typedef int (*F)();

// Written on an explicit instantiation, where kiln drops it (`weak_import`
// on a declaration: WP-6064) or the grammar gives it no place.
namespace explicit_instantiation {
template <class T> int v = 1;                             //= v yes
template <class T> int f() { return 1; }
extern template A(weak_import) int v<int>;
extern template A(nosuch) int v<char>;
extern template int v<long>;
template A(weak_import) int f<int>();
template A(nosuch) int f<char>();
template int f<long>() A(nosuch);
template A(visibility("hidden")) int f<short>();
P lost1 = &v<int>;                                        //= lost1 other
P b1 = &v<char>;                                          //= b1 other
P b2 = &v<long>;                                          //= b2 yes
F lost2 = f<int>;                                         //= lost2 other
F b3 = f<char>;                                           //= b3 other
F b4 = f<long>;                                           //= b4 other
F b5 = f<short>;                                          //= b5 yes
} // namespace explicit_instantiation

// Unknown, ignored and dropped by a check, by each syntax and at each place.
namespace dropped {
A(nosuch) extern int gnu;
[[vendor::nosuch]] extern int cxx;
extern int behind A(nosuch);
extern int two A(nosuch), one;
int first();
A(nosuch) int first();
extern int defined = 5;                                   //= defined yes
A(weak) extern int defined;
struct S {
    A(nosuch) static int f();
    static int v A(nosuch);
};
template <class T> struct X { A(nosuch) static int f() { return 1; } };
template <class T> A(nosuch) int t = 1;                   //= t yes
template <class T> int t<T *> = 2;                        //= t yes
A(nosuch) constexpr int k = 5;                            //= k yes
struct Y { A(nosuch) friend int befriended(); };
int befriended();
P a1 = &gnu;                                              //= a1 other
P a2 = &cxx;                                              //= a2 other
P a3 = &behind;                                           //= a3 other
P a4 = &two;                                              //= a4 other
P a5 = &one;                                              //= a5 yes
F a6 = first;                                             //= a6 other
P after = &defined;                                       //= after other
F a7 = S::f;                                              //= a7 other
P a8 = &S::v;                                             //= a8 other
F a9 = X<int>::f;                                         //= a9 other
P a10 = &t<int>;                                          //= a10 other
P a11 = &t<int *>;                                        //= a11 other
int a12 = k;                                              //= a12 other
F a13 = befriended;                                       //= a13 other
P block() {
    A(nosuch) extern int local;
    static P a14 = &local;                                //= a14 other
    return a14;
}
} // namespace dropped

// Harmless, kept and dropped alike.
namespace harmless {
A(unused) A(used) A(aligned(64)) int v A(visibility("hidden")) = 1; //= v yes
[[deprecated, nodiscard]] A(cold) A(noclone) A(noinline) int f();
A(noipa) A(externally_visible) A(const) A(nothrow) int g() { return 1; }
[[maybe_unused]] constexpr int k A(unused) = 5;           //= k yes
P a1 = &v;                                                //= a1 yes
F a2 = f;                                                 //= a2 yes
F a3 = g;                                                 //= a3 yes
int a4 = k;                                               //= a4 yes
// The ones that need arguments of their own.
A(externally_visible) A(access(read_only, 1)) A(alloc_size(2)) A(alloc_align(2)) A(flatten)
A(format(printf, 1, 3)) A(no_icf) A(optimize(2)) void *h(const char *, int, ...);
A(format_arg(1)) const char *i(const char *);
A(require_constant_initialization) int w = 1;             //= w yes
extern "C" int abs(int); // `builtin`, by its name
void *(*a6)(const char *, int, ...) = h;                  //= a6 yes
const char *(*a7)(const char *) = i;                      //= a7 yes
P a8 = &w;                                                //= a8 yes
int (*a9)(int) = abs;                                     //= a9 yes
// An attribute of a type says nothing about the address of an object.
struct A(nosuch) A(packed) T { char c; int i; };
extern T object;
T *a5 = &object;                                          //= a5 yes
} // namespace harmless

// An alias has the address of its target, which can be anything.
namespace aliases {
extern "C" {
int target() { return 1; }
typedef F Resolver();
F pick() { return target; }
int resolved() A(ifunc("pick"));
int plain_alias() A(alias("target"));
int resolved_alias() A(alias("resolved"));
}
F a1 = target;                                            //= a1 yes
F a2 = plain_alias;                                       //= a2 other
F a3 = resolved_alias;                                    //= a3 other
} // namespace aliases

// A symbol named by hand can be a weak one, or one chosen at load time.
namespace labels {
int f() asm("resolved");
extern int v asm("other_name");
int later();
int later() asm("later_name");
extern const int k asm("constant_name") = 5;              //= k yes
F a1 = f;                                                 //= a1 other
P a2 = &v;                                                //= a2 other
F a3 = later;                                             //= a3 other
int a4 = k;                                               //= a4 yes
// Where this compiler does not take the label, nothing on the entity counts.
template <class T> int spec();
template <> int spec<int>() asm("spec_name");
template <class T> int vspec = 1;                         //= vspec yes
template <> int vspec<int> asm("vspec_name") = 2;         //= vspec yes
template <class T> int vspec<T *> asm("partial_name") = 3; //= vspec yes
template <class T> int inst() { return 1; }
template int inst<int>() asm("inst_name");
struct S { friend int befriended() asm("friend_name"); };
int befriended();
F a5 = spec<int>;                                         //= a5 other
P a6 = &vspec<int>;                                       //= a6 other
P a7 = &vspec<int *>;                                     //= a7 other
P a8 = &vspec<char>;                                      //= a8 yes
F a9 = inst<int>;                                         //= a9 other
F a10 = befriended;                                       //= a10 other
} // namespace labels

// A member template that was specialized itself takes over what the member
// of the class template carries, and nothing of an unrelated function.
namespace member_templates {
A(target("avx2")) int unrelated() { return 1; }
A(availability(macos, introduced = 10.4)) int elsewhere();
template <class T> struct C {
    template <class U> static int v;                      //= v yes
    template <class U> A(nosuch) static int w;            //= w yes
    template <class U> static int f() { return 1; }
    template <class U> A(target("avx2")) static int g() { return 1; }
};
template <class T> template <class U> int C<T>::v = 1;
template <class T> template <class U> int C<T>::w = 1;
template <> template <class U> int C<int>::v = 3;
template <> template <class U> int C<int>::w = 3;
template <> template <class U> int C<int>::f() { return 3; }
template <> template <class U> int C<int>::g() { return 3; }
P a1 = &C<int>::v<int>;                                   //= a1 yes
P a2 = &C<int>::w<int>;                                   //= a2 other
F a3 = C<int>::f<int>;                                    //= a3 yes
F a4 = C<int>::g<int>;                                    //= a4 other
F a5 = unrelated;                                         //= a5 other
F a6 = elsewhere;                                         //= a6 other
} // namespace member_templates
