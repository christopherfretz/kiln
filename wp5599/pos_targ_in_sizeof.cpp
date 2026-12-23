template<class T> constexpr int five(){return 5;}
template<int N> struct Box { int a[N]; };
static_assert(sizeof(Box<five<int>()>) == 5 * sizeof(int));
