template<class T> constexpr int five(){return 5;}
template<class T, int = sizeof(char{five<T>()})> int g(){return 1;}
int r = g<int>();
