template<class T> constexpr int cv = 5;
int n = sizeof([]{ struct S { int x : cv<int>; }; return S{}; }());
