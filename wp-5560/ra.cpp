int g(int); template<class T> int gt(T);
namespace n { int v; }
struct B { int b; };
template<class T> struct C : B { int a; static int s; void m(); template<class U> void mt(); using X = T; struct N {}; enum E { e1 };
  static constexpr auto r1 = ^^C::a; static constexpr auto r2 = ^^a; static constexpr auto r3 = ^^C::m; static constexpr auto r4 = ^^C::mt; static constexpr auto r5 = ^^C::b;
  static constexpr auto r6 = ^^C::N; static constexpr auto r7 = ^^e1; static constexpr auto r8 = ^^C::mt<int>;
  static constexpr auto c1 = &C::a; static constexpr auto c3 = &C::m;
  void body() { constexpr auto q1 = ^^g; constexpr auto q2 = ^^n; constexpr auto q3 = ^^gt; constexpr auto q4 = ^^gt<T>; constexpr auto q5 = ^^C::a; int l; constexpr auto q6 = ^^l; constexpr auto q7 = ^^T; constexpr auto q8 = ^^C; constexpr auto q9 = ^^n::v; constexpr auto q10 = ^^b; constexpr auto q11= ^^s; constexpr auto q12 = ^^gt<int>; constexpr auto q13 = ^^C::operator=; constexpr auto q14 = ^^C::~C; }
};
template struct C<int>; template struct C<char>;
