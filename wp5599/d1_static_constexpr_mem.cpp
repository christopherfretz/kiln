template<class T> struct S { static constexpr int k = 5; };
decltype(char{S<int>::k}) c='x';
