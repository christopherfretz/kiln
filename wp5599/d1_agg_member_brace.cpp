template<class T> constexpr int five(){return 5;}
struct A { char c; };
decltype(A{five<int>()}) a{'x'};
