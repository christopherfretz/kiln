template<class T> constexpr int five(){return 5;}
template<class T> constexpr int cv = five<T>();
decltype(char{cv<int>}) c='x';
