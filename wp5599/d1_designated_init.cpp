template<class T> constexpr int five(){ return 5; }
struct A { char c; };
decltype(A{.c = five<int>()}) a;
