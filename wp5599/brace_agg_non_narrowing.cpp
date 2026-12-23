template<class T> constexpr int bad(){ static_assert(sizeof(T)==0); return 5; }
struct A { int x; };
decltype(A{bad<int>()}) a;
