template<class T> constexpr int five(){return 5;}
int n = sizeof([]{ struct S { int x : five<int>(); }; return S{}; }());
