template<class T> constexpr int five(){return 5;}
static_assert(sizeof(int[five<int>()]) == 5 * sizeof(int));
