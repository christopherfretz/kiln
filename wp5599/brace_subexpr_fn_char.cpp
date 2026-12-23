template<class T> constexpr int five(){ return 5; }
decltype(char{five<int>() + 1}) x = 0;
