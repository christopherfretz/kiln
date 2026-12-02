export module imges;

export namespace imges_ns {
template<class T> int f(T, int k = sizeof(T)) { return k; }
template<> inline int f<int>(int, int k) { return k + 1; }
inline int carried_call() { return f(1); }

template<class T> [[deprecated("old path")]] int old(T) { return 0; }
template<> inline int old<int>(int n) { return n; }
template<class T> [[nodiscard("check the result")]] int checked(T) { return 0; }
template<> inline int checked<int>(int n) { return n; }
}
