template<class T> constexpr int f(T){static_assert(sizeof(T)==0);return 1;}
template<class T, class U> constexpr int f(T,U){return 2;}
void take(int(*)(int), int); void take(int(*)(int,long), long);
void h(){ take(&f<int>, 0L); }
