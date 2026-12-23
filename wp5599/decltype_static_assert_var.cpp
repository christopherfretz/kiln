template<class T> constexpr bool cv = true;
decltype([]{ static_assert(cv<int>); return 0; }()) r;
