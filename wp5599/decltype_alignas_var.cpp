template<class T> constexpr int cv = 16;
static_assert(sizeof([]{ struct alignas(cv<int>) S { char c; }; return S{}; }()) == 16);
