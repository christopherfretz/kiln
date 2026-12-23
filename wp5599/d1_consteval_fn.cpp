template<class T> consteval int five(){return 5;}
decltype(char{five<int>()}) c='x';
