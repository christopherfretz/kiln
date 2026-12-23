int f(); inline int p = f(); template<class T> struct S { static inline int m = f(); };
