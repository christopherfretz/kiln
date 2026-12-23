template<class T> constexpr int bad(){ static_assert(sizeof(T)==0); return 5; }
decltype(int{bad<int>() + 1}) x = 0;
