//@ expect: run
//@ std: c++20
//@ skip(clang): clang 22 and 19 instantiate a variable named as a template argument in a template only if something else uses it: no variable here is constructed
// WP-5674: [stmt.if]/2: a discarded branch leaves out the variables that the
// template arguments written in it name, and only those, also when a macro
// writes the end of the branch, a use, or all of it.
extern "C" int printf(const char *, ...);
int made[100];
struct C { C(int n) { ++made[n]; } };
template<int N> C v = C(N);
template<C *P> struct Use {};
// Odd numbers are behind the branch, even ones in it.
#define USE(N) Use<&v<N>> CAT(u, N);
#define CAT(A, B) CAT2(A, B)
#define CAT2(A, B) A##B
#define ZERO 0
#define RETURN return 0;
#define CLOSE }
#define ID(...) __VA_ARGS__
#define IF if constexpr (sizeof(T) == 1)
template<class T> int number() { IF return 0; Use<&v<1>> u; return 1; }
template<class T> int macro() { IF return ZERO; Use<&v<3>> u; return 1; }
template<class T> int statement() { IF RETURN Use<&v<5>> u; return 1; }
template<class T> int else_macro() { if constexpr (sizeof(T) != 1) ; else return ZERO; Use<&v<7>> u; return 1; }
template<class T> int brace() { IF { Use<&v<8>> u; CLOSE Use<&v<9>> u; return 1; }
template<class T> int around() { Use<&v<11>> t; IF return ZERO; Use<&v<13>> u; return 1; }
template<class T> int use_in_macro() { IF { USE(14) } USE(15) return 1; }
template<class T> int use_and_end() { IF { USE(16) return ZERO; } Use<&v<17>> u; return 1; }
template<class T> int use_in_argument() { IF { ID(Use<&v<18>> t;) } ID(Use<&v<19>> u;) return 1; }
// The branch and the uses around it are from one macro.
#define BODY IF return 0; Use<&v<21>> u;
#define BODY_ZERO IF return ZERO; Use<&v<23>> u;
#define BODY_BRACES Use<&v<25>> s; IF { Use<&v<26>> t; } Use<&v<27>> u;
#define BODY_USES USE(29) IF { USE(30) return ZERO; } USE(31)
template<class T> int body() { BODY return 1; }
template<class T> int body_zero() { BODY_ZERO return 1; }
template<class T> int body_braces() { BODY_BRACES return 1; }
template<class T> int body_uses() { BODY_USES return 1; }
template<class T> int argument() { ID(IF return ZERO; Use<&v<33>> u;) return 1; }
template<class T> int argument_uses() { ID(ID(USE(35)) IF { ID(USE(36)) return ID(ZERO); } ID(USE(37))) return 1; }
int main() {
  int r = number<int>() + macro<int>() + statement<int>() + else_macro<int>() + brace<int>() + around<int>() + use_in_macro<int>() + use_and_end<int>() + use_in_argument<int>();
  r += body<int>() + body_zero<int>() + body_braces<int>() + body_uses<int>() + argument<int>() + argument_uses<int>();
  if (r != 15) return 50;
  for (int i = 1; i < 38; ++i)
    if (made[i] != i % 2) return printf("%d: %d\n", i, made[i]), i;
  return 0;
}
