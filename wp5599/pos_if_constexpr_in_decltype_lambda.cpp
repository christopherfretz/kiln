template<class T> constexpr bool yes(){return true;}
decltype([]{ if constexpr (yes<int>()) return 1; else return 2.0; }()) r;
static_assert(sizeof(r) == sizeof(int));
