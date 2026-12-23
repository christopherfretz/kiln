template<class T> constexpr int five(){return 5;}
bool b=noexcept(char{five<int>()});
