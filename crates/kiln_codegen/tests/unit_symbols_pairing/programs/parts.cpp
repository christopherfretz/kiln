// Parts of objects, and parameters declared `auto`, of class templates.
struct A { int a; int b; };
struct D : A { int c; };
int arr[3];
A ga;
D gd;
int gx;
extern const char hello[];
const char hello[] = "hi";
extern const char h2[3];
const char h2[3] = "ab";
extern int undef[];
int fi(int) { return 1; }
struct M { int m; int f() { return 1; } };
template <int* P> int p() { return 1; }
template <int& P> int r() { return 1; }
template <const int* P> int cp() { return 1; }
template <const char* P> int cc() { return 1; }
template <auto P> struct AP { int g() { return 1; } };
template <class T, T P> struct TP { int g() { return 1; } };
template <class T, T* P> struct TQ { int g() { return 1; } };
template <auto... P> struct APP { int g() { return 1; } };
template <const int& P> struct CR { int g() { return 1; } };
template <const int* P> struct CP { int g() { return 1; } };
template <decltype(auto) P> struct DA { int g() { return 1; } };
template <int* P> struct IP { int g() { return 1; } };
template <void (*F)()> struct FV { int g() { return 1; } };
void nx() noexcept {}
int use() {
    return p<&ga.a>() + p<&ga.b>() + r<ga.a>() + r<arr[0]>() + p<&arr[0]>() + cp<arr>() +
        cc<hello>() + cc<h2>() + p<undef>() + p<&gd.b>() + AP<&gx>().g() + AP<fi>().g() +
        AP<&fi>().g() + AP<&M::m>().g() + AP<&M::f>().g() + AP<nullptr>().g() +
        AP<(int*)nullptr>().g() + AP<&arr[1]>().g() + AP<arr>().g() + AP<(const int*)&gx>().g() +
        TP<int*, &gx>().g() + TP<const int*, &gx>().g() + TP<int M::*, &M::m>().g() + TP<int M::*,
        nullptr>().g() + TQ<int, &gx>().g() + TQ<const int, &gx>().g() + APP<&gx, 1, 'c',
        &fi>().g() + CR<gx>().g() + CP<&gx>().g() + DA<(gx)>().g() + DA<&gx>().g() +
        IP<&ga.a>().g() + IP<nullptr>().g() + FV<nx>().g() + CP<nullptr>().g() + AP<'c'>().g() +
        AP<1.5>().g();
}
