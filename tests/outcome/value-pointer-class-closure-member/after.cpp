struct T { decltype([](int){}) l{}; int y = 5; };
extern T t;
template <T *P> int f() { return 1; }
int g() { return f<&t>(); }
