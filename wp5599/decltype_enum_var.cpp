template<class T> constexpr int cv = 5;
decltype([]{ enum E { A = cv<int> }; return A; }()) e;
