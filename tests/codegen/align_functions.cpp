// `-falign-functions=<n>`: the next power of two is the alignment of each function that has no
// `aligned` attribute, a thunk's too, and not of those that initialize variables (WP-6144; clang
// `LangOpts.FunctionAlignment`).
//@ args: -falign-functions=20
int f() { return 1; }
static int internal() { return 2; }
__attribute__((aligned(4))) int four() { return internal(); }
__attribute__((aligned(128))) int more() { return 1; }
struct S { S(); ~S(); int m(); int v = 3; };
int S::m() { return v; }
S::S() {}
S::~S() {}
S s;
thread_local S t;
int u() { return t.v; }
struct A { virtual int f(); int a; };
struct B { virtual int g(); int b; };
struct C : A, B { int g() override; };
int C::g() { return b; }
auto l = [](int x) { return x; };
int (*p)(int) = l;
template <class T> T same(T x) { return x; }
int z = same(2);
