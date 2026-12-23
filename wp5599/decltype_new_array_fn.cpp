template<class T> constexpr int five(){ return 5; }
decltype(new int[five<int>()]) p = nullptr;
