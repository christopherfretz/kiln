// CWG 1558: `Nope` twins for instantiation-dependent `noexcept(sizeof(I *) > 0)`
// on function templates, member functions of class templates (called and
// queried), function pointer types, lambdas, and generic lambdas.
//@ expect: compile-fail
//@ oracle: gcc
//@ args: -std=c++23
//@ diag: 19 error "no type named 'Nope' in 'n::S'"
//@ diag: 22 error "no type named 'Nope' in 'n::S'"
//@ diag: 25 error "no type named 'Nope' in 'n::S'"
//@ diag: 29 error "no type named 'Nope' in 'n::S'"
//@ diag: 33 error "no type named 'Nope' in 'n::S'"
//@ diag: 38 error "no type named 'Nope' in 'n::S'"

struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
#define I void_t<typename T::Nope>

template <class T> int f(T) noexcept(sizeof(I *) > 0) { return 0; }
int u_f = f(n::S{});

template <class T> struct W { int m() noexcept(sizeof(I *) > 0) { return 0; } };
int u_m = W<n::S>{}.m();

template <class T> struct WQ { int m() noexcept(sizeof(I *) > 0) { return 0; } };
WQ<n::S> wq;
bool b_q = noexcept(wq.m());

template <class T> struct FP { void (*fp)() noexcept(sizeof(I *) > 0); };
FP<n::S> fp_obj;

template <class T> void fl(T) {
  auto l = []() noexcept(sizeof(I *) > 0) {};
  l();
}
void call_fl() { fl(n::S{}); }

auto gl = []<class T>(T) noexcept(sizeof(I *) > 0) { return 0; };
int u_gl = gl(n::S{});
