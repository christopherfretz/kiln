template<class T> constexpr int cv = 5;
void g(int (*)[cv<int>]);
