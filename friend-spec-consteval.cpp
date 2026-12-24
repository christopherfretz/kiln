template<class T> struct M; template<class T> consteval int data(const M<T>&); template<class T> struct M { friend int data<T>(const M&); T v; }; M<int> m;
