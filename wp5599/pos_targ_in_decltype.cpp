template<class T> constexpr int five(){return 5;}
template<int N> struct Box { int a[N]; };
decltype(Box<five<int>()>{}) b;
