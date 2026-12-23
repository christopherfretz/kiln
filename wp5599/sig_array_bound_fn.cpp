template<class T> constexpr int five(){ return 5; }
void g(int (*)[five<int>()]);
