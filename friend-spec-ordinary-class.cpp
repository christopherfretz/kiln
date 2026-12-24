struct M; template<class T> constexpr int data(const T&); struct M { friend int data<M>(const M&); int v; }; M m;
