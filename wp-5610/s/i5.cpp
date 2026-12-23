template <class T> struct S { template <class U> Undef operator==(U) const; template <class U> bool operator==(typename T::q) const; template <class U> int f(typename T::q, U); int f(int); };
struct M {};
bool f(S<int> a, M b) { return b == a; }
bool g(S<int> a, M b) { return a != b; }
