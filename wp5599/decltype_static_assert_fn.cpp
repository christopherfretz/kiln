template<class T> constexpr bool yes(){ return true; }
decltype([]{ static_assert(yes<int>()); return 0; }()) r;
