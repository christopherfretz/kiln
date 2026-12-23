template<class T> struct S { constexpr int v() const {return 5;} };
decltype(char{S<int>{}.v()}) c='x';
