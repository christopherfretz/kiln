template<class T> struct S { static constexpr int v(){return 5;} };
decltype(char{S<int>::v()}) c='x';
