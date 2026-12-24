template<class T> struct M; template<class T> int data(const M<T>&); template<class T> struct M { friend constexpr int data<T>(const M&); T v; }; M<int> m;
