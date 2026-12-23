template<class T> constexpr int cv = 5;
decltype(char{cv<int>}) c='x';
