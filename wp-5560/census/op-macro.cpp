using info = decltype(^^int);
int f(); namespace n { int g(); }
#define R(x) ^^x
#define F f
#define N n
constexpr info a1 = R(f);   int c0 = f();
constexpr info a2 = ^^F;    int c1 = F();
constexpr info a3 = R(n::g);
constexpr info a4 = ^^N;    int c2 = N::g();
