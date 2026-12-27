// Entities around other entities: tags and scopes that come in late.
#define TAG(...) __attribute__((abi_tag(__VA_ARGS__)))
int sink(int);
struct TAG("t") T { int v; };
struct Base { int v; T get(int) const { return T(); } }; struct Derived : Base, T { using Base::get; int own(int) { return 1; } };
template <class A> struct Hold { typedef A type; A a; struct In { int g(A) { return 1; } }; };
int alias_member(Hold<T>::type, Hold<int>::type) { return 1; }
int in_member(Hold<T>::In, Hold<T>::In*) { return 1; }
int with_default(int a = T{3}.v, T* p = nullptr) { return 1; }
template <class A = T> int default_argument(int) { return 1; }
template <class A, class B = Hold<A>> struct Two { int g(B) { return 1; } static B b; };
template <class A, class B> B Two<A, B>::b;
template <class... A> int expand(Hold<A>...) { return 1; }
template <class A> int result_only(int) { return 1; }
template <class A> A plain_result(int) { return A(); }
template <class A> Hold<A> held_result(int) { return Hold<A>(); }
inline int tagged_local(T) { static int n = sink(1); struct L { int g(int) { return 1; } }; return n + L().g(1); }
inline T result_local(int) { static int n = sink(1); struct L { int g(int) { return 1; } }; return T{n + L().g(1)}; }
TAG("f") inline int function_local(int) { static int n = sink(1); struct L { int g(int) { return 1; } }; return n + L().g(1); }
namespace v { inline namespace TAG("n") w { inline int f(int) { static int n = sink(1); struct L { int g(int) { return 1; } }; return n + L().g(1); }
  inline int nv = sink(1); template <class A> A nt(A a) { return a; } struct C { int m(int) { static int k = sink(1); return k; } static inline int s = sink(2); }; } }
namespace TAG("o") outer { int of(int) { return 1; } struct OC { OC(int) {} ~OC() {} int m(OC*) { return 1; } }; int ov = 1; enum E { e }; }
int outer_type(outer::OC*, outer::E, v::C&) { return 1; }  outer::OC* outer_result(int) { return nullptr; }
struct TAG("a", "b") AB { int m(AB) { return 1; } }; AB ab(int) { return AB(); } int ab_param(AB, T) { return 1; }  AB ab_both(T) { return AB(); }
TAG("z", "a") int sorted(int) { return 1; }
inline T tv; inline T tv_tls_like[2]; inline T* tv_pointer = &tv; inline AB abv;
struct Mem { static T s; static T* p; static AB a; T field; T operator+(int) { return T(); } T& operator[](T) { return field; } operator AB() { return AB(); } };
T Mem::s; T* Mem::p; AB Mem::a;
inline auto lambda = [](int x) { return x; };
int use_lambda(T t) { auto l = [t](int x) { return x + t.v; }; auto g = [](auto x) { return 1; }; return l(1) + g(1) + g(t); }
inline int use_inline_lambda(T t) { auto l = [t](int x) { return x + t.v; }; return l(1); }
template <class F> int call(F f) { return f(1); }
const void* use() {
  Derived d; d.get(1); d.own(1); Hold<T>::In i; i.g(T()); default_argument(1); Two<T> two; two.g(Hold<T>()); expand(Hold<T>(), Hold<int>()); result_only<T>(1); plain_result<T>(1); plain_result<AB>(1); held_result<T>(1);
  lambda(1); tagged_local(T()); result_local(1); function_local(1); v::f(1); v::nv++; v::nt(1); v::nt(T()); v::C c; c.m(1); c.s++; outer::OC oc(1); oc.m(&oc); AB x; x.m(x);
  Mem m; m + 1; m[T()]; (AB)m; use_inline_lambda(T()); call([](int) { return 1; }); call([](int) -> int { return T().v; });
  static const void* a[] = {&tv, tv_tls_like, &tv_pointer, &abv, &lambda, &two.b}; return a; }
// left _Z4callIZ3usevEUliE0_EiT_
// left _Z4callIZ3usevEUliE_EiT_
// left _ZZ10use_lambda1TB1tENKUlT_E_clIS_EEDaS0_
// left _ZZ10use_lambda1TB1tENKUlT_E_clIiEEDaS0_
// left _ZZ10use_lambda1TB1tENKUliE_clEi
// left _ZZ3usevENKUliE0_clEi
// left _ZZ3usevENKUliE_clEi
