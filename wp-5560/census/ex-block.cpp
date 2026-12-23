using info = decltype(^^int);
int f(); namespace n { int g(); namespace m { } }
void h() {
  using namespace n;
  static int sl; extern int be; int lf();
  constexpr info a1 = ^^g;  int c1 = g();
  constexpr info a2 = ^^sl; int c2 = sl;
  constexpr info a3 = ^^be; int c3 = be;
  constexpr info a4 = ^^lf; int c4 = lf();
  namespace la = n::m;
  constexpr info a5 = ^^la;
  constexpr info a6 = ^^m;
  enum { le }; constexpr info a7 = ^^le; int c7 = le;
}
