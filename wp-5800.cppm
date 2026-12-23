export module m;
export template<class T> struct __attribute__((packed)) P;
export template<class T> struct P { char c; T i; };
export constexpr int v = sizeof(P<int>);
export constexpr int w2 = v;
