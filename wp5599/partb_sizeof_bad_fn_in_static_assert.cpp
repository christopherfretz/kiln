template<class T> constexpr int bad(){ static_assert(sizeof(T)==0); return 5; }
static_assert(sizeof(bad<int>()) == sizeof(int));
