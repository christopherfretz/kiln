using info = decltype(^^int);
struct S { enum E { E1 = 1 }; }; struct R { enum E { E0, E1 }; };
template<class T> int g(T t) { using enum [: ^^typename T::E :]; return E1; }
template<class T> int h(T t) { using enum T::E; return E1; }
int z = g(S{}) + g(R{}) + h(S{}) + h(R{});
