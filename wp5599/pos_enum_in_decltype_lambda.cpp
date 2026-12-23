template<class T> constexpr int five(){return 5;}
decltype([]{ enum E { A = five<int>() }; return A; }()) e;
