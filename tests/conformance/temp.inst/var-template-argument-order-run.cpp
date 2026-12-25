//@ expect: run
//@ std: c++20
//@ skip(clang): clang 22 and 19 instantiate a variable named as a template argument in a template only if something else uses it
//@ skip(gcc): g++ 13, 14 and 16 instantiate them all, but in another order
// WP-5674: a variable template specialization named as a non-type template
// argument in a template is a use ([basic.def.odr]/3, [temp.inst]/8), made by
// the instantiation at the place of the argument: before what the rest of the
// body uses, once, not in a discarded statement, and for the arguments in a
// base class, a member, a default member initializer and the initializer of a
// static data member with that class or initializer. An alias template and a
// default argument outside a template use theirs where they are written.
extern "C" int printf(const char *, ...);
int order[100], count;
struct T { int id; T(int n) : id(n) { order[count++] = n; } };
template<int N> T v = T(N);
// Names the variable and does not read it.
template<T *P> struct E { enum { e }; static int f() { return 0; } };
int with_default(int a = E<&v<1>>::f()) { return a; }
template<class U> using Alias = E<&v<2>>;
template<class U> auto deduced() { return U() + v<6>.id; }
template<class U> int before_variable() { E<&v<3>> e; (void)e; return v<4>.id; }
template<class U> int before_function() { E<&v<5>> e; (void)e; return deduced<U>(); }
template<class U> struct K { static const int k; };
template<class U> int after_nested() { int r = K<U>::k; E<&v<8>> e; (void)e; return r; }
template<class U> const int K<U>::k = (v<7>.id, 1);
template<class U> int discarded() {
  if constexpr (sizeof(U) == 1) { E<&v<10>> e; (void)e; }
  int r = v<9>.id;
  E<&v<10>> e;
  (void)e;
  return r;
}
template<class U> struct Derived : E<&v<11>> { E<&v<12>> m; };
template<class U> int base() { Derived<U> b; (void)b; return v<13>.id; }
template<class U> struct Initialized { int a = E<&v<14>>::f() + v<15>.id; };
template<class U> int member_initializer() { return Initialized<U>{}.a; }
template<class U> struct Static { static int s; };
template<class U> int Static<U>::s = E<&v<16>>::f() + v<17>.id;
template<class U> int static_member() { return Static<U>::s; }
template<class U> int size() { return sizeof(E<&v<18>>); }
// A variable that only an operand in the argument names is not used.
template<class U> int unevaluated_in_argument() { return E<(sizeof(v<92>.id) > 1 ? &v<19> : nullptr)>::f(); }
template<class U> int default_again() { return with_default(); }
template<int N> int reads() { return v<N>.id; }
struct FromAny { int n; template<class U> FromAny(U u) : n(u + (v<25>.id != 0)) {} ~FromAny() {} operator int() const { return n; } };
template<class U> int then_variable() { return E<&v<20>>::e + v<21>.id; }
template<class U> int then_function() { return E<&v<22>>::e + reads<23>(); }
template<class U> int then_constructor() { return E<&v<24>>::e + FromAny(1); }
int main() {
  before_variable<int>(), before_function<int>(), after_nested<int>(), discarded<int>(), base<int>(), member_initializer<int>(), static_member<int>(), size<int>();
  unevaluated_in_argument<int>(), default_again<int>(), then_variable<int>(), then_function<int>(), then_constructor<int>();
  for (int i = 0; i < count; ++i)
    if (order[i] != i + 1) return printf("%d is number %d\n", order[i], i + 1), 1;
  return count == 25 ? 0 : 2;
}
