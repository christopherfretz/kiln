template<class T> constexpr int al(){return 16;}
static_assert(sizeof([]{ struct alignas(al<int>()) S { char c; }; return S{}; }()) == 16);
