template<class T> constexpr int cv = 5;
static_assert(sizeof(int[cv<int>]) == 5 * sizeof(int));
