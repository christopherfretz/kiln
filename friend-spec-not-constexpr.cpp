template<class T> struct M; template<class T> constexpr int data(const M<T>&); template<class T> struct M { friend int data<T>(const M&); T v; }; M<int> m;
