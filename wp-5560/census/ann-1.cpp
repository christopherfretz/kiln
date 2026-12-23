using info = decltype(^^int);
struct A { int v; }; constexpr int k = 1; consteval int fn(info) { return 2; } int f(); struct S { int a; };
[[=k]] int a1; [[=A{k}]] int a2; [[=fn(^^f)]] int a3; [[=^^f]] int a4; [[=^^S::a, =^^S]] void a5(); struct [[=^^f]] a6 { [[=^^S::a]] int m; }; enum class [[=^^f]] a7 { x [[=^^f]] };
int c1 = k; A c2{k};
void a8([[=^^f]] int p);
namespace [[=^^f]] a9 { }
