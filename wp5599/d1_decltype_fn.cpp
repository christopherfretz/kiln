template<class T> constexpr int five(){return 5;}
decltype(char{five<int>()}) c='x';
