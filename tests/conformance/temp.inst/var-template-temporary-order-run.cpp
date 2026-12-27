//@ expect: run
//@ std: c++20
//@ skip(gcc): g++ 13, 14 and 16 use the operands of most of these expressions before the functions
// WP-5674: the uses made by the default arguments, the default member
// initializers, the conversions and the temporaries of an expression in a
// template come in clang's order (22 and 19). An aggregate's base is
// initialized before the use of its destructor, a member after
// ([dcl.init.aggr]/8), and a reference member uses no destructor. The order is
// unspecified ([basic.start.dynamic]/1), but programs see it: each variable is
// numbered as it is used, `v<0>` and `v<1>`, in default arguments, where the
// calls are written.
extern "C" int printf(const char *, ...);
int order[100], count;
struct T { int id; T(int n) : id(n) { order[count++] = n; } };
template<int N> T v = T(N);
#define V(N) v<N>.id
template<class T, int C, int D> struct Default { int id; Default(int a = V(C)) : id(a + V(D)) {} };
template<class T, int N> struct Dtor { int id; Dtor(int a) : id(a) {} ~Dtor() { id = V(N); } int f() { return id; } };
struct Based : Dtor<int, 5> { int n; };
struct Refers { Dtor<int, 90> &r; int n; };
int buffer;
Dtor<int, 90> &get() { return reinterpret_cast<Dtor<int, 90> &>(buffer); }
struct Converts { int id; template<class T> operator T() const { return id + V(9); } };
int add(int a, int b) { return a + b; }
struct Member { int a; int b = V(14); };
int two(Member a, int b) { return a.a + b; }
template<class T, int N> struct Call { int operator()(int a) const { return a + V(N); } };
template<class T, int N> struct ToInt { int id; operator int() const { return id + V(N); } };
struct Templated { int id; template<class T> Templated(T t, int a = V(1)) : id(t + a + V(22)) {} };
template<class T, int C, int D> struct Both { int id; Both(int a) : id(a + V(C)) {} ~Both() { id = V(D); } };
struct BaseAndMember : Both<int, 25, 26> { Both<int, 28, 27> m; };
template<class T> struct Aggregate { int id; ~Aggregate() { id = V(91); } };
struct RefersAggregate { Aggregate<int> &r; int n; };
int storage[sizeof(Aggregate<int>)];
Aggregate<int> &get_aggregate() { return reinterpret_cast<Aggregate<int> &>(storage); }
int take(RefersAggregate r) { return r.n; }
template<class U> int defaults() { return Default<int, 0, 2>().id; }
template<class U> int base() { return Based{V(3), V(4)}.n; }
template<class U> int refers() { return Refers{get(), V(6)}.n; }
template<class U> int converts() { return add(Converts{V(7)}, V(8)); }
template<class U> Dtor<int, 11> returns() { return Dtor<int, 11>{V(10)}; }
template<class U> int member() { return two({V(12)}, V(13)); }
template<class U> int call() { return Call<int, 16>{}(ToInt<int, 17>{V(15)}); }
template<class U> int initializes() { Dtor<int, 19> x = Dtor<int, 19>{V(18)}; return x.f(); }
template<class U> int statement() { Dtor<int, 20>{V(21)}; return 0; }
template<class U> int templated() { return Templated(0).id; }
template<class U> int base_and_member() { return BaseAndMember{V(23), V(24)}.m.id; }
template<class U> int refers_aggregate() { return RefersAggregate{get_aggregate(), V(29)}.n; }
template<class U> int argument() { return take({get_aggregate(), V(30)}); }
int main() {
  defaults<int>(), base<int>(), refers<int>(), converts<int>(), returns<int>(), member<int>(), call<int>(), initializes<int>(), statement<int>();
  templated<int>(), base_and_member<int>(), refers_aggregate<int>(), argument<int>();
  for (int i = 0; i < count; ++i)
    if (order[i] != i) return printf("%d is number %d\n", order[i], i), 1;
  return count == 31 ? 0 : 2;
}
