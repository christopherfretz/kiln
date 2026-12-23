template<class T> constexpr int cv = 5;
template<int N> struct Box { int a[N]; };
decltype(Box<cv<int>>{}) b;
