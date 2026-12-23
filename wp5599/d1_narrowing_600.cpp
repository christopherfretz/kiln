template<class T> constexpr int six(){return 600;}
decltype(char{six<int>()}) c='x';
