template<class T> constexpr int five(){return 5;}
decltype([](int x){ switch(x){ case five<int>(): return 1; default: return 0; } }(0)) r;
