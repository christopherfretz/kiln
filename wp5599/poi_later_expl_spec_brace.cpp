template<class T> constexpr int f(){ return 5; }
decltype(char{f<int>()}) c = 'x';
template<> constexpr int f<int>(){ return 6; }
