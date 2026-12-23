using info = decltype(^^int);
template<class... Ts> constexpr info a1 = ^^Ts...[0];
template<class... Ts> constexpr info a2 = ^^Ts...[0]::a;
template<class... Ts> constexpr auto c2 = &Ts...[0]::a;
struct S { int a; };
constexpr info u1 = a1<S>, u2 = a2<S>;
constexpr auto u3 = c2<S>;
