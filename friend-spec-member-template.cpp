template<class T> constexpr int data(const T& x) { return 5; } struct A { template<class T> constexpr int f() { return 1; } }; template<class T> struct M { friend int A::f<T>(); T v; }; M<int> m;
