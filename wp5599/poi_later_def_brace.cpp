template<class T> constexpr int later();
decltype(char{later<int>()}) c = 'x';
template<class T> constexpr int later(){ return 5; }
