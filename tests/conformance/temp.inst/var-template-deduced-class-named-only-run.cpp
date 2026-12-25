//@ expect: run
//@ std: c++20
//@ stdout: 20 21 22 23 24 25 26 | ~26 ~25 ~24 ~23 ~22 ~21 ~20
// WP-6004: a variable template whose type is a class template's name without its
// arguments ([dcl.type.class.deduct]) follows the rule of `auto`: a
// specialization that is only named is neither started nor destroyed. g++ 14 and
// 16.1 start some of those that are only named.
extern "C" int printf(const char *, ...);
int gone(int i) { return printf(i == 20 ? " ~%d\n" : " ~%d", i); }
int e(int i) { return printf("%d ", i), i; }
template <class T> struct W { T t; W(T x) : t(x) {} ~W() { gone(t); } };
namespace n { template <class T> struct Q { T t; int i; Q(T x) : t(x), i(e(x)) {} ~Q() { gone(i); } }; }
template <class T> struct A { T t; };
template <class T> A(T) -> A<T>;
template <class T> struct List { T t[2]; List(T a, T b) : t{a, b} {} ~List() {} };

template <int I, class T = short> inline W v(T(e(I)));
template <int I, class T = short> W plain = W(T(e(I)));
template <int I, class T = short> static const W constant{T(e(I))};
template <int I, class T = int> inline n::Q scoped(T{I});
template <int I, class T = short> [[gnu::used]] inline W kept(T(e(I)));
template <int I, class T, int = 0> inline W partial(T(0));
template <int I, class T> inline W partial<I, T, 1> = W(T(e(I)));
struct M { template <int I, class T = short> static inline W member = W(T(e(I))); };
template <int I, class T = short> inline A aggregate{T(e(I))};
template <int I, class T = short> inline List list{T(e(I)), T(e(I))};

using Type = decltype(v<1>);
int size = sizeof(plain<2>) + sizeof(constant<2>) + sizeof(list<2>);
bool requirement = requires { scoped<3>; aggregate<3>; };
bool excepts = noexcept(kept<4>);
template <class T> void discards() { if constexpr (sizeof(T) == 1) (void)&v<5>; }
template void discards<int>();
void defaults(const void * = &partial<6, short, 1>) {}
template <class T> void never() { (void)&M::member<7>; }
template <class T> bool dependent = requires(T) { list<8>; };
bool d = dependent<int>;

int main() {
  int n = v<20>.t + plain<21>.t + constant<22>.t + scoped<23>.i + kept<24>.t + partial<25, short, 1>.t +
          M::member<26>.t;
  printf("%s", n == 161 ? "|" : "wrong");
}
