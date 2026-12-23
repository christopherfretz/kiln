template<class T> constexpr int cv = 5;
decltype(new int[cv<int>]) p = nullptr;
