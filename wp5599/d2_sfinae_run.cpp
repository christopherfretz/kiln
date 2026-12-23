template<class T> constexpr int five(){return 5;}
template<class T> auto f(int)->decltype(char{five<T>()}, 1){return 1;}
template<class T> int f(long){return 2;}
int main(){ return f<int>(0); }
